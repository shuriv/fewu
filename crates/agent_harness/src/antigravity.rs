//! Native Google Antigravity CLI (`agy`) harness using `stream-json` NDJSON stdio.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use i18n::t;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::process::{Child, Command, Stdio};
use crate::{
    AgentEvent, DoneStatus, Harness, HarnessError, HarnessId, Model, PermissionMode,
    ReasoningLevel, RunControls, RunRequest, SkillRef, SteeringMode, ToolCall, shutdown_child,
};

pub const DEFAULT_MODEL_ID: &str = "default";

const REASONING_LEVELS: &[ReasoningLevel] = &[
    ReasoningLevel::Low,
    ReasoningLevel::Medium,
    ReasoningLevel::High,
];

fn resolve_antigravity_executable() -> Option<PathBuf> {
    let mut extra = Vec::new();
    #[cfg(windows)]
    {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
        {
            extra.push(local_app_data.join("agy").join("bin").join("agy.exe"));
            extra.push(
                local_app_data
                    .join("Programs")
                    .join("Antigravity")
                    .join("bin")
                    .join("agy.exe"),
            );
        }
    }
    if let Some(home) = crate::executable::home_dir() {
        extra.push(home.join(".local").join("bin").join("agy"));
        extra.push(home.join(".antigravity").join("bin").join("agy"));
        extra.push(home.join(".gemini").join("bin").join("agy"));
    }
    extra.push(PathBuf::from("/opt/homebrew/bin/agy"));
    extra.push(PathBuf::from("/usr/local/bin/agy"));
    crate::executable::find_on_paths("agy", extra)
}

pub struct AntigravityHarness {
    executable: Option<PathBuf>,
    kill_grace: Duration,
    models_cache: crate::catalog::Catalog,
}

impl Default for AntigravityHarness {
    fn default() -> Self {
        Self {
            executable: None,
            kill_grace: Duration::from_secs(3),
            models_cache: crate::catalog::Catalog::default(),
        }
    }
}

impl AntigravityHarness {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_executable(mut self, path: impl Into<PathBuf>) -> Self {
        self.executable = Some(path.into());
        self
    }

    fn resolve_executable(&self) -> Result<PathBuf, HarnessError> {
        if let Some(path) = &self.executable {
            return crate::executable::validate_native_override(path);
        }
        for env_key in ["AGY_EXECUTABLE", "ANTIGRAVITY_EXECUTABLE"] {
            if let Some(path) = std::env::var_os(env_key)
                && !path.is_empty()
            {
                return crate::executable::validate_native_override(&PathBuf::from(path));
            }
        }
        resolve_antigravity_executable().ok_or_else(|| {
            HarnessError::NotInstalled(
                "agy (Antigravity CLI not found in PATH, %LOCALAPPDATA%\\agy\\bin, \
                 ~/.local/bin, or /usr/local/bin; install Antigravity CLI or set AGY_EXECUTABLE)"
                    .into(),
            )
        })
    }

    fn discovery_context(&self) -> Result<crate::ModelContext, HarnessError> {
        crate::model_context::context(self.id(), &self.resolve_executable()?, &[])
    }

    async fn discover_models(&self) -> Result<Vec<Model>, HarnessError> {
        let exe = self.resolve_executable()?;
        let mut cmd = Command::new(&exe);
        crate::compose_child_path(&mut cmd, &exe);
        cmd.current_dir(crate::executable::scratch_dir());
        cmd.arg("models");
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let output = tokio::time::timeout(Duration::from_secs(12), cmd.output())
            .await
            .map_err(|_| HarnessError::Protocol("Antigravity `agy models` timed out".into()))?
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    HarnessError::NotInstalled(crate::executable::binary_hint(&exe))
                } else {
                    HarnessError::Io(error)
                }
            })?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let parsed = parse_models_output(&stdout);
        if !parsed.is_empty() {
            return Ok(parsed);
        }
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            if !detail.is_empty() {
                return Err(HarnessError::Protocol(detail.to_owned()));
            }
        }
        Ok(default_models())
    }

    fn build_command(&self, exe: &Path, request: &RunRequest) -> Command {
        let mut cmd = Command::new(exe);
        crate::compose_child_path(&mut cmd, exe);
        cmd.args([
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ]);
        if let Some(model) = request
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty() && *model != DEFAULT_MODEL_ID)
        {
            cmd.args(["--model", model]);
        }
        if let Some(effort) = to_effort(request.reasoning) {
            cmd.args(["--effort", effort]);
        }
        cmd.args(permission_args(request.permission));
        if let Some(resume) = request
            .resume
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            cmd.args(["--conversation", resume]);
        }
        if request.cwd.is_empty() {
            cmd.current_dir(crate::executable::scratch_dir());
        } else {
            cmd.current_dir(&request.cwd);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }
}

