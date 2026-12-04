//! What the pen's side buttons do to the tool state.
//!
//! Momentary actions switch tool while a button is held and put everything back on release, even
//! when several overlap (eraser end held while the lasso button is pressed). One-shot actions
//! (click, double-click) change state once. All of it is plain state transitions on `ToolConfig`,
//! so it is tested without a window.

use crate::engine::eraser::EraserMode;
use crate::engine::pen::PenAction;

use super::state::{ActiveTool, ToolConfig};

/// A momentary action in progress and what to restore when it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Momentary {
    pub action: PenAction,
    pub prev_tool: ActiveTool,
    pub prev_eraser_mode: EraserMode,
}

/// What the caller must do beyond the tool-state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fired {
    Nothing,
    OpenRadial,
    Undo,
}

/// The tool a momentary action switches to.
pub fn tool_for(action: PenAction) -> Option<ActiveTool> {
    match action {
        PenAction::MomentaryStrokeEraser | PenAction::MomentaryPointEraser => Some(ActiveTool::Eraser),
        PenAction::SmartLasso => Some(ActiveTool::Lasso),
        PenAction::PanHand => Some(ActiveTool::PanHand),
        PenAction::LaserPointer => Some(ActiveTool::LaserPointer),
        _ => None,
    }
}

fn eraser_mode_for(action: PenAction) -> Option<EraserMode> {
    match action {
        PenAction::MomentaryStrokeEraser => Some(EraserMode::WholeStroke),
        PenAction::MomentaryPointEraser => Some(EraserMode::Precision),
        _ => None,
    }
}

/// A momentary action starts.
pub fn begin(tools: &mut ToolConfig, stack: &mut Vec<Momentary>, action: PenAction) {
    let Some(tool) = tool_for(action) else { return };
    if stack.iter().any(|m| m.action == action) {
        return;
    }
    stack.push(Momentary { action, prev_tool: tools.active_tool, prev_eraser_mode: tools.eraser_mode });
    tools.active_tool = tool;
    if let Some(mode) = eraser_mode_for(action) {
        tools.eraser_mode = mode;
    }
}

/// A momentary action ends: restore the tool, unless the user chose a different one meanwhile.
pub fn end(tools: &mut ToolConfig, stack: &mut Vec<Momentary>, action: PenAction) {
    let Some(i) = stack.iter().rposition(|m| m.action == action) else { return };
    let m = stack.remove(i);
    let Some(tool) = tool_for(action) else { return };
    let top_most = i == stack.len();
    if eraser_mode_for(action).is_some() {
        tools.eraser_mode = m.prev_eraser_mode;
    }
    if top_most && tools.active_tool == tool {
        tools.active_tool = m.prev_tool;
    } else if let Some(next) = stack.get_mut(i) {
        // Released out of order: hand our restore point to the action that was layered on top.
        next.prev_tool = m.prev_tool;
        next.prev_eraser_mode = m.prev_eraser_mode;
    }
}

/// A one-shot action (click or double-click).
pub fn fire(tools: &mut ToolConfig, action: PenAction) -> Fired {
    match action {
        PenAction::ToggleLastTool => {
            let target = tools.last_tool;
            if target != tools.active_tool {
                tools.last_tool = tools.active_tool;
                tools.active_tool = target;
                tools.tool_seen = target;
            }
            Fired::Nothing
        }
        PenAction::CycleFavoriteColors => {
            if tools.active_tool == ActiveTool::Highlighter {
                tools.hl_color_idx = (tools.hl_color_idx + 1) % tools.hl_colors.len();
            } else {
                tools.pen_color_idx = (tools.pen_color_idx + 1) % tools.pen_colors.len();
            }
            Fired::Nothing
        }
        PenAction::QuickToolRadial => Fired::OpenRadial,
        PenAction::Undo => Fired::Undo,
        // A momentary action bound to a click selects that tool and keeps it.
        a if a.is_momentary() => {
            if let Some(t) = tool_for(a) {
                tools.last_tool = tools.active_tool;
                tools.active_tool = t;
                tools.tool_seen = t;
                if let Some(m) = eraser_mode_for(a) {
                    tools.eraser_mode = m;
                }
            }
            Fired::Nothing
        }
        _ => Fired::Nothing,
    }
}

