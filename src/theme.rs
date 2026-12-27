use eframe::egui::{Color32, Context, CornerRadius, Shadow, Stroke};

use crate::tree::Kind;

pub const BACKGROUND: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
pub const DEEP: Color32 = Color32::from_rgb(0x14, 0x14, 0x16);
pub const SURFACE: Color32 = Color32::from_rgb(0x23, 0x23, 0x26);
pub const HOVER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2e);
pub const DIM: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x32);
pub const LINE: Color32 = Color32::from_rgb(0x36, 0x36, 0x3a);
pub const INK: Color32 = Color32::from_rgb(0xe8, 0xe6, 0xe1);
pub const MID: Color32 = Color32::from_rgb(0x9a, 0x98, 0x94);
pub const RED: Color32 = Color32::from_rgb(0xff, 0x4a, 0x3d);
pub const ON_RED: Color32 = BACKGROUND;
pub const HOLD: Color32 = Color32::from_rgb(0x5c, 0x24, 0x20);
pub const ON_HOLD: Color32 = Color32::WHITE;
pub const REVERSIBLE_HOLD: Color32 = LINE;
pub const REVERSIBLE_HELD: Color32 = INK;
pub const TILE_INK: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const STRIPE_RGB: [u8; 3] = [0x12, 0x12, 0x14];
pub const STRIPE_OPACITY: f32 = 0.16;

pub const LEGEND: [(Kind, &str); 5] = [
    (Kind::Nix, "Nix"),
    (Kind::Apps, "Apps & games"),
    (Kind::Projects, "Projects"),
    (Kind::Media, "Media"),
    (Kind::System, "System"),
];

pub fn style_popups_and_text_fields(ctx: &Context) {
    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        visuals.menu_corner_radius = CornerRadius::ZERO;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_fill = DEEP;
        visuals.window_stroke = Stroke::new(1.0, LINE);
        visuals.text_cursor.stroke.color = INK;
        visuals.selection.bg_fill = LINE;
        visuals.selection.stroke.color = INK;
    });
}

pub fn kind_color(kind: Kind) -> Color32 {
    match kind {
        Kind::Nix => Color32::from_rgb(0x70, 0x99, 0xda),
        Kind::Apps => Color32::from_rgb(0xcd, 0x95, 0x4f),
        Kind::Projects => Color32::from_rgb(0x46, 0x9d, 0x78),
        Kind::Media => Color32::from_rgb(0xc0, 0x76, 0xaa),
        Kind::System => Color32::from_rgb(0x90, 0x8e, 0x94),
        Kind::Mixed => Color32::from_rgb(0x3e, 0x3e, 0x42),
    }
}
