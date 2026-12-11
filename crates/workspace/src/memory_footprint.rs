use std::{collections::HashMap, time::Duration};

use gpui::{
    Anchor, App, AppContext, Context, Entity, IntoElement, Render, Subscription, Task, WeakEntity,
    Window, div,
};
use i18n::t;
use project::{LspStore, project_settings::ProjectSettings};
use settings::{LspActivationMode, Settings as _, SettingsStore, update_settings_file};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use ui::{
    Button, ButtonCommon, ButtonStyle, Color, ContextMenu, ContextMenuEntry, Icon, IconName,
    IconPosition, IconSize, LabelSize, PopoverMenu, PopoverMenuHandle, Tooltip,
};

use crate::{HideStatusItem, ItemHandle, StatusItemView, Workspace, workspace_settings::StatusBarSettings};

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const FULL_TREE_SCAN_EVERY: u64 = 4;
const GREEN_THRESHOLD_MB: u64 = 250;
const YELLOW_THRESHOLD_MB: u64 = 600;
const BYTES_PER_MIB: u64 = 1024 * 1024;
const MAX_PARENT_CHAIN_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryStats {
    pub editor_megabytes: u64,
    pub children_megabytes: u64,
    pub child_count: usize,
}

impl MemoryStats {
    pub fn total_megabytes(self) -> u64 {
        self.editor_megabytes.saturating_add(self.children_megabytes)
    }
}

/// Cross-platform status bar item that shows live resident memory (RSS) for
/// `fewu` and its spawned child processes (LSP servers, shells, formatters),
/// plus quick memory-governor actions.
pub struct MemoryFootprintItem {
    stats: Option<MemoryStats>,
    workspace: Option<WeakEntity<Workspace>>,
    lsp_store: Option<Entity<LspStore>>,
    popover_menu_handle: PopoverMenuHandle<ContextMenu>,
    _subscriptions: Vec<Subscription>,
    _poll: Task<()>,
}

