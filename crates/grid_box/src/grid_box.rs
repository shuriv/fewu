pub mod canvas_element;
pub mod file_visuals;
pub mod grid_box_view;
pub mod indexer;
pub mod layout;
pub mod persistence;
pub mod skeleton;

pub use grid_box_view::{
    Camera2D, EdgeKind, GridBoxPresentation, GridBoxView, GridEdge, GridLayoutMode, GridNode,
    NodeId, WebScope,
};

use gpui::{App, KeyBinding, actions};
use workspace::Workspace;

actions!(
    grid_box,
    [
        /// Opens or toggles the Grid-Box spatial architecture graph in the active pane.
        ToggleGridBox,
        /// Switches Grid-Box between the structured cluster grid and the force-directed graph.
        ToggleLayoutMode,
        /// Pins or unpins the selected Grid-Box node at its current coordinates.
        PinSelectedNodes,
        /// Fits the entire architecture graph inside the current viewport.
        FitToView,
        /// Zooms into the Grid-Box canvas.
        ZoomIn,
        /// Zooms out of the Grid-Box canvas.
        ZoomOut,
        /// Clears all manually pinned node coordinates and re-runs automatic layout.
        ResetPins,
        /// Toggles Git co-change coupling edges on the graph.
        ToggleCoChanges,
        /// Opens the currently selected Grid-Box node in the workspace editor.
        OpenSelectedNode,
        /// Clears active search filter or node selection in Grid-Box.
        ClearSelection
    ]
);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", ToggleLayoutMode, Some("GridBox")),
        KeyBinding::new("p", PinSelectedNodes, Some("GridBox")),
        KeyBinding::new("f", FitToView, Some("GridBox")),
        KeyBinding::new("=", ZoomIn, Some("GridBox")),
        KeyBinding::new("+", ZoomIn, Some("GridBox")),
        KeyBinding::new("-", ZoomOut, Some("GridBox")),
        KeyBinding::new("c", ToggleCoChanges, Some("GridBox")),
        KeyBinding::new("enter", OpenSelectedNode, Some("GridBox")),
        KeyBinding::new("escape", ClearSelection, Some("GridBox")),
    ]);
    cx.observe_new(|workspace: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        GridBoxView::register(workspace, window, cx);
    })
    .detach();
}