fn to_effort(level: Option<ReasoningLevel>) -> Option<&'static str> {
    match level? {
        ReasoningLevel::Minimal | ReasoningLevel::Low => Some("low"),
        ReasoningLevel::Medium => Some("medium"),
        ReasoningLevel::High
        | ReasoningLevel::XHigh
        | ReasoningLevel::Max
        | ReasoningLevel::Ultra
        | ReasoningLevel::Ultracode
        | ReasoningLevel::Ultrathink => Some("high"),
    }
}

fn permission_args(permission: PermissionMode) -> &'static [&'static str] {
    match permission {
        PermissionMode::Ask => &[],
        PermissionMode::AcceptEdits | PermissionMode::Auto | PermissionMode::ApproveForMe => {
            &["--mode", "accept-edits"]
        }
        PermissionMode::ReadOnly | PermissionMode::DontAsk => &["--mode", "plan", "--sandbox"],
        PermissionMode::FullAccess => &["--dangerously-skip-permissions"],
    }
}

fn configured_default_model() -> Option<String> {
    let path = crate::executable::home_dir()?
        .join(".gemini")
        .join("antigravity-cli")
        .join("settings.json");
    let bytes = std::fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    value
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_owned)
}

fn make_model(id: &str, label: &str, description: Option<&str>) -> Model {
    Model {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.map(str::to_owned),
        reasoning_levels: REASONING_LEVELS.to_vec(),
        options: Vec::new(),
    }
}

pub fn default_models() -> Vec<Model> {
    let mut models = vec![make_model(
        DEFAULT_MODEL_ID,
        "Antigravity Default",
        Some("Uses your active Antigravity CLI default model"),
    )];
    let mut seen: HashSet<String> = [DEFAULT_MODEL_ID.to_owned()].into_iter().collect();
    if let Some(configured) = configured_default_model()
        && seen.insert(configured.clone())
    {
        let label = humanize_model_id(&configured);
        models.push(make_model(
            &configured,
            &label,
            Some("Configured in ~/.gemini/antigravity-cli/settings.json"),
        ));
    }
    for (id, label, desc) in [
        (
            "gemini-2.5-pro",
            "Gemini 2.5 Pro",
            "Deep reasoning and multi-file coding",
        ),
        (
            "gemini-2.5-flash",
            "Gemini 2.5 Flash",
            "Fast low-latency agent execution",
        ),
        (
            "claude-sonnet-4",
            "Claude Sonnet 4",
            "Balanced coding via Antigravity",
        ),
        (
            "claude-opus-4",
            "Claude Opus 4",
            "Frontier reasoning via Antigravity",
        ),
    ] {
        if seen.insert(id.to_owned()) {
            models.push(make_model(id, label, Some(desc)));
        }
    }
    models
}

