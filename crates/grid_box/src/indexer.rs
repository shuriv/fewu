//! Lightweight background indexer that extracts file nodes (code, config,
//! documents, images, audio/video, archives), streaming static import
//! dependencies (Rust, TS/JS, Python, Go, C/C++, Ruby, Lua), and Git co-change coupling.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use project::ProjectPath;

use crate::{EdgeKind, GridEdge, GridNode, NodeId};

const IGNORED_DIRECTORIES: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    "out",
    ".next",
    ".turbo",
    "__pycache__",
    ".venv",
    "venv",
    "vendor",
    ".idea",
    ".vs",
    ".vscode",
    ".cache",
    "bin",
    "obj",
    "Debug",
    "Release",
    "x64",
    "CMakeFiles",
    ".gradle",
    ".dart_tool",
    "Pods",
    "coverage",
    ".mypy_cache",
    ".pytest_cache",
];

const IGNORED_FILES: &[&str] = &[
    "Cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lockb",
    "go.sum",
    ".DS_Store",
    "Thumbs.db",
];

const SPECIAL_FILENAMES: &[&str] = &[
    "Dockerfile",
    "Makefile",
    "GNUmakefile",
    "Justfile",
    "Gemfile",
    "Rakefile",
    "Vagrantfile",
    "Procfile",
    "CMakeLists.txt",
    "LICENSE",
    "README",
    "CHANGELOG",
    ".gitignore",
    ".gitattributes",
    ".gitmodules",
    ".dockerignore",
    ".editorconfig",
    ".env",
    ".env.local",
    ".env.example",
    ".env.development",
    ".env.production",
];

const SOURCE_EXTENSIONS: &[&str] = &[
    // Systems & compiled languages
    "rs", "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx", "inl", "ipp", "cs", "csx", "csproj",
    "sln", "fs", "fsi", "fsx", "go", "zig", "nim", "odin", "v", "java", "kt", "kts", "swift",
    "scala", "sc", "dart", "wasm", "wat",
    // Web, scripting & functional languages
    "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "py", "pyi", "pyw", "rb", "rake",
    "gemspec", "php", "phtml", "lua", "luau", "ex", "exs", "erl", "hrl", "hs", "lhs", "ml", "mli",
    "jl", "r", "rmd", "elm", "gleam", "cairo", "coffee", "roc", "vy", "tcl", "ipynb",
    // Frontend & shaders
    "html", "htm", "css", "scss", "sass", "less", "vue", "svelte", "astro", "wgsl", "glsl", "hlsl",
    "vert", "frag", "metal",
    // Query, schema & shells
    "sql", "surql", "sqlite", "db", "psql", "graphql", "gql", "prisma", "proto", "sh", "bash",
    "zsh", "fish", "ksh", "ps1", "psm1", "psd1", "bat", "cmd",
    // Config, IaC & structured data
    "yaml", "yml", "json", "jsonc", "json5", "jsonl", "geojson", "toml", "xml", "xaml", "plist",
    "xsd", "xsl", "ini", "cfg", "conf", "env", "properties", "kdl", "nix", "tf", "tfvars", "hcl",
    "cmake", "dockerfile", "diff", "patch", "lock",
    // Documents & spreadsheets
    "md", "mdx", "markdown", "txt", "rtf", "log", "pdf", "doc", "docx", "odt", "pages", "xls",
    "xlsx", "csv", "tsv", "ods", "parquet", "ppt", "pptx", "odp", "key", "tex", "rst", "adoc",
    "epub",
    // Images & vector graphics
    "svg", "png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "tiff", "tif", "avif", "psd", "heic",
    // Audio & video
    "mp3", "wav", "ogg", "flac", "aac", "m4a", "opus", "wma", "mid", "midi", "mp4", "mov", "mkv",
    "webm", "avi", "wmv", "flv", "m4v",
    // Archives & fonts
    "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar", "zst", "ttf", "otf", "woff", "woff2",
    "eot",
];

const IMPORT_PARSEABLE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "svelte", "vue", "py", "pyi", "go",
    "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx", "rb", "lua", "luau",
];