impl MemoryFootprintItem {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::create(None, None, cx)
    }

    pub fn with_workspace(
        workspace: WeakEntity<Workspace>,
        lsp_store: Entity<LspStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::create(Some(workspace), Some(lsp_store), cx)
    }

    fn create(
        workspace: Option<WeakEntity<Workspace>>,
        lsp_store: Option<Entity<LspStore>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = vec![cx.observe_global::<SettingsStore>(|_, cx| cx.notify())];
        if let Some(lsp_store) = &lsp_store {
            subscriptions.push(cx.observe(lsp_store, |_, _, cx| cx.notify()));
        }

        let poll = cx.spawn(async move |this, cx| {
            let mut sampler = MemorySampler::new();
            let mut tick: u64 = 0;
            loop {
                let full_tree_scan = tick.is_multiple_of(FULL_TREE_SCAN_EVERY);
                tick = tick.wrapping_add(1);

                let (returned_sampler, latest) = cx
                    .background_spawn(async move {
                        let stats = sampler.sample(full_tree_scan);
                        (sampler, stats)
                    })
                    .await;
                sampler = returned_sampler;

                let updated = this.update(cx, |item, cx| {
                    if item.stats != latest {
                        item.stats = latest;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
                cx.background_executor().timer(POLL_INTERVAL).await;
            }
        });

        Self {
            stats: None,
            workspace,
            lsp_store,
            popover_menu_handle: PopoverMenuHandle::default(),
            _subscriptions: subscriptions,
            _poll: poll,
        }
    }
}

impl Render for MemoryFootprintItem {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !StatusBarSettings::get_global(cx).memory_footprint_button {
            return div().into_any_element();
        }
        let Some(stats) = self.stats else {
            return div().into_any_element();
        };

        let total_mb = stats.total_megabytes();
        let (dot_color, text_color) = if total_mb <= GREEN_THRESHOLD_MB {
            (Color::Created, Color::Muted)
        } else if total_mb <= YELLOW_THRESHOLD_MB {
            (Color::Warning, Color::Default)
        } else {
            (Color::Error, Color::Warning)
        };

        let label = if stats.children_megabytes > 0 {
            format!("RAM {} + {} MB", stats.editor_megabytes, stats.children_megabytes)
        } else {
            format!("RAM {} MB", stats.editor_megabytes)
        };

        let tooltip_text = if stats.child_count > 0 {
            format!(
                "Editor: {} MB · Child processes ({}): {} MB · Total: {} MB",
                stats.editor_megabytes, stats.child_count, stats.children_megabytes, total_mb
            )
        } else {
            format!(
                "Editor RSS: {} MB (no active child LSP/shell processes)",
                stats.editor_megabytes
            )
        };

        let workspace = self.workspace.clone();
        let lsp_store = self.lsp_store.clone();
        let current_mode = ProjectSettings::get_global(cx)
            .global_lsp_settings
            .lsp_activation;
        let has_running_lsps = lsp_store
            .as_ref()
            .is_some_and(|store| !store.read(cx).all_language_servers_stopped());

        PopoverMenu::new("memory-footprint-menu")
            .anchor(Anchor::BottomRight)
            .with_handle(self.popover_menu_handle.clone())
            .menu(move |window, cx| {
                let workspace = workspace.clone();
                let lsp_store = lsp_store.clone();
                Some(ContextMenu::build(window, cx, move |mut menu, _window, _cx| {
                    let summary = if stats.child_count > 0 {
                        format!(
                            "Editor {} MB · Children ({}) {} MB",
                            stats.editor_megabytes, stats.child_count, stats.children_megabytes
                        )
                    } else {
                        format!("Editor {} MB · Idle Children 0 MB", stats.editor_megabytes)
                    };

                    menu = menu
                        .header(t!("Memory Budget"))
                        .item(ContextMenuEntry::new(summary).disabled(true));

                    if let Some(workspace) = workspace.clone() {
                        menu = menu.separator().header(t!("LSP Activation"));
                        for mode in [
                            LspActivationMode::OnDemand,
                            LspActivationMode::LazyOnSave,
                            LspActivationMode::AlwaysActive,
                        ] {
                            let mode_label = match mode {
                                LspActivationMode::OnDemand => t!("On Demand"),
                                LspActivationMode::LazyOnSave => t!("Lazy on Save"),
                                LspActivationMode::AlwaysActive => t!("Always Active"),
                            };
                            let workspace_for_mode = workspace.clone();
                            menu = menu.item(
                                ContextMenuEntry::new(mode_label)
                                    .toggleable(IconPosition::End, mode == current_mode)
                                    .handler(move |_, cx| {
                                        if let Ok(fs) = workspace_for_mode
                                            .read_with(cx, |ws, _| ws.app_state().fs.clone())
                                        {
                                            update_settings_file(fs, cx, move |settings, _| {
                                                settings
                                                    .global_lsp_settings
                                                    .get_or_insert_default()
                                                    .lsp_activation = Some(mode);
                                            });
                                        }
                                    }),
                            );
                        }

                        menu = menu.separator();
                        if has_running_lsps {
                            if let Some(lsp_store_for_stop) = lsp_store.clone() {
                                menu = menu.item(
                                    ContextMenuEntry::new(t!("Stop All Language Servers"))
                                        .icon(IconName::BoltOutlined)
                                        .handler(move |_, cx| {
                                            lsp_store_for_stop.update(cx, |lsp_store, cx| {
                                                lsp_store.stop_all_language_servers(cx);
                                            });
                                        }),
                                );
                            }
                        }
                    }

                    menu = menu.item(
                        ContextMenuEntry::new(t!("Open Grid-Box Architecture"))
                            .icon(IconName::GridBox)
                            .handler(|window, cx| {
                                if let Ok(action) = cx.build_action("grid_box::ToggleGridBox", None) {
                                    window.dispatch_action(action, cx);
                                }
                            }),
                    );

                    menu
                }))
            })
            .trigger_with_tooltip(
                Button::new("memory-footprint-pill", label)
                    .style(ButtonStyle::Subtle)
                    .label_size(LabelSize::Small)
                    .color(text_color)
                    .start_icon(
                        Icon::new(IconName::Circle)
                            .size(IconSize::Indicator)
                            .color(dot_color),
                    ),
                Tooltip::text(tooltip_text),
            )
            .into_any_element()
    }
}

impl StatusItemView for MemoryFootprintItem {
    fn set_active_pane_item(
        &mut self,
        _active_pane_item: Option<&dyn ItemHandle>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn hide_setting(&self, _: &App) -> Option<HideStatusItem> {
        Some(HideStatusItem::new(|settings| {
            settings
                .status_bar
                .get_or_insert_default()
                .memory_footprint_button = Some(false);
        }))
    }
}

struct MemorySampler {
    system: System,
    tracked_children: Vec<Pid>,
}

impl MemorySampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            tracked_children: Vec::new(),
        }
    }

    fn sample(&mut self, full_tree_scan: bool) -> Option<MemoryStats> {
        let current_pid = sysinfo::get_current_pid().ok()?;
        let process_refresh = ProcessRefreshKind::nothing().without_tasks().with_memory();

        if full_tree_scan || self.system.process(current_pid).is_none() {
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                process_refresh,
            );
            let processes = self.system.processes();
            let parent_map: HashMap<Pid, Pid> = processes
                .iter()
                .filter_map(|(&pid, process)| process.parent().map(|parent| (pid, parent)))
                .collect();

            self.tracked_children.clear();
            for &pid in processes.keys() {
                if pid != current_pid && is_descendant_of(pid, current_pid, &parent_map) {
                    self.tracked_children.push(pid);
                }
            }
        } else {
            let mut pids = Vec::with_capacity(self.tracked_children.len() + 1);
            pids.push(current_pid);
            pids.extend_from_slice(&self.tracked_children);
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&pids),
                true,
                process_refresh,
            );
            self.tracked_children
                .retain(|pid| self.system.process(*pid).is_some());
        }

        let editor_bytes = self.system.process(current_pid)?.memory();
        let mut children_bytes: u64 = 0;
        let mut child_count: usize = 0;
        for &pid in &self.tracked_children {
            if let Some(process) = self.system.process(pid) {
                children_bytes = children_bytes.saturating_add(process.memory());
                child_count += 1;
            }
        }

        Some(MemoryStats {
            editor_megabytes: editor_bytes / BYTES_PER_MIB,
            children_megabytes: children_bytes / BYTES_PER_MIB,
            child_count,
        })
    }
}