/// Remember the tool the user was on before the current one (for Toggle Last Tool). Call once a
/// frame while no momentary action is running.
pub fn track_tool(tools: &mut ToolConfig, stack: &[Momentary]) {
    if !stack.is_empty() {
        return;
    }
    if tools.active_tool != tools.tool_seen {
        tools.last_tool = tools.tool_seen;
        tools.tool_seen = tools.active_tool;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> ToolConfig {
        ToolConfig::default()
    }

    #[test]
    fn momentary_eraser_restores_the_pen_and_the_eraser_mode() {
        let mut t = tools();
        t.active_tool = ActiveTool::Pen;
        t.eraser_mode = EraserMode::Precision;
        let mut st = Vec::new();
        begin(&mut t, &mut st, PenAction::MomentaryStrokeEraser);
        assert_eq!((t.active_tool, t.eraser_mode), (ActiveTool::Eraser, EraserMode::WholeStroke));
        end(&mut t, &mut st, PenAction::MomentaryStrokeEraser);
        assert_eq!((t.active_tool, t.eraser_mode), (ActiveTool::Pen, EraserMode::Precision));
        assert!(st.is_empty());
    }

    #[test]
    fn point_eraser_uses_precision_mode_even_if_the_user_prefers_stroke_erasing() {
        let mut t = tools();
        t.eraser_mode = EraserMode::WholeStroke;
        let mut st = Vec::new();
        begin(&mut t, &mut st, PenAction::MomentaryPointEraser);
        assert_eq!(t.eraser_mode, EraserMode::Precision);
        end(&mut t, &mut st, PenAction::MomentaryPointEraser);
        assert_eq!(t.eraser_mode, EraserMode::WholeStroke);
    }

    #[test]
    fn overlapping_momentary_actions_unwind_in_either_order() {
        for first_released in [PenAction::SmartLasso, PenAction::MomentaryPointEraser] {
            let mut t = tools();
            t.active_tool = ActiveTool::Highlighter;
            let mut st = Vec::new();
            begin(&mut t, &mut st, PenAction::SmartLasso);
            begin(&mut t, &mut st, PenAction::MomentaryPointEraser);
            assert_eq!(t.active_tool, ActiveTool::Eraser);
            let second = if first_released == PenAction::SmartLasso { PenAction::MomentaryPointEraser } else { PenAction::SmartLasso };
            end(&mut t, &mut st, first_released);
            end(&mut t, &mut st, second);
            assert_eq!(t.active_tool, ActiveTool::Highlighter, "released {first_released:?} first");
            assert!(st.is_empty());
        }
    }

    #[test]
    fn a_tool_chosen_during_a_hold_is_not_overwritten_on_release() {
        let mut t = tools();
        t.active_tool = ActiveTool::Pen;
        let mut st = Vec::new();
        begin(&mut t, &mut st, PenAction::PanHand);
        t.active_tool = ActiveTool::Shapes; // user taps a toolbar button meanwhile
        end(&mut t, &mut st, PenAction::PanHand);
        assert_eq!(t.active_tool, ActiveTool::Shapes);
    }

    #[test]
    fn repeated_begin_and_unmatched_end_are_harmless() {
        let mut t = tools();
        let mut st = Vec::new();
        begin(&mut t, &mut st, PenAction::LaserPointer);
        begin(&mut t, &mut st, PenAction::LaserPointer);
        assert_eq!(st.len(), 1);
        end(&mut t, &mut st, PenAction::SmartLasso);
        assert_eq!(st.len(), 1);
        end(&mut t, &mut st, PenAction::LaserPointer);
        end(&mut t, &mut st, PenAction::LaserPointer);
        assert!(st.is_empty());
        // Non-momentary actions do nothing in `begin`.
        begin(&mut t, &mut st, PenAction::Undo);
        assert!(st.is_empty());
    }

    #[test]
    fn toggle_last_tool_swaps_between_two_tools() {
        let mut t = tools();
        t.active_tool = ActiveTool::Pen;
        t.tool_seen = ActiveTool::Pen;
        t.active_tool = ActiveTool::Eraser;
        track_tool(&mut t, &[]);
        assert_eq!(t.last_tool, ActiveTool::Pen);
        fire(&mut t, PenAction::ToggleLastTool);
        assert_eq!(t.active_tool, ActiveTool::Pen);
        fire(&mut t, PenAction::ToggleLastTool);
        assert_eq!(t.active_tool, ActiveTool::Eraser);
    }

    #[test]
    fn tool_tracking_ignores_momentary_switches() {
        let mut t = tools();
        t.active_tool = ActiveTool::Pen;
        t.tool_seen = ActiveTool::Pen;
        let mut st = Vec::new();
        begin(&mut t, &mut st, PenAction::MomentaryPointEraser);
        track_tool(&mut t, &st);
        assert_eq!(t.last_tool, tools().last_tool, "the held eraser is not 'the last tool'");
    }

    #[test]
    fn cycling_colors_wraps_and_follows_the_active_tool() {
        let mut t = tools();
        t.active_tool = ActiveTool::Pen;
        let n = t.pen_colors.len();
        for _ in 0..n {
            fire(&mut t, PenAction::CycleFavoriteColors);
        }
        assert_eq!(t.pen_color_idx, tools().pen_color_idx, "a full cycle returns to the start");
        t.active_tool = ActiveTool::Highlighter;
        let before = t.hl_color_idx;
        fire(&mut t, PenAction::CycleFavoriteColors);
        assert_eq!(t.hl_color_idx, (before + 1) % t.hl_colors.len());
    }

    #[test]
    fn click_actions_report_what_the_caller_must_do() {
        let mut t = tools();
        assert_eq!(fire(&mut t, PenAction::QuickToolRadial), Fired::OpenRadial);
        assert_eq!(fire(&mut t, PenAction::Undo), Fired::Undo);
        assert_eq!(fire(&mut t, PenAction::Disabled), Fired::Nothing);
        // A momentary action bound to a click selects its tool for good.
        fire(&mut t, PenAction::SmartLasso);
        assert_eq!(t.active_tool, ActiveTool::Lasso);
    }
}
