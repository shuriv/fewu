<p align="right">
  <strong>English</strong> · <a href="README.ru.md">Русский</a>
</p>

<p align="center">
  <img src="assets/branding/fewu-banner.svg" alt="fewu — Native Rust Editor, Grid-Box Canvas &amp; Agent Workspace" width="100%">
</p>

<p align="center">
  <a href="#why-fewu">Why fewu</a> ·
  <a href="#grid-box-architecture-canvas">Grid-Box</a> ·
  <a href="#ram-budget--lsp-governor">RAM &amp; LSP</a> ·
  <a href="#agent-chat--context-compressors">Agent Chat</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="#build-from-source">Build</a>
</p>

---

**fewu** is a native, GPU-rendered code editor written in Rust (`GPUI`). It starts from the [Zed](https://github.com/zed-industries/zed) / [Wu](https://github.com/dstrml/wu) engine and turns it into a stripped-down, opinionated workstation for **low-RAM machines**: no Electron, no accounts, no telemetry, real language-server resource control, a live spatial dependency graph, and built-in structural compression for local coding agents.

## Why fewu

| Capability | Electron IDEs | Stock Zed / Wu | **fewu** |
| :--- | :--- | :--- | :--- |
| **Runtime** | Chromium + Node | Native Rust (`GPUI`) | Native Rust (`GPUI`), zero webviews |
| **File Sidebar** | Static folder tree | Static folder tree | **Dual-mode `[ Files \| Web ]`**: classic tree + live Obsidian-style spring-physics file web |
| **Customization** | Digging through JSON | Theme picker + JSON | **Live `fewu Studio`**: 1-click themes, 6 live accent colors, UI density, font size, Activity Bar side |
| **Language Servers** | Eager background spawn | Always active by default | **Governor**: `on_demand` (default), `lazy_on_save`, `always_active` + idle auto-stop |
| **Memory Visibility** | External task manager | None | **Live status-bar RAM pill** (editor + child LSP/shell tree across Win/macOS/Linux) |
| **Agent Context** | Raw full-file dumps | Full file `@` mentions | **`@skeleton:` & `@subgraph:`** autocomplete + structural body elision |
| **Privacy** | Accounts & telemetry | Optional cloud | **Offline-first**: no login, no telemetry, Zed extensions compatible |

---

## Obsidian File Web & Grid-Box

Instead of clicking through six levels of directories, flip the left sidebar between **`Files`** (classic tree) and **`Web`** (a live Obsidian-style file web rendered on the GPU).

- **Right inside the left sidebar:** Click **`[ Files | Web ]`** at the top of the Project Panel or click **`Web`** in the title bar (`Shift+Click` opens a full-screen tab).
- **Real-time 60 FPS spring physics:** Nodes are glowing degree-scaled spheres connected by import threads (Rust, TS/JS, Python, Go), module structure links, and optional Git co-changes (`c`). Drag any node and the entire connected web stretches and settles elastically.
- **Two scopes (`All` / `Local`):** View the entire repository web or switch to **`Local`** to isolate the live neighborhood around your currently open editor file (which pulses with an accent halo and updates automatically as you switch tabs).
- **Smooth damped camera & instant open:** Scroll zooms smoothly toward the cursor; single-click any node in the sidebar web to open the file; press `/` to filter live, `f` to fit, or expand into a full tab with minimap, `Web / Grid` layout switching (`Tab`), and 1-click **`@skeleton:`** / **`@subgraph:`** copy.

---

## Live Customization (`fewu Studio`), Welcome Home & Zen Mode

- **Welcome & Project Studio Home:** Appears on clean startup and whenever no editor tabs are open — showing your project status, recent workspaces, 1-click File Web launch, and an inline live customization strip.
- **`Studio` Popover (Title Bar):** Click **`Studio`** (with the live accent dot) anytime to tweak **Theme** (`Fewu Dark`, `Fewu Ink`, `Fewu Light`), **6 live Accent Colors** (`Acid Lime`, `Electric Cyan`, `Ember Orange`, `Ultraviolet`, `Rose Coral`, `Solar Gold`), **UI Density** (`Compact / Default / Airy`), **Code Font Size**, **Activity Bar Side** (`Left / Right`), and **LSP Governor** — changes apply immediately and save to `settings.json`.
- **Focus / Zen Mode:** Click the maximize button in the title bar to collapse all docks into a distraction-free canvas and restore them with one click.

---

## RAM Budget & LSP Governor

Heavy language servers (`rust-analyzer`, `tsserver`, `pyright`) are usually the #1 reason an editor eats 2–4 GB of RAM while you are just reading code.

- **Cross-platform RAM Pill (`status_bar.memory_footprint_button`):** Tracks live resident memory (RSS) for **both** `fewu` and its live child process tree (LSP servers, formatters, terminals) on **Windows, macOS, and Linux** using incremental PID sampling. Click it to inspect breakdown, switch LSP mode, or stop all language servers in one click.
- **Language Server Governor (`global_lsp_settings.lsp_activation`):**
  - `on_demand` *(default)* — 0 LSP RAM on startup, clear **`LSP · Standby`** pill in the status bar; start servers only when you ask, auto-stops after idle inactivity.
  - `lazy_on_save` — shows **`LSP · On Save`**, wakes servers when you save a file, and releases them after idle timeout.
  - `always_active` — traditional eager LSP behavior.
- Configurable from **Onboarding**, **Settings → Languages & Tools**, the **LSP status pill**, or the **RAM pill**.

```json
{
  "theme": {
    "mode": "dark",
    "dark": "Fewu Dark",
    "light": "Fewu Light"
  },
  "global_lsp_settings": {
    "lsp_activation": "on_demand",
    "button": true
  },
  "status_bar": {
    "memory_footprint_button": true
  },
  "agent_chat": {
    "idle_shutdown_secs": 300
  }
}
```

---

## Agent Chat & Context Compressors

Run **Claude Code**, **Codex**, and **OpenCode** natively beside your buffers using your existing local CLI sessions — no extra API keys or wrapper accounts.

- Use `/` for commands, `$` for skills, and `@` for files/directories.
- Type **`@sk`** or **`@sub`** in the composer to pick **`@skeleton:`** or **`@subgraph:`** and flow straight into fuzzy file matching. Trailing punctuation (`@skeleton:src/main.rs.`) is preserved cleanly on send.
- **`@skeleton:<path>`** strips function bodies while preserving imports, types, structs, enums, traits, interfaces, classes, and multi-line signatures (Rust, TS/JS, Go, Python):

```rust
// skeleton: crates/grid_box/src/skeleton.rs
pub fn skeleton_for_file(path: &Path) -> Option<String> { /* ... */ }
pub fn subgraph_for_file(path: &Path) -> Option<String> { /* ... */ }
pub fn parse_compressor_token(token: &str) -> Option<(&str, &str)> { /* ... */ }
```

- **`@subgraph:<path>`** bundles the target file's skeleton together with its 1-hop import and importer neighbors discovered by Grid-Box.

---

## Visual System

`fewu` ships with a unified **Obsidian (`#131413`) + Warm Ivory (`#F6F3EC`) + Acid-Lime (`#C1E96D`)** design language across three built-in themes (`Fewu Dark`, `Fewu Ink`, `Fewu Light` in [`assets/themes/fewu/fewu.json`](assets/themes/fewu/fewu.json)):

- Crisp accent bottom indicators on active tabs and vertical focus rails on active Activity Bar panels.
- Two-column editorial **Welcome** dashboard with live LSP status and one-click Grid-Box launch.
- Custom 4-tile geometric mark across application icons, title bar, About dialog, and menus.

---

## Shortcuts

| Context | Action | Shortcut |
| :--- | :--- | :--- |
| Global | Open / toggle Grid-Box canvas | `Ctrl+K Ctrl+G` (`Cmd+K Cmd+G` on macOS) |
| Grid-Box | Switch Grid / Force layout | `Tab` |
| Grid-Box | Live node filter | `/` (`Enter` focuses first match) |
| Grid-Box | Fit graph to viewport | `f` |
| Grid-Box | Zoom in / out | `+` / `-` or scroll wheel |
| Grid-Box | Pin / unpin selected node | `p` or drag card |
| Grid-Box | Toggle Git co-change edges | `c` |
| Grid-Box | Open selected file | `Enter` or double-click |
| Grid-Box | Clear filter / selection | `Esc` |

---

## Build from Source

`fewu` pins Rust **1.97.1** in [`rust-toolchain.toml`](rust-toolchain.toml). Install platform prerequisites from the [Zed development docs](https://zed.dev/docs/development), then run:

```sh
git clone https://github.com/shuriv/fewu.git
cd fewu
cargo build -p wu
```

For an optimized binary:

```sh
# Fast optimized build (no ThinLTO wait)
cargo build --profile release-fast -p wu

# Full size-optimized release build
cargo build --release -p wu
```

> **Binary name:** The main Cargo package stays named `wu` for upstream CLI/updater script compatibility, so output binaries are written to `target/debug/wu.exe`, `target/release-fast/wu.exe`, or `target/release/wu.exe` (without `.exe` on Linux/macOS).

> **Windows build note:** Ensure `cmake` (for example from Visual Studio's CMake component) is on `PATH`. Local builds work out of the box even without optional MSVC Spectre-mitigated CRT libraries installed (`tooling/msvc_spectre_libs` links them when present and emits a warning instead of failing when absent).

---

## License

Licensed under **GPL-3.0-or-later** with **Apache-2.0** components where noted ([LICENSE-GPL](LICENSE-GPL), [LICENSE-APACHE](LICENSE-APACHE)). Derivative work of [Wu](https://github.com/dstrml/wu) and [Zed](https://github.com/zed-industries/zed).
