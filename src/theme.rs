use std::{
    fs,
    path::{Path, PathBuf},
};

use eframe::egui::{Color32, Context, CornerRadius, Id, Shadow, Stroke};
use serde::Deserialize;

use crate::tree::Kind;

pub const ON_HOLD: Color32 = Color32::WHITE;
pub const TILE_INK: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const STRIPE_RGB: [u8; 3] = [0x12, 0x12, 0x14];
pub const STRIPE_OPACITY: f32 = 0.16;

const PUBLISHED: &str = ".local/state/hermes/theme/colors.toml";

pub const LEGEND: [(Kind, &str); 5] = [
    (Kind::Nix, "Nix"),
    (Kind::Apps, "Apps & games"),
    (Kind::Projects, "Projects"),
    (Kind::Media, "Media"),
    (Kind::System, "System"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Color32,
    pub deep: Color32,
    pub surface: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub mid: Color32,
    pub red: Color32,
    pub on_red: Color32,
    pub hold: Color32,
}

#[derive(Deserialize)]
struct Published {
    mode: String,
    background: String,
    darker_background: String,
    surface: String,
    cell_hover: String,
    line: String,
    foreground: String,
    muted: String,
    accent: String,
    onred: String,
    selection: String,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(0x1c, 0x1c, 0x1e),
            deep: Color32::from_rgb(0x14, 0x14, 0x16),
            surface: Color32::from_rgb(0x23, 0x23, 0x26),
            hover: Color32::from_rgb(0x2a, 0x2a, 0x2e),
            line: Color32::from_rgb(0x36, 0x36, 0x3a),
            ink: Color32::from_rgb(0xe8, 0xe6, 0xe1),
            mid: Color32::from_rgb(0x9a, 0x98, 0x94),
            red: Color32::from_rgb(0xff, 0x4a, 0x3d),
            on_red: Color32::from_rgb(0x1c, 0x1c, 0x1e),
            hold: Color32::from_rgb(0x5c, 0x24, 0x20),
        }
    }
}

impl Palette {
    pub fn published_in(file: &Path) -> Self {
        fs::read_to_string(file)
            .ok()
            .and_then(|content| Self::parse(&content))
            .unwrap_or_default()
    }

    fn parse(content: &str) -> Option<Self> {
        let published: Published = toml::from_str(content).ok()?;
        if published.mode != "dark" {
            return None;
        }
        Some(Self {
            background: opaque(&published.background)?,
            deep: opaque(&published.darker_background)?,
            surface: opaque(&published.surface)?,
            hover: opaque(&published.cell_hover)?,
            line: opaque(&published.line)?,
            ink: opaque(&published.foreground)?,
            mid: opaque(&published.muted)?,
            red: opaque(&published.accent)?,
            on_red: opaque(&published.onred)?,
            hold: opaque(&published.selection)?,
        })
    }

    pub fn dim(&self) -> Color32 {
        self.hover.lerp_to_gamma(self.line, 1.0 / 3.0)
    }

    pub fn apply(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Id::NULL, self));
        ctx.all_styles_mut(|style| {
            let visuals = &mut style.visuals;
            visuals.panel_fill = self.background;
            visuals.menu_corner_radius = CornerRadius::ZERO;
            visuals.popup_shadow = Shadow::NONE;
            visuals.window_fill = self.deep;
            visuals.window_stroke = Stroke::new(1.0, self.line);
            visuals.text_cursor.stroke.color = self.ink;
            visuals.selection.bg_fill = self.line;
            visuals.selection.stroke.color = self.ink;
        });
    }
}

pub fn published_file(home: &Path) -> PathBuf {
    home.join(PUBLISHED)
}

pub fn palette(ctx: &Context) -> Palette {
    ctx.data(|data| data.get_temp(Id::NULL)).unwrap_or_default()
}

fn opaque(hex: &str) -> Option<Color32> {
    Color32::from_hex(hex)
        .ok()
        .filter(|color| color.is_opaque())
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

#[cfg(test)]
mod tests {
    use eframe::egui::Rgba;

    use super::*;

    const HERMES: &str = include_str!("../fixtures/hermes-colors.toml");

    fn contrast(one: Color32, other: Color32) -> f32 {
        let luminance = |color: Color32| {
            let color = Rgba::from(color);
            0.2126 * color.r() + 0.7152 * color.g() + 0.0722 * color.b()
        };
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn the_built_in_palette_is_the_one_hermes_publishes() {
        assert_eq!(Palette::parse(HERMES), Some(Palette::default()));
    }

    #[test]
    fn a_theme_is_used_whole_or_not_at_all() {
        let recoloured = HERMES.replace("accent = \"#ff4a3d\"", "accent = \"#ff8800\"");
        let expected = Palette {
            red: Color32::from_rgb(0xff, 0x88, 0x00),
            ..Palette::default()
        };
        assert_eq!(Palette::parse(&recoloured), Some(expected));
        for (from, to) in [
            ("mode = \"dark\"", "mode = \"light\""),
            ("cell_hover = \"#2a2a2e\"\n", ""),
            ("line = \"#36363a\"", "line = \"grey\""),
            ("line = \"#36363a\"", "line = \"#36363a80\""),
            ("line = \"#36363a\"", "line = "),
        ] {
            let broken = recoloured.replacen(from, to, 1);
            assert_ne!(broken, recoloured);
            assert_eq!(Palette::parse(&broken), None, "{to}");
        }
    }

    #[test]
    fn text_and_the_selection_stand_out_in_the_hermes_theme() {
        let palette = Palette::parse(HERMES).unwrap();
        for fill in [
            palette.background,
            palette.deep,
            palette.surface,
            palette.hover,
            palette.dim(),
        ] {
            for text in [palette.ink, palette.mid] {
                assert!(contrast(text, fill) >= 4.5, "{text:?} on {fill:?}");
            }
        }
        assert!(contrast(palette.on_red, palette.red) >= 4.5);
        assert!(contrast(ON_HOLD, palette.hold) >= 4.5);
        for (kind, name) in LEGEND {
            let fill = kind_color(kind);
            assert!(contrast(TILE_INK, fill) >= 4.5, "text on {name}");
            let edge = contrast(palette.red, fill).max(contrast(TILE_INK, fill));
            assert!(edge >= 3.0, "selection on {name}");
        }
        let mixed = kind_color(Kind::Mixed);
        assert!(contrast(palette.ink, mixed) >= 4.5);
        assert!(contrast(palette.red, mixed) >= 3.0);
    }
}
