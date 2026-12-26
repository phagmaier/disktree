use std::sync::Arc;

use eframe::egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Galley, Painter, Pos2,
    TextFormat,
    emath::GuiRounding,
    epaint::{FontColorTransferFunction, text::VariationCoords},
    text::LayoutJob,
};

const FAMILY: &str = "Archivo";
const ASCENT: f32 = 0.878;
const DESCENT: f32 = 0.210;
const COVERAGE_GAMMA: f32 = 0.85;
const ELLIPSIS: char = '…';

#[derive(Clone, Copy)]
pub struct TextStyle {
    size: f32,
    weight: f32,
    tracking: f32,
}

impl TextStyle {
    pub const fn new(size: f32, weight: f32) -> Self {
        Self {
            size,
            weight,
            tracking: 0.0,
        }
    }

    pub const fn tracked(self, tracking: f32) -> Self {
        Self { tracking, ..self }
    }

    pub fn baseline_in_line(self, top: f32, line_height: f32) -> f32 {
        let ascent = (ASCENT * self.size).round();
        let descent = (DESCENT * self.size).round();
        (top + (line_height - ascent - descent) / 2.0 + ascent).floor()
    }

    pub fn trailing_space(self) -> f32 {
        self.tracking * self.size
    }

    fn format(self) -> TextFormat {
        TextFormat {
            font_id: FontId::proportional(self.size),
            extra_letter_spacing: self.tracking * self.size,
            color: Color32::PLACEHOLDER,
            coords: VariationCoords::new([(b"wght", self.weight)]),
            ..Default::default()
        }
    }
}

pub fn install_font(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    let archivo = FontData::from_static(include_bytes!("../assets/Archivo-wdth-wght.ttf"));
    fonts.font_data.insert(FAMILY.to_owned(), Arc::new(archivo));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec![FAMILY.to_owned()]);
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        style.visuals.text_options.color_transfer_function =
            FontColorTransferFunction::Gamma(COVERAGE_GAMMA);
    });
}

pub fn measure(painter: &Painter, text: &str, style: TextStyle) -> Arc<Galley> {
    painter.layout_job(LayoutJob::single_section(text.to_owned(), style.format()))
}

pub fn fit(painter: &Painter, text: &str, style: TextStyle, width: f32) -> Option<Arc<Galley>> {
    let whole = measure(painter, text, style);
    if whole.size().x <= width {
        return Some(whole);
    }
    let ends: Vec<_> = text.char_indices().map(|(end, _)| end).skip(2).collect();
    let shorten = |end: usize| measure(painter, &format!("{}{ELLIPSIS}", &text[..end]), style);
    let fitting = ends.partition_point(|&end| shorten(end).size().x <= width);
    let longest = ends[..fitting].last()?;
    Some(shorten(*longest))
}

pub fn wrap(painter: &Painter, text: &str, style: TextStyle, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), style.format());
    job.wrap.max_width = width;
    painter.layout_job(job)
}

pub fn draw(painter: &Painter, x: f32, baseline: f32, galley: Arc<Galley>, color: Color32) {
    let scale = painter.pixels_per_point();
    let snapped = Pos2::new(x, baseline).round_to_pixels(scale);
    draw_gliding(painter, snapped.x, snapped.y, galley, color);
}

pub fn draw_gliding(painter: &Painter, x: f32, baseline: f32, galley: Arc<Galley>, color: Color32) {
    let Some(row) = galley.rows.first() else {
        return;
    };
    let Some(glyph) = row.glyphs.first() else {
        return;
    };
    let top = baseline - row.pos.y - glyph.pos.y;
    painter.galley(Pos2::new(x, top), galley, color);
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, RawInput};

    use super::*;

    const STYLE: TextStyle = TextStyle::new(13.5, 600.0);

    #[test]
    fn a_name_is_shortened_to_the_longest_start_that_fits() {
        let ctx = Context::default();
        install_font(&ctx);
        let output = ctx.run_ui(RawInput::default(), |ui| {
            let painter = ui.painter();
            for name in ["nixos-27.05.iso", "2026-12-14 session.mkv", "node_modules"] {
                let starts: Vec<_> = (2..name.len())
                    .map(|kept| format!("{}{ELLIPSIS}", &name[..kept]))
                    .collect();
                for width in 10..200 {
                    let width = width as f32;
                    let fits = |text: &str| measure(painter, text, STYLE).size().x <= width;
                    let expected = if fits(name) {
                        Some(name)
                    } else {
                        starts
                            .iter()
                            .rev()
                            .map(String::as_str)
                            .find(|start| fits(start))
                    };
                    let shown = fit(painter, name, STYLE, width);
                    let shown = shown.as_ref().map(|galley| galley.text());
                    assert_eq!(shown, expected, "{name} in {width}");
                }
            }
        });
        output.drop_without_applying_deltas();
    }
}