fn humanize_model_id(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            let mut chars = segment.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses `agy models` stdout whether it emits JSON or structured plain-text lines.
pub fn parse_models_output(stdout: &str) -> Vec<Model> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        let array = value
            .as_array()
            .or_else(|| value.get("models").and_then(Value::as_array));
        if let Some(entries) = array {
            let mut models = Vec::new();
            let mut seen = HashSet::new();
            for entry in entries {
                if let Some(id) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if seen.insert(id.to_owned()) {
                        models.push(make_model(id, &humanize_model_id(id), None));
                    }
                    continue;
                }
                let Some(id) = entry
                    .get("id")
                    .or_else(|| entry.get("slug"))
                    .or_else(|| entry.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                let label = entry
                    .get("label")
                    .or_else(|| entry.get("displayName"))
                    .or_else(|| entry.get("display_name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| humanize_model_id(id));
                let description = entry
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                models.push(make_model(id, &label, description));
            }
            if !models.is_empty() {
                return models;
            }
        }
    }

    let mut models = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in trimmed.lines() {
        let line = raw_line.trim().trim_start_matches(['-', '*', '•']).trim();
        if line.is_empty()
            || line.starts_with("Available")
            || line.starts_with("MODEL")
            || line.starts_with("ID ")
            || line.starts_with("---")
            || line.starts_with("===")
            || line.to_ascii_lowercase().starts_with("error:")
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(candidate) = parts.next() else {
            continue;
        };
        let valid_slug = candidate.len() >= 3
            && candidate.contains('-')
            && candidate
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':'));
        if !valid_slug || !seen.insert(candidate.to_owned()) {
            continue;
        }
        let rest: String = parts.collect::<Vec<_>>().join(" ");
        let rest_clean = rest.trim().trim_matches(['(', ')', '-', '—']);
        let label = humanize_model_id(candidate);
        let description = (!rest_clean.is_empty()).then_some(rest_clean);
        models.push(make_model(candidate, &label, description));
    }
    models
}

fn compose_prompt(prompt: &str, attachments: &[String], skills: &[SkillRef]) -> String {
    let mut sections = vec![prompt.to_owned()];
    if !attachments.is_empty() {
        let list = attachments
            .iter()
            .map(|path| format!("- {path}"))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!("Attached files:\n{list}"));
    }
    if !skills.is_empty() {
        let list = skills
            .iter()
            .map(|skill| format!("`{}` ({})", skill.name, skill.path))
            .collect::<Vec<_>>()
            .join(", ");
        sections.push(format!("Use these skills if relevant: {list}."));
    }
    sections.join("\n\n")
}

fn user_message_line(content: &str) -> String {
    serde_json::json!({
        "event": "user",
        "message": {
            "content": content
        }
    })
    .to_string()
}

fn decode_tool_call(name: &str, args: &Value) -> ToolCall {
    let str_arg = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .find_map(|key| args.get(key).and_then(Value::as_str))
            .map(str::to_owned)
    };
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "run_command" | "bash" | "shell" | "exec" | "terminal" => ToolCall::Exec {
            command: str_arg(&["CommandLine", "command_line", "command", "cmd"])
                .unwrap_or_default(),
        },
        "read_file" | "view_file" | "read" => ToolCall::ReadFile {
            path: str_arg(&["Path", "AbsolutePath", "path", "file_path"]).unwrap_or_default(),
        },
        "write_file" | "write_to_file" | "write" => ToolCall::WriteFile {
            path: str_arg(&["Path", "TargetFile", "path", "file_path"]).unwrap_or_default(),
            content: str_arg(&["Content", "CodeContent", "content"]),
        },
        "edit_file" | "replace_file_content" | "multi_replace_file_content" | "edit" => {
            ToolCall::EditFile {
                path: str_arg(&["Path", "TargetFile", "path", "file_path"]).unwrap_or_default(),
                old_string: str_arg(&["Target", "TargetContent", "old_string"]),
                new_string: str_arg(&["Replacement", "ReplacementContent", "new_string"]),
            }
        }
        "grep_search" | "search" | "ripgrep" => ToolCall::Search {
            pattern: str_arg(&["Query", "pattern", "query"]).unwrap_or_default(),
            path: str_arg(&["SearchPath", "path"]),
        },
        "find_by_name" | "glob" => ToolCall::Glob {
            pattern: str_arg(&["Pattern", "pattern"]).unwrap_or_default(),
        },
        "search_web" | "web_search" => ToolCall::WebSearch {
            query: str_arg(&["query", "Query"]).unwrap_or_default(),
        },
        "read_url_content" | "web_fetch" => ToolCall::WebFetch {
            url: str_arg(&["Url", "url"]).unwrap_or_default(),
            prompt: str_arg(&["prompt"]),
        },
        _ => ToolCall::Unknown {
            name: name.to_owned(),
            input: (!args.is_null()).then(|| args.clone()),
        },
    }
}

#[derive(Default)]
struct StreamState {
    cwd: String,
    model: String,
    session_id: String,
    assistant_message_id: String,
    session_started: bool,
    emitted_text: bool,
    emitted_done: bool,
    seen_tools: HashSet<String>,
}

