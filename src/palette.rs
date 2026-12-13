use eframe::egui::{Color32, Visuals};

pub const INK: Color32 = Color32::from_rgb(38, 63, 56);
pub const PAPER: Color32 = Color32::from_rgb(246, 242, 233);
pub const SURFACE: Color32 = Color32::from_rgb(255, 252, 246);
pub const MUTED: Color32 = Color32::from_rgb(89, 102, 94);
pub const SAGE: Color32 = Color32::from_rgb(227, 235, 223);
pub const SELECTED: Color32 = Color32::from_rgb(200, 217, 198);
pub const SAGE_EDGE: Color32 = Color32::from_rgb(131, 151, 130);
pub const RULE: Color32 = Color32::from_rgb(197, 203, 190);
/// Lines between relatives in the tree, a little darker than RULE.
pub const LINE: Color32 = Color32::from_rgb(158, 170, 154);
pub const GRID: Color32 = Color32::from_rgb(217, 214, 200);
// Faint tints of SAGE and ROSE for people outside the close family.
pub const SAGE_TINT: Color32 = Color32::from_rgb(242, 244, 236);
pub const ROSE_TINT: Color32 = Color32::from_rgb(248, 238, 233);
pub const ROSE: Color32 = Color32::from_rgb(240, 222, 216);
pub const ROSE_EDGE: Color32 = Color32::from_rgb(178, 147, 139);
pub const PLUM: Color32 = Color32::from_rgb(105, 68, 73);
pub const BRASS: Color32 = Color32::from_rgb(220, 196, 148);
/// The frame around people with the flag picked in the flag menu.
pub const MARK: Color32 = Color32::from_rgb(214, 132, 28);

pub fn visuals() -> Visuals {
    let mut visuals = Visuals::light();
    visuals.panel_fill = PAPER;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = PAPER;
    visuals.faint_bg_color = PAPER;
    visuals.hyperlink_color = INK;
    visuals.error_fg_color = PLUM;
    visuals.window_stroke.color = RULE;
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke.color = INK;
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.fg_stroke.color = MUTED;
    widgets.noninteractive.bg_stroke.color = RULE;
    for (state, fill, border) in [
        (&mut widgets.inactive, SAGE, RULE),
        (&mut widgets.hovered, SELECTED, SAGE_EDGE),
        (&mut widgets.active, SELECTED, INK),
        (&mut widgets.open, SAGE, SAGE_EDGE),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke.color = border;
        state.fg_stroke.color = INK;
    }
    visuals
}