pub const MAX_FILES_TO_INDEX: usize = 600;
const MAX_IMPORT_PARSE_BYTES: u64 = 256 * 1024;
const MAX_CO_CHANGE_FILES_PER_COMMIT: usize = 12;
const MAX_CO_CHANGE_EDGES: usize = 80;
const MIN_CO_CHANGE_COUNT: usize = 2;

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub id: NodeId,
    pub project_path: ProjectPath,
    pub abs_path: PathBuf,
}

/// Returns true when `path` is a project file that should appear in the Obsidian Web / Grid-Box graph.
pub fn is_indexable_source(path: &Path) -> bool {
    if path.components().any(|component| match component {
        Component::Normal(name) => IGNORED_DIRECTORIES
            .iter()
            .any(|ignored| name == *ignored),
        _ => false,
    }) {
        return false;
    }
    if let Some(file_name) = path.file_name().and_then(|name| name.to_str()) {
        if IGNORED_FILES
            .iter()
            .any(|ignored| file_name.eq_ignore_ascii_case(ignored))
        {
            return false;
        }
        if SPECIAL_FILENAMES
            .iter()
            .any(|special| file_name.eq_ignore_ascii_case(special))
            || file_name.starts_with(".env.")
        {
            return true;
        }
    }
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    SOURCE_EXTENSIONS
        .iter()
        .any(|supported| extension.eq_ignore_ascii_case(supported))
}

pub fn is_import_parseable(extension: &str) -> bool {
    IMPORT_PARSEABLE_EXTENSIONS
        .iter()
        .any(|supported| extension.eq_ignore_ascii_case(supported))
}