impl StreamState {
    fn new(cwd: String, model: String) -> Self {
        Self {
            cwd,
            model,
            session_id: String::new(),
            assistant_message_id: uuid::Uuid::new_v4().to_string(),
            session_started: false,
            emitted_text: false,
            emitted_done: false,
            seen_tools: HashSet::new(),
        }
    }

    fn ensure_started(&mut self, out: &mut Vec<AgentEvent>) {
        if self.session_started {
            return;
        }
        self.session_started = true;
        out.push(AgentEvent::SessionStarted {
            harness: HarnessId::Antigravity,
            model: if self.model.is_empty() {
                "antigravity".to_owned()
            } else {
                self.model.clone()
            },
            tools: Vec::new(),
            cwd: self.cwd.clone(),
            session_id: self.session_id.clone(),
            assistant_message_id: self.assistant_message_id.clone(),
        });
    }

    fn process_line(&mut self, line: &str) -> Vec<AgentEvent> {
        let mut out = Vec::new();
        let Ok(frame) = serde_json::from_str::<Value>(line) else {
            return out;
        };

        // Capture conversation_id / model anywhere they appear on top-level or nested init/result.
        let nested_init = frame.get("init");
        let nested_result = frame.get("result");
        if let Some(conv_id) = frame
            .get("conversation_id")
            .or_else(|| nested_init.and_then(|v| v.get("conversation_id")))
            .or_else(|| nested_result.and_then(|v| v.get("conversation_id")))
            .or_else(|| frame.get("session_id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            self.session_id = conv_id.to_owned();
        }
        if let Some(model) = frame
            .get("model")
            .or_else(|| nested_init.and_then(|v| v.get("model")))
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
        {
            self.model = model.to_owned();
        }

        let event_kind = frame
            .get("event")
            .or_else(|| frame.get("type"))
            .and_then(Value::as_str)
            .unwrap_or_default();

        // 1. Initialization frame
        if event_kind == "init" || nested_init.is_some() {
            self.ensure_started(&mut out);
            return out;
        }

        // 2. Terminal result frame (verified exact agy schema: {"event":"result","result":{...}})
        if event_kind == "result" || (event_kind.is_empty() && frame.get("status").is_some()) {
            let payload = nested_result.unwrap_or(&frame);
            self.ensure_started(&mut out);
            if let Some(usage) = payload.get("usage") {
                let input_tokens = usage
                    .get("input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output_tokens = usage
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .saturating_add(
                        usage
                            .get("thinking_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                    );
                if input_tokens > 0 || output_tokens > 0 {
                    out.push(AgentEvent::Usage {
                        input_tokens,
                        output_tokens,
                    });
                }
            }
            let status_str = payload
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("SUCCESS");
            let response_text = payload
                .get("response")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty());
            let error_text = payload
                .get("error")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned);

            if !self.emitted_text
                && let Some(response) = response_text
            {
                self.emitted_text = true;
                out.push(AgentEvent::TextDelta {
                    text: response.to_owned(),
                });
            }
            let status = if status_str.eq_ignore_ascii_case("ERROR")
                || status_str.eq_ignore_ascii_case("FAILED")
                || error_text.is_some()
            {
                DoneStatus::Errored
            } else if status_str.eq_ignore_ascii_case("CANCELLED")
                || status_str.eq_ignore_ascii_case("INTERRUPTED")
            {
                DoneStatus::Interrupted
            } else {
                DoneStatus::Completed
            };
            self.emitted_done = true;
            out.push(AgentEvent::Done {
                status,
                result: response_text.map(str::to_owned),
                error: error_text,
                session_id: (!self.session_id.is_empty()).then(|| self.session_id.clone()),
            });
            return out;
        }

        // 3. Thinking / reasoning delta
        if matches!(
            event_kind,
            "thinking" | "thought" | "reasoning" | "thinking_delta" | "reasoning_delta"
        ) {
            if let Some(text) = frame
                .get("delta")
                .or_else(|| frame.get("text"))
                .or_else(|| frame.get("thinking"))
                .or_else(|| frame.get("content"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                self.ensure_started(&mut out);
                out.push(AgentEvent::ReasoningDelta {
                    text: text.to_owned(),
                });
            }
            return out;
        }

        // 4. Text / assistant streaming delta
        if matches!(
            event_kind,
            "delta" | "text_delta" | "text" | "content" | "assistant" | "message"
        ) {
            let direct_text = frame
                .get("delta")
                .and_then(|v| v.as_str().or_else(|| v.get("text").and_then(Value::as_str)))
                .or_else(|| frame.get("text").and_then(Value::as_str))
                .or_else(|| frame.get("content").and_then(Value::as_str))
                .or_else(|| frame.pointer("/message/content").and_then(Value::as_str));
            if let Some(text) = direct_text.filter(|s| !s.is_empty()) {
                self.ensure_started(&mut out);
                self.emitted_text = true;
                out.push(AgentEvent::TextDelta {
                    text: text.to_owned(),
                });
                return out;
            }
            // Structured content blocks (e.g. message.content = [{type: "text"|"thinking"|"tool_use", ...}])
            let blocks = frame
                .pointer("/message/content")
                .or_else(|| frame.get("content"))
                .and_then(Value::as_array);
            if let Some(blocks) = blocks {
                self.ensure_started(&mut out);
                for block in blocks {
                    let kind = block.get("type").and_then(Value::as_str).unwrap_or_default();
                    match kind {
                        "thinking" | "thought" => {
                            if let Some(text) = block
                                .get("thinking")
                                .or_else(|| block.get("text"))
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                out.push(AgentEvent::ReasoningDelta {
                                    text: text.to_owned(),
                                });
                            }
                        }
                        "tool_use" | "tool_call" => {
                            self.emit_tool_call_value(block, &mut out);
                        }
                        _ => {
                            if let Some(text) = block
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                self.emitted_text = true;
                                out.push(AgentEvent::TextDelta {
                                    text: text.to_owned(),
                                });
                            }
                        }
                    }
                }
                return out;
            }
        }

        // 5. Tool call / step_update events
        if let Some(tool_call) = frame
            .get("tool_call")
            .or_else(|| frame.pointer("/step_update/tool_call"))
            .or_else(|| (event_kind == "tool_call" || event_kind == "tool_use").then_some(&frame))
        {
            self.ensure_started(&mut out);
            self.emit_tool_call_value(tool_call, &mut out);
            return out;
        }

        // 6. Tool result events
        if event_kind == "tool_result"
            || frame.get("tool_result").is_some()
            || frame.pointer("/step_update/tool_result").is_some()
        {
            let res = frame
                .get("tool_result")
                .or_else(|| frame.pointer("/step_update/tool_result"))
                .unwrap_or(&frame);
            let id = res
                .get("id")
                .or_else(|| res.get("tool_use_id"))
                .or_else(|| res.get("call_id"))
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_owned();
            let is_error = res
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let output = res
                .get("output")
                .or_else(|| res.get("content"))
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .or_else(|| serde_json::to_string_pretty(v).ok())
                });
            self.ensure_started(&mut out);
            out.push(AgentEvent::ToolResult {
                id,
                is_error,
                output,
                diff: None,
            });
            return out;
        }

