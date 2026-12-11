//! Persistence of user-pinned node coordinates and view preferences across sessions.

use std::collections::HashMap;

use db::kvp::KeyValueStore;
use gpui::{App, AppContext as _};
use serde::{Deserialize, Serialize};
use util::ResultExt as _;

use crate::grid_box_view::GridLayoutMode;
use crate::layout::Vec2;

const NAMESPACE: &str = "grid_box_layout";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersistedLayout {
    #[serde(default)]
    pub pinned: HashMap<String, PinnedNode>,
    #[serde(default)]
    pub layout_mode: GridLayoutMode,
    #[serde(default = "default_show_co_changes")]
    pub show_co_changes: bool,
}

fn default_show_co_changes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PinnedNode {
    pub x: f32,
    pub y: f32,
}

impl PersistedLayout {
    pub fn load(cx: &App, key: &str) -> Self {
        let store = KeyValueStore::global(cx);
        let Ok(Some(json)) = store.read_kvp(&scoped_key(key)) else {
            return Self::default();
        };
        serde_json::from_str(&json).unwrap_or_default()
    }

    pub fn save(&self, cx: &App, key: String) {
        let Ok(json) = serde_json::to_string(self) else {
            return;
        };
        let store = KeyValueStore::global(cx);
        cx.background_spawn(async move {
            store.write_kvp(scoped_key(&key), json).await.log_err();
        })
        .detach();
    }

    pub fn position(&self, path: &str) -> Option<Vec2> {
        let entry = self.pinned.get(path)?;
        Some(Vec2::new(entry.x, entry.y))
    }
}

fn scoped_key(key: &str) -> String {
    format!("{NAMESPACE}:{key}")
}