/// Indexes project files into graph nodes and directed dependency edges.
/// Import parsing streams one small source file at a time (never reads media/binary/huge files).
pub fn index(files: Vec<SourceFile>) -> (Vec<GridNode>, Vec<GridEdge>) {
    let mut nodes = Vec::with_capacity(files.len().min(MAX_FILES_TO_INDEX));
    let mut edges = Vec::new();
    let mut seen_edges: HashSet<(NodeId, NodeId)> = HashSet::new();

    // Normalized relative path -> NodeId lookup tables.
    let mut by_exact_path: HashMap<String, NodeId> = HashMap::new();
    let mut by_file_name: HashMap<String, Vec<NodeId>> = HashMap::new();
    let mut by_stem_path: HashMap<String, Vec<NodeId>> = HashMap::new();
    let mut by_dir_path: HashMap<String, Vec<NodeId>> = HashMap::new();
    let mut by_crate_module: HashMap<String, NodeId> = HashMap::new();
    let mut go_module_paths: Vec<String> = Vec::new();
    let mut checked_go_roots: HashSet<PathBuf> = HashSet::new();

    for file in files.into_iter().take(MAX_FILES_TO_INDEX) {
        let rel_display = normalize_path(&file.project_path.path.as_std_path().to_string_lossy());
        let label = file
            .project_path
            .path
            .file_name()
            .unwrap_or(&rel_display)
            .to_string();
        let cluster = derive_cluster(&rel_display);
        let extension = file
            .abs_path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let id = file.id;
        by_exact_path.insert(rel_display.clone(), id);
        by_file_name
            .entry(label.to_ascii_lowercase())
            .or_default()
            .push(id);
        let stem_key = strip_extension(&rel_display);
        by_stem_path.entry(stem_key).or_default().push(id);

        let dir_key = rel_display
            .rsplit_once('/')
            .map_or(String::new(), |(dir, _)| dir.to_string());
        by_dir_path.entry(dir_key).or_default().push(id);

        if extension == "rs" {
            register_rust_module_keys(&rel_display, id, &mut by_crate_module);
        } else if extension == "go" {
            if let Some(root) = derive_go_mod_root(&file.abs_path, &rel_display)
                && checked_go_roots.insert(root.clone())
                && let Some(module_path) = read_go_module_path(&root)
            {
                go_module_paths.push(module_path);
            }
        }

        nodes.push(GridNode {
            id,
            path: file.project_path,
            abs_path: file.abs_path,
            path_display: rel_display,
            label,
            cluster,
            extension,
        });
    }

    // Stream import extraction one source file at a time with strict size & extension guards.
    for node in &nodes {
        if !is_import_parseable(&node.extension) {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&node.abs_path) else {
            continue;
        };
        if metadata.len() == 0 || metadata.len() > MAX_IMPORT_PARSE_BYTES {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&node.abs_path) else {
            continue;
        };
        let targets = extract_imports(
            &node.path_display,
            &node.extension,
            &text,
            &by_exact_path,
            &by_file_name,
            &by_stem_path,
            &by_dir_path,
            &by_crate_module,
            &go_module_paths,
        );
        for to_id in targets {
            if to_id != node.id && seen_edges.insert((node.id, to_id)) {
                edges.push(GridEdge {
                    from: node.id,
                    to: to_id,
                    kind: EdgeKind::Import,
                });
            }
        }
    }

    // Add gentle structural web links (`EdgeKind::DirectoryLink`) so sibling files
    // and sub-directories weave into a unified Obsidian-style web even for config/doc files.
    let mut import_degree: HashMap<NodeId, usize> = HashMap::new();
    let mut undirected_seen: HashSet<(NodeId, NodeId)> = HashSet::new();
    for edge in &edges {
        *import_degree.entry(edge.from).or_default() += 1;
        *import_degree.entry(edge.to).or_default() += 1;
        let pair = if edge.from.0 < edge.to.0 {
            (edge.from, edge.to)
        } else {
            (edge.to, edge.from)
        };
        undirected_seen.insert(pair);
    }

    let node_label_by_id: HashMap<NodeId, &str> =
        nodes.iter().map(|node| (node.id, node.label.as_str())).collect();

    let mut dir_hubs: HashMap<String, NodeId> = HashMap::new();
    for (dir, member_ids) in &by_dir_path {
        if member_ids.is_empty() {
            continue;
        }
        let hub = *member_ids
            .iter()
            .max_by_key(|&&id| {
                let label = node_label_by_id.get(&id).copied().unwrap_or("");
                let is_entry = matches!(
                    label,
                    "lib.rs"
                        | "mod.rs"
                        | "main.rs"
                        | "index.ts"
                        | "index.tsx"
                        | "index.js"
                        | "__init__.py"
                        | "main.go"
                        | "README.md"
                        | "Cargo.toml"
                        | "package.json"
                ) as usize;
                (is_entry, import_degree.get(&id).copied().unwrap_or(0))
            })
            .unwrap_or(&member_ids[0]);
        dir_hubs.insert(dir.clone(), hub);

        for &member_id in member_ids {
            if member_id == hub {
                continue;
            }
            let pair = if hub.0 < member_id.0 {
                (hub, member_id)
            } else {
                (member_id, hub)
            };
            if undirected_seen.insert(pair) {
                edges.push(GridEdge {
                    from: hub,
                    to: member_id,
                    kind: EdgeKind::DirectoryLink,
                });
            }
        }
    }

    // Link each subdirectory hub to its nearest ancestor directory hub to form one cohesive web.
    for (dir, &hub) in &dir_hubs {
        if dir.is_empty() {
            continue;
        }
        let mut cursor = dir.as_str();
        while let Some((parent, _)) = cursor.rsplit_once('/') {
            if let Some(&parent_hub) = dir_hubs.get(parent)
                && parent_hub != hub
            {
                let pair = if parent_hub.0 < hub.0 {
                    (parent_hub, hub)
                } else {
                    (hub, parent_hub)
                };
                if undirected_seen.insert(pair) {
                    edges.push(GridEdge {
                        from: parent_hub,
                        to: hub,
                        kind: EdgeKind::DirectoryLink,
                    });
                }
                break;
            }
            cursor = parent;
        }
        if !dir.contains('/')
            && let Some(&root_hub) = dir_hubs.get("")
            && root_hub != hub
        {
            let pair = if root_hub.0 < hub.0 {
                (root_hub, hub)
            } else {
                (hub, root_hub)
            };
            if undirected_seen.insert(pair) {
                edges.push(GridEdge {
                    from: root_hub,
                    to: hub,
                    kind: EdgeKind::DirectoryLink,
                });
            }
        }
    }

    (nodes, edges)
}

