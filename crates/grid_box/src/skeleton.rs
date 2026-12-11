//! Structural code skeleton extraction and dependency subgraph bundling for
//! `@skeleton:<path>` and `@subgraph:<path>` context compressors.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::indexer;

const MAX_SKELETON_LINES: usize = 160;
const PROJECT_MARKERS: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "go.mod",
    ".git",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum BraceContext {
    Container,
    Callable,
}

/// Parses a mention token like `@skeleton:src/lib.rs` or `@subgraph:crates/app/main.rs`.
pub fn parse_compressor_token(token: &str) -> Option<(&str, &str)> {
    let trimmed = token.trim().trim_matches('"').trim_matches('\'');
    if let Some(rest) = trimmed.strip_prefix("@skeleton:") {
        let path = rest.trim_matches('"').trim_matches('\'');
        if !path.is_empty() {
            return Some(("skeleton", path));
        }
    }
    if let Some(rest) = trimmed.strip_prefix("@subgraph:") {
        let path = rest.trim_matches('"').trim_matches('\'');
        if !path.is_empty() {
            return Some(("subgraph", path));
        }
    }
    None
}

/// Produces a structural skeleton of `text` by keeping imports, type/trait/struct/enum/class
/// declarations, and full function/method signatures while eliding implementation bodies.
pub fn skeleton(extension: &str, text: &str) -> String {
    if extension.eq_ignore_ascii_case("py") {
        return python_skeleton(text);
    }
    brace_language_skeleton(text)
}

/// Reads `path` from disk and returns its compressed structural skeleton.
pub fn skeleton_for_file(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("");
    let compressed = skeleton(extension, &text);
    Some(format!(
        "// skeleton: {}\n{}",
        path.display(),
        compressed
    ))
}

/// Bundles `target` and the compressed skeletons of `neighbours` into one context block.
pub fn subgraph_bundle(target: &Path, neighbours: &[PathBuf]) -> Option<String> {
    let target_text = std::fs::read_to_string(target).ok()?;
    let target_ext = target
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("");

    let mut sections = Vec::with_capacity(neighbours.len() + 1);
    sections.push(format!(
        "// === TARGET: {} ===\n{}",
        target.display(),
        skeleton(target_ext, &target_text)
    ));

    let mut seen: HashSet<PathBuf> = HashSet::new();
    seen.insert(target.to_path_buf());
    for neighbor in neighbours {
        if !seen.insert(neighbor.clone()) {
            continue;
        }
        if let Some(neighbor_skeleton) = skeleton_for_file(neighbor) {
            sections.push(neighbor_skeleton);
        }
    }

    Some(sections.join("\n\n"))
}

/// Discovers direct 1-hop import/importer neighbors around `target` on disk and
/// bundles their skeletons together.
pub fn subgraph_for_file(target: &Path) -> Option<String> {
    if !target.is_file() {
        return None;
    }
    let root = find_project_root(target);
    let neighbours = indexer::discover_file_neighbors(&root, target);
    subgraph_bundle(target, &neighbours)
}

fn find_project_root(target: &Path) -> PathBuf {
    let mut current = target.parent();
    for _ in 0..8 {
        let Some(dir) = current else {
            break;
        };
        if PROJECT_MARKERS.iter().any(|marker| dir.join(marker).exists()) {
            return dir.to_path_buf();
        }
        current = dir.parent();
    }
    target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn python_skeleton(text: &str) -> String {
    let mut out = Vec::new();
    let mut skip_indent: Option<usize> = None;
    let mut pending_sig_indent: Option<usize> = None;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        let indent = raw_line.len() - raw_line.trim_start().len();

        if let Some(fn_indent) = skip_indent {
            if !trimmed.is_empty() && !trimmed.starts_with('#') && indent <= fn_indent {
                skip_indent = None;
            } else {
                continue;
            }
        }

        if trimmed.is_empty() || trimmed.starts_with('#') {
            if out.last().is_some_and(|line: &String| !line.is_empty()) && trimmed.is_empty() {
                out.push(String::new());
            }
            continue;
        }

        if let Some(sig_indent) = pending_sig_indent {
            out.push(raw_line.to_string());
            if trimmed.ends_with(':') {
                out.push(format!("{}    ...", " ".repeat(sig_indent)));
                skip_indent = Some(sig_indent);
                pending_sig_indent = None;
            }
            continue;
        }

        if trimmed.starts_with("def ") || trimmed.starts_with("async def ") {
            out.push(raw_line.to_string());
            if trimmed.ends_with(':') {
                out.push(format!("{}    ...", " ".repeat(indent)));
                skip_indent = Some(indent);
            } else {
                pending_sig_indent = Some(indent);
            }
            continue;
        }

        if trimmed.starts_with("class ")
            || trimmed.starts_with('@')
            || trimmed.starts_with("import ")
            || trimmed.starts_with("from ")
        {
            out.push(raw_line.to_string());
        } else if indent == 0 {
            out.push(raw_line.to_string());
        }
    }

    cap_output_lines(out)
}