        // 7. Error event
        if event_kind == "error"
            && let Some(msg) = frame
                .get("error")
                .or_else(|| frame.get("message"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        {
            self.ensure_started(&mut out);
            out.push(AgentEvent::Error {
                message: msg.to_owned(),
            });
        }

        out
    }

    fn emit_tool_call_value(&mut self, value: &Value, out: &mut Vec<AgentEvent>) {
        let Some(name) = value
            .get("name")
            .or_else(|| value.get("tool"))
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
        else {
            return;
        };
        let id = value
            .get("id")
            .or_else(|| value.get("call_id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if !self.seen_tools.insert(id.clone()) {
            return;
        }
        let args = value
            .get("arguments")
            .or_else(|| value.get("input"))
            .unwrap_or(&Value::Null);
        out.push(AgentEvent::ToolCall {
            id,
            call: decode_tool_call(name, args),
        });
    }
}

#[async_trait]
impl Harness for AntigravityHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Antigravity
    }

    fn display_name(&self) -> &str {
        "Antigravity"
    }

    fn supports_steering(&self) -> bool {
        false
    }

    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }

    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        REASONING_LEVELS
    }

    fn installed(&self) -> bool {
        self.resolve_executable().is_ok()
    }

    fn executable_path(&self) -> Option<PathBuf> {
        self.resolve_executable().ok()
    }

    fn update_args(&self) -> &'static [&'static str] {
        &["update"]
    }

    fn model_context(&self) -> Result<Option<crate::ModelContext>, HarnessError> {
        self.discovery_context().map(Some)
    }

    fn fallback_models(&self) -> Vec<Model> {
        default_models()
    }

    async fn model_catalog(&self, force: bool) -> Result<crate::ModelCatalog, HarnessError> {
        self.discovery_context()?.log();
        self.models_cache
            .get_with_timeout(
                force,
                Duration::from_secs(15),
                || self.discovery_context().map(|context| context.key()),
                || self.discover_models(),
            )
            .await
    }

    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        self.resolve_executable()?;
        match self.model_catalog(false).await {
            Ok(catalog) => Ok(catalog.models),
            Err(error) => {
                tracing::warn!(%error, source = "static", "Antigravity model discovery failed");
                Ok(self.fallback_models())
            }
        }
    }

    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let exe = self.resolve_executable()?;
        let mut cmd = self.build_command(&exe, &request);
        let mut child = cmd.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                HarnessError::NotInstalled(crate::executable::binary_hint(&exe))
            } else {
                HarnessError::Io(error)
            }
        })?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| HarnessError::Protocol("antigravity child has no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| HarnessError::Protocol("antigravity child has no stdout".into()))?;
        let stderr_tail = crate::StderrTail::default();
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    log::debug!("agy stderr: {line}");
                    tail.push(&line);
                }
            });
        }

        let prompt_text = compose_prompt(&request.prompt, &request.attachments, &request.skills);
        let line = user_message_line(&prompt_text);
        tokio::spawn(async move {
            if let Err(error) = stdin.write_all(format!("{line}\n").as_bytes()).await {
                log::debug!("failed writing Antigravity stdin: {error}");
            }
            if let Err(error) = stdin.flush().await {
                log::debug!("failed flushing Antigravity stdin: {error}");
            }
            // Drop stdin so `agy` exits cleanly after finishing this turn.
            drop(stdin);
        });

        let (event_tx, event_rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(256);
        let state = StreamState::new(
            request.cwd.clone(),
            request
                .model
                .clone()
                .filter(|m| m != DEFAULT_MODEL_ID)
                .unwrap_or_else(|| "antigravity".to_owned()),
        );
        let kill_grace = self.kill_grace;
        tokio::spawn(run_stream(
            child,
            BufReader::new(stdout).lines(),
            state,
            event_tx,
            controls,
            stderr_tail,
            kill_grace,
        ));

        Ok(futures::stream::unfold(event_rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        })
        .boxed())
    }
}