/// Discovers Git co-change coupling edges across the given repository roots.
/// Runs synchronously via `git log` so callers should invoke this off the UI thread.
pub fn collect_git_co_changes(roots: &[PathBuf], nodes: &[GridNode]) -> Vec<GridEdge> {
    let mut path_to_node: HashMap<String, NodeId> = HashMap::with_capacity(nodes.len());
    for node in nodes {
        path_to_node.insert(node.path_display.clone(), node.id);
    }

    let mut pair_counts: HashMap<(NodeId, NodeId), usize> = HashMap::new();
    for root in roots {
        let Ok(output) = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["log", "-n", "80", "--name-only", "--pretty=format:---COMMIT---"])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let log_text = String::from_utf8_lossy(&output.stdout);
        for commit_block in log_text.split("---COMMIT---") {
            let mut touched: Vec<NodeId> = Vec::new();
            for raw_line in commit_block.lines() {
                let line = normalize_path(raw_line.trim());
                if line.is_empty() {
                    continue;
                }
                if let Some(&id) = path_to_node.get(&line)
                    && !touched.contains(&id)
                {
                    touched.push(id);
                }
            }
            if touched.len() < 2 || touched.len() > MAX_CO_CHANGE_FILES_PER_COMMIT {
                continue;
            }
            for left_idx in 0..touched.len() {
                for right_idx in (left_idx + 1)..touched.len() {
                    let (a, b) = if touched[left_idx].0 < touched[right_idx].0 {
                        (touched[left_idx], touched[right_idx])
                    } else {
                        (touched[right_idx], touched[left_idx])
                    };
                    *pair_counts.entry((a, b)).or_default() += 1;
                }
            }
        }
    }

    let mut ranked: Vec<((NodeId, NodeId), usize)> = pair_counts
        .into_iter()
        .filter(|(_, count)| *count >= MIN_CO_CHANGE_COUNT)
        .collect();
    ranked.sort_by(|left, right| right.1.cmp(&left.1));

    ranked
        .into_iter()
        .take(MAX_CO_CHANGE_EDGES)
        .map(|((from, to), weight)| GridEdge {
            from,
            to,
            kind: EdgeKind::GitCoChange {
                weight: weight.min(u16::MAX as usize) as u16,
            },
        })
        .collect()
}

/// Finds 1-hop incoming and outgoing import neighbors on disk near `target_file`
/// for `@subgraph:` context compression.
pub fn discover_file_neighbors(root: &Path, target_file: &Path) -> Vec<PathBuf> {
    let mut collected = Vec::new();
    collect_disk_sources(root, root, &mut collected);

    let mut source_files = Vec::with_capacity(collected.len());
    let mut target_id = None;
    let canonical_target =
        std::fs::canonicalize(target_file).unwrap_or_else(|_| target_file.to_path_buf());

    for (index, (rel, abs)) in collected.into_iter().enumerate() {
        let id = NodeId(index as u64);
        let canonical_abs = std::fs::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
        if canonical_abs == canonical_target {
            target_id = Some(id);
        }
        if let Ok(rel_path) = util::rel_path::RelPath::from_unix_str(Path::new(&rel)) {
            source_files.push(SourceFile {
                id,
                project_path: ProjectPath {
                    worktree_id: project::WorktreeId::from_usize(0),
                    path: rel_path.into(),
                },
                abs_path: abs,
            });
        }
    }

    let Some(target_node_id) = target_id else {
        return Vec::new();
    };
    let (nodes, edges) = index(source_files);
    let mut neighbor_ids: HashSet<NodeId> = HashSet::new();
    for edge in edges {
        if !matches!(edge.kind, EdgeKind::Import) {
            continue;
        }
        if edge.from == target_node_id {
            neighbor_ids.insert(edge.to);
        } else if edge.to == target_node_id {
            neighbor_ids.insert(edge.from);
        }
    }

    nodes
        .into_iter()
        .filter(|node| neighbor_ids.contains(&node.id))
        .map(|node| node.abs_path)
        .take(12)
        .collect()
}

fn collect_disk_sources(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    if out.len() >= MAX_FILES_TO_INDEX {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_FILES_TO_INDEX {
            break;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if IGNORED_DIRECTORIES.iter().any(|ignored| *ignored == name_str) {
                continue;
            }
            collect_disk_sources(root, &path, out);
        } else if file_type.is_file()
            && let Ok(rel) = path.strip_prefix(root)
            && is_indexable_source(rel)
        {
            out.push((normalize_path(&rel.to_string_lossy()), path));
        }
    }
}

fn derive_go_mod_root(abs_path: &Path, rel_path: &str) -> Option<PathBuf> {
    let depth = rel_path.split('/').count();
    let mut current = abs_path;
    for _ in 0..depth {
        current = current.parent()?;
    }
    Some(current.to_path_buf())
}