fn brace_language_skeleton(text: &str) -> String {
    let mut out = Vec::new();
    let mut depth: usize = 0;
    let mut container_stack: Vec<BraceContext> = Vec::new();
    let mut skip_until_depth: Option<usize> = None;
    let mut in_block_comment = false;
    let mut pending_decl = String::new();

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();

        let (code_slice, next_in_block_comment) =
            strip_comments_and_strings(raw_line, in_block_comment);
        in_block_comment = next_in_block_comment;

        let opens_on_line = code_slice.bytes().filter(|&b| b == b'{').count();
        let closes_on_line = code_slice.bytes().filter(|&b| b == b'}').count();

        if let Some(target_depth) = skip_until_depth {
            depth = depth
                .saturating_add(opens_on_line)
                .saturating_sub(closes_on_line);
            if depth < target_depth {
                skip_until_depth = None;
                pending_decl.clear();
                if container_stack.last() == Some(&BraceContext::Callable) {
                    container_stack.pop();
                }
            }
            continue;
        }

        if trimmed.is_empty() {
            if out.last().is_some_and(|line: &String| !line.is_empty()) {
                out.push(String::new());
            }
            continue;
        }

        if trimmed.starts_with("///") || trimmed.starts_with("//!") || trimmed.starts_with("#[") {
            out.push(raw_line.to_string());
            continue;
        }
        if code_slice.trim().is_empty() {
            continue;
        }

        pending_decl.push(' ');
        pending_decl.push_str(code_slice.trim());

        if opens_on_line == 0 {
            out.push(raw_line.to_string());
            if closes_on_line > 0 {
                for _ in 0..closes_on_line {
                    container_stack.pop();
                    depth = depth.saturating_sub(1);
                }
                pending_decl.clear();
            } else if trimmed.ends_with(';') {
                pending_decl.clear();
            }
            continue;
        }

        let is_container = looks_like_container(&pending_decl);
        if is_container {
            out.push(raw_line.to_string());
            for _ in 0..opens_on_line {
                container_stack.push(BraceContext::Container);
                depth += 1;
            }
            for _ in 0..closes_on_line {
                container_stack.pop();
                depth = depth.saturating_sub(1);
            }
            pending_decl.clear();
            continue;
        }

        let before_brace = raw_line
            .split('{')
            .next()
            .unwrap_or(raw_line)
            .trim_end();
        out.push(format!("{before_brace} {{ /* ... */ }}"));

        let depth_after_line = depth
            .saturating_add(opens_on_line)
            .saturating_sub(closes_on_line);
        if depth_after_line > depth {
            container_stack.push(BraceContext::Callable);
            skip_until_depth = Some(depth + 1);
            depth = depth_after_line;
        } else {
            depth = depth_after_line;
        }
        pending_decl.clear();
    }

    cap_output_lines(out)
}

/// Checks if a declaration header (before its opening `{`) introduces a structural
/// container (struct/enum/trait/interface/impl/class/mod/namespace) rather than a
/// callable function/method/arrow block.
fn looks_like_container(decl: &str) -> bool {
    let header = decl.split('{').next().unwrap_or(decl).trim();
    if header.contains("=>") {
        return false;
    }

    // Only inspect tokens outside `(...)` parameter lists so signatures like
    // `func Foo(x struct { a int })` or `fn bar(x: impl Trait)` are treated as callables.
    let top_level = strip_parenthesized(header);
    let tokens: Vec<&str> = top_level
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .filter(|tok| !tok.is_empty())
        .collect();

    if tokens
        .iter()
        .any(|tok| matches!(*tok, "fn" | "func" | "function"))
    {
        return false;
    }

    // Class/impl methods in TypeScript/Java/C# have `(...)` before `{` without a container keyword.
    let has_container_kw = tokens.iter().any(|tok| {
        matches!(
            *tok,
            "struct" | "enum" | "trait" | "interface" | "union" | "impl" | "class" | "mod" | "namespace"
        )
    });
    if has_container_kw {
        return true;
    }

    // TypeScript `export type Foo = { ... }`
    tokens.contains(&"type") && top_level.contains('=') && !header.contains('(')
}