async fn run_stream(
    mut child: Child,
    mut stdout_lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    mut state: StreamState,
    event_tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    controls: RunControls,
    stderr_tail: crate::StderrTail,
    kill_grace: Duration,
) {
    let mut interrupted = false;

    loop {
        tokio::select! {
            biased;
            _ = controls.interrupt.cancelled() => {
                interrupted = true;
                shutdown_child(&mut child, kill_grace).await;
                break;
            }
            next = stdout_lines.next_line() => {
                match next {
                    Ok(Some(line)) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let events = state.process_line(trimmed);
                        for event in events {
                            if event_tx.send(Ok(event)).await.is_err() {
                                shutdown_child(&mut child, kill_grace).await;
                                return;
                            }
                        }
                        if state.emitted_done {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if event_tx.send(Err(HarnessError::Io(error))).await.is_err() {
                            log::debug!("antigravity stream consumer closed before io error");
                        }
                        shutdown_child(&mut child, kill_grace).await;
                        return;
                    }
                }
            }
        }
    }

    let exit_status = if interrupted {
        None
    } else {
        tokio::time::timeout(Duration::from_secs(3), child.wait())
            .await
            .ok()
            .and_then(Result::ok)
    };
    if exit_status.is_none() && !interrupted {
        shutdown_child(&mut child, kill_grace).await;
    }

    if !state.emitted_done {
        let mut prefix = Vec::new();
        state.ensure_started(&mut prefix);
        for event in prefix {
            if event_tx.send(Ok(event)).await.is_err() {
                return;
            }
        }
        let done = if interrupted {
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                result: None,
                error: None,
                session_id: (!state.session_id.is_empty()).then(|| state.session_id.clone()),
            }
        } else if exit_status.is_some_and(|status| status.success()) {
            AgentEvent::Done {
                status: DoneStatus::Completed,
                result: None,
                error: None,
                session_id: (!state.session_id.is_empty()).then(|| state.session_id.clone()),
            }
        } else {
            let message = crate::crash_message("Antigravity", exit_status, &stderr_tail);
            AgentEvent::Done {
                status: DoneStatus::Errored,
                result: None,
                error: Some(if message.is_empty() {
                    t!("Antigravity exited unexpectedly").to_string()
                } else {
                    message
                }),
                session_id: (!state.session_id.is_empty()).then(|| state.session_id.clone()),
            }
        };
        if event_tx.send(Ok(done)).await.is_err() {
            log::debug!("antigravity stream consumer closed before Done event");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_result_error_and_success_events() {
        let mut state = StreamState::new("/repo".into(), "gemini-2.5-pro".into());
        let events = state.process_line(
            r#"{"event":"result","result":{"conversation_id":"conv-42","status":"SUCCESS","response":"Done!","error":"","duration_seconds":1.2,"num_turns":1,"usage":{"input_tokens":120,"output_tokens":30,"thinking_tokens":10,"cache_read_tokens":0,"total_tokens":160}}}"#,
        );
        assert!(events.iter().any(|ev| matches!(
            ev,
            AgentEvent::SessionStarted {
                harness: HarnessId::Antigravity,
                session_id,
                ..
            } if session_id == "conv-42"
        )));
        assert!(events.iter().any(|ev| matches!(
            ev,
            AgentEvent::Usage {
                input_tokens: 120,
                output_tokens: 40,
            }
        )));
        assert!(events.iter().any(|ev| matches!(
            ev,
            AgentEvent::TextDelta { text } if text == "Done!"
        )));
        assert!(events.iter().any(|ev| matches!(
            ev,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                session_id: Some(id),
                ..
            } if id == "conv-42"
        )));
    }

    #[test]
    fn parses_agy_step_update_tool_calls_and_errors() {
        let mut state = StreamState::new("/repo".into(), "antigravity".into());
        let init_events = state.process_line(
            r#"{"init":{"conversation_id":"abc-123","model":"gemini-3.8-flash-high"}}"#,
        );
        assert_eq!(init_events.len(), 1);

        let tool_events = state.process_line(
            r#"{"step_update":{"state":"ACTIVE","tool_call":{"id":"call_1","name":"run_command","arguments":{"CommandLine":"cargo test"}}}}"#,
        );
        assert!(tool_events.iter().any(|ev| matches!(
            ev,
            AgentEvent::ToolCall {
                id,
                call: ToolCall::Exec { command }
            } if id == "call_1" && command == "cargo test"
        )));

        let error_events = state.process_line(
            r#"{"event":"result","result":{"conversation_id":"","status":"ERROR","response":"","error":"Auth expired","usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0}}}"#,
        );
        assert!(error_events.iter().any(|ev| matches!(
            ev,
            AgentEvent::Done {
                status: DoneStatus::Errored,
                error: Some(err),
                ..
            } if err == "Auth expired"
        )));
    }

    #[test]
    fn parses_text_and_json_models_output() {
        let json_models = parse_models_output(
            r#"[{"id":"gemini-3-pro","label":"Gemini 3 Pro","description":"Flagship"}]"#,
        );
        assert_eq!(json_models.len(), 1);
        assert_eq!(json_models[0].id, "gemini-3-pro");
        assert_eq!(json_models[0].label, "Gemini 3 Pro");

        let text_models = parse_models_output(
            "Available models:\n  - gemini-2.5-pro (default)\n  - claude-sonnet-4  Fast coding\n",
        );
        assert_eq!(text_models.len(), 2);
        assert_eq!(text_models[0].id, "gemini-2.5-pro");
        assert_eq!(text_models[1].id, "claude-sonnet-4");
    }
}