fn read_go_module_path(root: &Path) -> Option<String> {
    let content = std::fs::read_to_string(root.join("go.mod")).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("module ") {
            let module = rest.trim().trim_matches('"');
            if !module.is_empty() {
                return Some(module.to_string());
            }
        }
    }
    None
}

fn derive_cluster(rel_path: &str) -> String {
    let parts: Vec<&str> = rel_path.split('/').collect();
    match parts.as_slice() {
        ["crates", crate_name, ..] => format!("crates/{crate_name}"),
        ["src", sub, _, ..] => format!("src/{sub}"),
        [top, _, ..] => (*top).to_string(),
        _ => "root".to_string(),
    }
}

fn normalize_path(raw: &str) -> String {
    raw.replace('\\', "/")
}

fn strip_extension(path: &str) -> String {
    match path.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => path.to_string(),
    }
}

fn register_rust_module_keys(
    rel_path: &str,
    id: NodeId,
    by_crate_module: &mut HashMap<String, NodeId>,
) {
    if let Some((prefix, after_src)) = rel_path.split_once("/src/") {
        let stem = strip_extension(after_src);
        let module_path = stem.strip_suffix("/mod").unwrap_or(&stem);
        let module_colons = module_path.replace('/', "::");
        by_crate_module.insert(format!("{prefix}::crate::{module_colons}"), id);
        if let Some(crate_name) = prefix.rsplit('/').next() {
            let normalized_crate = crate_name.replace('-', "_");
            by_crate_module.insert(format!("ext::{normalized_crate}::{module_colons}"), id);
        }
    } else if let Some(after_src) = rel_path.strip_prefix("src/") {
        let stem = strip_extension(after_src);
        let module_path = stem.strip_suffix("/mod").unwrap_or(&stem);
        let module_colons = module_path.replace('/', "::");
        by_crate_module.insert(format!("root::crate::{module_colons}"), id);
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_imports(
    rel_path: &str,
    extension: &str,
    text: &str,
    by_exact_path: &HashMap<String, NodeId>,
    by_file_name: &HashMap<String, Vec<NodeId>>,
    by_stem_path: &HashMap<String, Vec<NodeId>>,
    by_dir_path: &HashMap<String, Vec<NodeId>>,
    by_crate_module: &HashMap<String, NodeId>,
    go_module_paths: &[String],
) -> Vec<NodeId> {
    match extension {
        "rs" => extract_rust_imports(rel_path, text, by_exact_path, by_crate_module),
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" | "svelte" | "vue" => {
            extract_js_imports(rel_path, text, by_exact_path, by_stem_path)
        }
        "py" | "pyi" => extract_python_imports(rel_path, text, by_stem_path),
        "go" => extract_go_imports(text, by_dir_path, go_module_paths),
        "c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "hxx" => {
            extract_cpp_imports(rel_path, text, by_exact_path, by_file_name)
        }
        "rb" => extract_ruby_imports(rel_path, text, by_exact_path, by_stem_path),
        "lua" | "luau" => extract_lua_imports(rel_path, text, by_stem_path),
        _ => Vec::new(),
    }
}