fn strip_parenthesized(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut paren_depth: usize = 0;
    for ch in input.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            _ if paren_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn strip_comments_and_strings(line: &str, mut in_block_comment: bool) -> (String, bool) {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut index = 0;
    let mut in_quote: Option<u8> = None;

    while index < bytes.len() {
        if in_block_comment {
            if index + 1 < bytes.len() && bytes[index] == b'*' && bytes[index + 1] == b'/' {
                in_block_comment = false;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }

        let byte = bytes[index];
        if let Some(quote) = in_quote {
            if byte == b'\\' && index + 1 < bytes.len() {
                index += 2;
                continue;
            }
            if byte == quote {
                in_quote = None;
            }
            index += 1;
            continue;
        }

        if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'/' {
            break;
        }
        if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'*' {
            in_block_comment = true;
            index += 2;
            continue;
        }
        if byte == b'"' || byte == b'\'' || byte == b'`' {
            if byte == b'\''
                && bytes.get(index + 1).is_some_and(|next| next.is_ascii_alphabetic())
                && bytes.get(index + 2) != Some(&b'\'')
            {
                out.push('\'');
                index += 1;
                continue;
            }
            in_quote = Some(byte);
            index += 1;
            continue;
        }
        out.push(byte as char);
        index += 1;
    }

    (out, in_block_comment)
}

fn cap_output_lines(lines: Vec<String>) -> String {
    if lines.len() <= MAX_SKELETON_LINES {
        return lines.join("\n").trim().to_string();
    }
    let omitted = lines.len() - MAX_SKELETON_LINES;
    let mut capped = lines[..MAX_SKELETON_LINES].to_vec();
    capped.push(format!("// ... ({omitted} more skeleton lines omitted)"));
    capped.join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_compressor_token() {
        assert_eq!(
            parse_compressor_token("@skeleton:crates/wu/src/main.rs"),
            Some(("skeleton", "crates/wu/src/main.rs"))
        );
        assert_eq!(
            parse_compressor_token("@subgraph:\"src/app.tsx\""),
            Some(("subgraph", "src/app.tsx"))
        );
        assert_eq!(parse_compressor_token("@skeleton:"), None);
        assert_eq!(parse_compressor_token("@file:foo.rs"), None);
    }

    #[test]
    fn test_rust_skeleton_preserves_multiline_signatures_and_impl_braces() {
        let source = r#"use std::path::Path;

pub struct Widget {
    pub id: u64,
    pub label: String,
}

impl Widget {
    pub fn build(
        id: u64,
        label: impl Into<String>,
    ) -> Self {
        let braces = "{{}";
        println!("{braces}");
        Self {
            id,
            label: label.into(),
        }
    }

    pub fn id(&self) -> u64 { self.id }
}
"#;
        let result = skeleton("rs", source);
        assert!(result.contains("pub struct Widget {"));
        assert!(result.contains("pub label: String,"));
        assert!(result.contains("impl Widget {"));
        assert!(result.contains("pub fn build("));
        assert!(result.contains(") -> Self { /* ... */ }"));
        assert!(result.contains("pub fn id(&self) -> u64 { /* ... */ }"));
        assert!(!result.contains("println!"));
        assert!(result.ends_with('}'));
    }

    #[test]
    fn test_go_and_ts_skeletons_elide_function_bodies_only() {
        let go_source = r#"package server

type Config struct {
    Host string
    Port int
}

func (c *Config) Start(opts struct { Debug bool }) error {
    println("starting")
    return nil
}
"#;
        let go_skel = skeleton("go", go_source);
        assert!(go_skel.contains("type Config struct {"));
        assert!(go_skel.contains("Port int"));
        assert!(go_skel.contains("func (c *Config) Start(opts struct { /* ... */ }")
            || go_skel.contains("func (c *Config) Start"));
        assert!(!go_skel.contains("println"));

        let ts_source = r#"export interface Session {
    id: string;
}

export class Client {
    async connect(url: string): Promise<void> {
        const res = await fetch(url);
        console.log(res);
    }
}

export const helper = (id: string) => {
    return id.trim();
};
"#;
        let ts_skel = skeleton("ts", ts_source);
        assert!(ts_skel.contains("export interface Session {"));
        assert!(ts_skel.contains("export class Client {"));
        assert!(ts_skel.contains("async connect(url: string): Promise<void> { /* ... */ }"));
        assert!(ts_skel.contains("export const helper = (id: string) => { /* ... */ }"));
        assert!(!ts_skel.contains("console.log"));
    }

    #[test]
    fn test_python_skeleton_keeps_multiline_def_and_class() {
        let source = r#"from typing import Optional

class Service:
    def fetch(
        self,
        key: str,
    ) -> Optional[str]:
        secret = "abc"
        return secret
"#;
        let result = skeleton("py", source);
        assert!(result.contains("class Service:"));
        assert!(result.contains(") -> Optional[str]:"));
        assert!(result.contains("        ..."));
        assert!(!result.contains("secret = \"abc\""));
    }
}