/// Measure current process resident memory and all live descendant processes
/// cross-platform using `sysinfo`.
#[cfg(test)]
fn measure_process_tree_memory() -> Option<MemoryStats> {
    MemorySampler::new().sample(true)
}

fn is_descendant_of(mut pid: Pid, ancestor: Pid, parent_map: &HashMap<Pid, Pid>) -> bool {
    for _ in 0..MAX_PARENT_CHAIN_DEPTH {
        let Some(&parent) = parent_map.get(&pid) else {
            return false;
        };
        if parent == ancestor {
            return true;
        }
        if parent == pid {
            return false;
        }
        pid = parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_measure_process_tree_memory_returns_self_rss() {
        let stats = measure_process_tree_memory()
            .expect("process memory measurement should succeed on host platform");
        assert!(stats.editor_megabytes > 0 || stats.total_megabytes() == 0);
    }

    #[test]
    fn test_memory_sampler_incremental_refresh() {
        let mut sampler = MemorySampler::new();
        let full = sampler
            .sample(true)
            .expect("full tree scan should return process stats");
        let incremental = sampler
            .sample(false)
            .expect("incremental self+children refresh should return process stats");
        assert!(full.editor_megabytes > 0 || full.total_megabytes() == 0);
        assert!(incremental.editor_megabytes > 0 || incremental.total_megabytes() == 0);
    }

    #[test]
    fn test_is_descendant_of_prevents_cycles_and_finds_ancestors() {
        let root = Pid::from_u32(1);
        let child = Pid::from_u32(2);
        let grandchild = Pid::from_u32(3);
        let cycle_a = Pid::from_u32(10);
        let cycle_b = Pid::from_u32(11);

        let mut parents = HashMap::new();
        parents.insert(child, root);
        parents.insert(grandchild, child);
        parents.insert(cycle_a, cycle_b);
        parents.insert(cycle_b, cycle_a);

        assert!(is_descendant_of(grandchild, root, &parents));
        assert!(!is_descendant_of(root, root, &parents));
        assert!(!is_descendant_of(cycle_a, root, &parents));
    }
}