fn extract_rust_imports(
    rel_path: &str,
    text: &str,
    by_exact_path: &HashMap<String, NodeId>,
    by_crate_module: &HashMap<String, NodeId>,
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);
    let parent_dir = dir.rsplit_once('/').map_or("", |(p, _)| p);
    let crate_prefix = rel_path
        .split_once("/src/")
        .map_or("root", |(prefix, _)| prefix);

    for line in text.lines() {
        let trimmed = line.trim();
        let mod_stmt = trimmed
            .strip_prefix("pub(crate) ")
            .or_else(|| trimmed.strip_prefix("pub(super) "))
            .or_else(|| trimmed.strip_prefix("pub "))
            .unwrap_or(trimmed);

        if let Some(rest) = mod_stmt.strip_prefix("mod ")
            && let Some(mod_name) = rest.strip_suffix(';')
        {
            let mod_name = mod_name.trim();
            for candidate in [
                join_rel(dir, &format!("{mod_name}.rs")),
                join_rel(dir, &format!("{mod_name}/mod.rs")),
            ] {
                if let Some(&id) = by_exact_path.get(&candidate) {
                    resolved.push(id);
                }
            }
        }

        if let Some(after_use) = mod_stmt.strip_prefix("use ") {
            let path_part = after_use.trim_end_matches(';').trim();
            if let Some(after_crate) = path_part.strip_prefix("crate::") {
                let first_two = first_segments(after_crate, 2);
                for segs in [first_two, first_segments(after_crate, 1)] {
                    let key = format!("{crate_prefix}::crate::{segs}");
                    if let Some(&id) = by_crate_module.get(&key) {
                        resolved.push(id);
                    }
                }
            } else if let Some(after_super) = path_part.strip_prefix("super::") {
                let seg = first_segments(after_super, 1);
                if !seg.is_empty() {
                    for base in [dir, parent_dir] {
                        for candidate in [
                            join_rel(base, &format!("{seg}.rs")),
                            join_rel(base, &format!("{seg}/mod.rs")),
                        ] {
                            if let Some(&id) = by_exact_path.get(&candidate) {
                                resolved.push(id);
                            }
                        }
                    }
                }
            } else if let Some(after_self) = path_part.strip_prefix("self::") {
                let seg = first_segments(after_self, 1);
                if !seg.is_empty() {
                    for candidate in [
                        join_rel(dir, &format!("{seg}.rs")),
                        join_rel(dir, &format!("{seg}/mod.rs")),
                    ] {
                        if let Some(&id) = by_exact_path.get(&candidate) {
                            resolved.push(id);
                        }
                    }
                }
            } else if let Some((crate_ident, rest)) = path_part.split_once("::") {
                let first_two = first_segments(rest, 2);
                for segs in [first_two, first_segments(rest, 1)] {
                    let key = format!("ext::{crate_ident}::{segs}");
                    if let Some(&id) = by_crate_module.get(&key) {
                        resolved.push(id);
                    }
                }
                let root_mod_key = format!("ext::{crate_ident}::{crate_ident}");
                if let Some(&id) = by_crate_module.get(&root_mod_key) {
                    resolved.push(id);
                }
            }
        }
    }

    resolved
}

fn extract_js_imports(
    rel_path: &str,
    text: &str,
    by_exact_path: &HashMap<String, NodeId>,
    by_stem_path: &HashMap<String, Vec<NodeId>>,
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);

    for line in text.lines() {
        let trimmed = line.trim();
        let is_import_line = trimmed.starts_with("import ")
            || trimmed.starts_with("export ")
            || trimmed.contains("require(");
        if !is_import_line {
            continue;
        }
        for spec in extract_quoted_literals(trimmed) {
            let candidate_base = if spec.starts_with("./") || spec.starts_with("../") {
                normalize_rel_segments(&join_rel(dir, spec))
            } else if let Some(stripped) = spec.strip_prefix("@/").or_else(|| spec.strip_prefix("~/"))
            {
                format!("src/{stripped}")
            } else {
                continue;
            };

            if let Some(&id) = by_exact_path.get(&candidate_base) {
                resolved.push(id);
                continue;
            }
            let stem_candidate = strip_extension(&candidate_base);
            if let Some(ids) = by_stem_path.get(&stem_candidate) {
                resolved.extend(ids.iter().copied());
            } else {
                let index_candidate = format!("{candidate_base}/index");
                if let Some(ids) = by_stem_path.get(&index_candidate) {
                    resolved.extend(ids.iter().copied());
                }
            }
        }
    }
    resolved
}

fn extract_python_imports(
    rel_path: &str,
    text: &str,
    by_stem_path: &HashMap<String, Vec<NodeId>>,
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("from ")
            && let Some((module_spec, _)) = rest.split_once(" import ")
        {
            let module_spec = module_spec.trim();
            if module_spec.starts_with('.') {
                let dots = module_spec.chars().take_while(|ch| *ch == '.').count();
                let mut base = dir.to_string();
                for _ in 1..dots {
                    base = base
                        .rsplit_once('/')
                        .map_or(String::new(), |(p, _)| p.to_string());
                }
                let remainder = module_spec[dots..].replace('.', "/");
                let candidate = join_rel(&base, &remainder);
                if let Some(ids) = by_stem_path.get(&candidate) {
                    resolved.extend(ids.iter().copied());
                }
            } else {
                let candidate = module_spec.replace('.', "/");
                if let Some(ids) = by_stem_path.get(&candidate) {
                    resolved.extend(ids.iter().copied());
                }
            }
        }
    }
    resolved
}

fn extract_go_imports(
    text: &str,
    by_dir_path: &HashMap<String, Vec<NodeId>>,
    go_module_paths: &[String],
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let mut in_import_block = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("import (") {
            in_import_block = true;
            continue;
        }
        if in_import_block {
            if trimmed.starts_with(')') {
                in_import_block = false;
                continue;
            }
        } else if !trimmed.starts_with("import ") {
            continue;
        }

        for spec in extract_quoted_literals(trimmed) {
            let mut matched_rel: Option<&str> = None;
            for module_path in go_module_paths {
                let prefix = format!("{module_path}/");
                if let Some(rel_pkg) = spec.strip_prefix(&prefix) {
                    matched_rel = Some(rel_pkg);
                    break;
                }
            }
            if let Some(rel_dir) = matched_rel {
                if let Some(ids) = by_dir_path.get(rel_dir) {
                    // Link to the primary file in that Go package directory (cap fan-out).
                    resolved.extend(ids.iter().copied().take(3));
                }
            } else if let Some(ids) = by_dir_path.get(spec) {
                resolved.extend(ids.iter().copied().take(3));
            }
        }
    }
    resolved
}

fn extract_cpp_imports(
    rel_path: &str,
    text: &str,
    by_exact_path: &HashMap<String, NodeId>,
    by_file_name: &HashMap<String, Vec<NodeId>>,
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);

    for line in text.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix("#include") else {
            continue;
        };
        let rest = rest.trim_start();
        let include_spec = if let Some(inner) = rest.strip_prefix('"') {
            inner.split('"').next()
        } else if let Some(inner) = rest.strip_prefix('<') {
            inner.split('>').next()
        } else {
            None
        };
        let Some(spec) = include_spec.filter(|spec| !spec.is_empty()) else {
            continue;
        };
        let normalized_spec = normalize_path(spec);
        let relative_candidate = normalize_rel_segments(&join_rel(dir, &normalized_spec));
        if let Some(&id) = by_exact_path
            .get(&relative_candidate)
            .or_else(|| by_exact_path.get(&normalized_spec))
        {
            resolved.push(id);
            continue;
        }
        let include_file_name = normalized_spec
            .rsplit('/')
            .next()
            .unwrap_or(&normalized_spec)
            .to_ascii_lowercase();
        if let Some(ids) = by_file_name.get(&include_file_name)
            && ids.len() == 1
        {
            resolved.push(ids[0]);
        }
    }
    resolved
}

fn extract_ruby_imports(
    rel_path: &str,
    text: &str,
    by_exact_path: &HashMap<String, NodeId>,
    by_stem_path: &HashMap<String, Vec<NodeId>>,
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);

    for line in text.lines() {
        let trimmed = line.trim();
        let is_relative = trimmed.starts_with("require_relative ");
        if !is_relative && !trimmed.starts_with("require ") {
            continue;
        }
        for spec in extract_quoted_literals(trimmed) {
            let candidate = if is_relative {
                normalize_rel_segments(&join_rel(dir, spec))
            } else {
                normalize_rel_segments(spec)
            };
            if let Some(&id) = by_exact_path.get(&candidate) {
                resolved.push(id);
            } else if let Some(ids) = by_stem_path.get(&strip_extension(&candidate)) {
                resolved.extend(ids.iter().copied().take(2));
            }
        }
    }
    resolved
}

fn extract_lua_imports(
    rel_path: &str,
    text: &str,
    by_stem_path: &HashMap<String, Vec<NodeId>>,
) -> Vec<NodeId> {
    let mut resolved = Vec::new();
    let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);

    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("require") {
            continue;
        }
        for spec in extract_quoted_literals(trimmed) {
            let slash_spec = spec.replace('.', "/");
            if let Some(ids) = by_stem_path.get(&slash_spec) {
                resolved.extend(ids.iter().copied().take(2));
            } else if let Some(ids) = by_stem_path.get(&join_rel(dir, &slash_spec)) {
                resolved.extend(ids.iter().copied().take(2));
            }
        }
    }
    resolved
}

fn first_segments(path: &str, count: usize) -> String {
    path.split("::")
        .take(count)
        .map(|part| part.split(['{', ' ', ';']).next().unwrap_or(part).trim())
        .filter(|part| !part.is_empty() && *part != "*")
        .collect::<Vec<_>>()
        .join("::")
}

fn extract_quoted_literals(line: &str) -> Vec<&str> {
    let mut results = Vec::new();
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let quote = bytes[index];
        if quote == b'\'' || quote == b'"' {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != quote {
                end += 1;
            }
            if end < bytes.len() {
                results.push(&line[start..end]);
            }
            index = end + 1;
        } else {
            index += 1;
        }
    }
    results
}

fn join_rel(dir: &str, child: &str) -> String {
    if dir.is_empty() {
        child.to_string()
    } else if child.is_empty() {
        dir.to_string()
    } else {
        format!("{dir}/{child}")
    }
}

fn normalize_rel_segments(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_indexable_source_filters_build_dirs() {
        assert!(is_indexable_source(Path::new(
            "crates/grid_box/src/grid_box.rs"
        )));
        assert!(is_indexable_source(Path::new("src/App.tsx")));
        assert!(is_indexable_source(Path::new("README.md")));
        assert!(is_indexable_source(Path::new("assets/logo.png")));
        assert!(is_indexable_source(Path::new("media/demo.mp4")));
        assert!(is_indexable_source(Path::new("media/track.mp3")));
        assert!(is_indexable_source(Path::new("docs/manual.pdf")));
        assert!(is_indexable_source(Path::new("docs/spec.docx")));
        assert!(is_indexable_source(Path::new("icons/brand.svg")));
        assert!(is_indexable_source(Path::new("src/Program.cs")));
        assert!(is_indexable_source(Path::new("Dockerfile")));
        assert!(!is_indexable_source(Path::new("target/debug/main.rs")));
        assert!(!is_indexable_source(Path::new("node_modules/pkg/index.ts")));
        assert!(!is_indexable_source(Path::new("Cargo.lock")));
        assert!(is_import_parseable("cpp"));
        assert!(!is_import_parseable("png"));
        assert!(!is_import_parseable("mp4"));
        assert!(!is_import_parseable("pdf"));
        assert!(!is_import_parseable("docx"));
    }

    #[test]
    fn test_extract_cpp_local_includes() {
        let mut by_exact = HashMap::new();
        by_exact.insert("src/ui/settings_box.hpp".to_string(), NodeId(10));
        by_exact.insert("include/core/config.h".to_string(), NodeId(11));
        let mut by_name = HashMap::new();
        by_name.insert("settings_box.hpp".to_string(), vec![NodeId(10)]);
        by_name.insert("config.h".to_string(), vec![NodeId(11)]);

        let source = r#"#include "settings_box.hpp"
#include <core/config.h>
#include <vector>
"#;
        let targets = extract_cpp_imports("src/ui/settings_box.cpp", source, &by_exact, &by_name);
        assert!(targets.contains(&NodeId(10)));
        assert!(targets.contains(&NodeId(11)));
    }

    #[test]
    fn test_normalize_rel_segments_resolves_parent_dirs() {
        assert_eq!(
            normalize_rel_segments("src/components/../utils/math"),
            "src/utils/math"
        );
        assert_eq!(normalize_rel_segments("src/./index"), "src/index");
    }

    #[test]
    fn test_extract_rust_super_and_self_imports() {
        let mut by_exact = HashMap::new();
        by_exact.insert("src/alpha.rs".to_string(), NodeId(1));
        by_exact.insert("src/sub/child.rs".to_string(), NodeId(2));
        let by_crate = HashMap::new();

        let from_sub = extract_rust_imports(
            "src/sub/mod.rs",
            "use super::alpha::Item;\nuse self::child::Helper;\n",
            &by_exact,
            &by_crate,
        );
        assert!(from_sub.contains(&NodeId(1)));
        assert!(from_sub.contains(&NodeId(2)));
    }

    #[test]
    fn test_extract_go_local_module_imports() {
        let mut by_dir = HashMap::new();
        by_dir.insert("internal/store".to_string(), vec![NodeId(7)]);
        let modules = vec!["github.com/example/app".to_string()];
        let source = r#"package main

import (
    "fmt"
    "github.com/example/app/internal/store"
)
"#;
        let targets = extract_go_imports(source, &by_dir, &modules);
        assert_eq!(targets, vec![NodeId(7)]);
    }
}
