use eframe::egui::{
    Color32, ColorImage, Context, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions,
};

use crate::theme::{self, STRIPE_OPACITY, STRIPE_RGB};

const TILE_SIDE: usize = 11;
const TILE_LINE_WIDTH: f32 = 1.6;
const SWATCH_SIDE: usize = 10;
const SWATCH_LINE_WIDTH: f32 = 2.0;
const SWATCH_PERIOD: f32 = 5.0;
const SAMPLES_PER_SIDE: usize = 8;

pub struct Stripes {
    tile: TextureHandle,
    swatch: TextureHandle,
}

impl Stripes {
    pub fn new(ctx: &Context) -> Self {
        let tile = stripe_image(TILE_SIDE, STRIPE_RGB, STRIPE_OPACITY, |x, y| {
            let distance = (x + y).rem_euclid(TILE_SIDE as f32);
            let nearest = distance.min(TILE_SIDE as f32 - distance);
            nearest / std::f32::consts::SQRT_2 < TILE_LINE_WIDTH / 2.0
        });
        let [red, green, blue, _] = theme::palette(ctx).mid.to_array();
        let swatch = stripe_image(SWATCH_SIDE, [red, green, blue], 1.0, |x, y| {
            ((x + y) / std::f32::consts::SQRT_2).rem_euclid(SWATCH_PERIOD) < SWATCH_LINE_WIDTH
        });
        Self {
            tile: ctx.load_texture("stripes", tile, TextureOptions::LINEAR_REPEAT),
            swatch: ctx.load_texture("stripe swatch", swatch, TextureOptions::LINEAR),
        }
    }

    pub fn cover(&self, painter: &Painter, rect: Rect, origin: Pos2) {
        let side = TILE_SIDE as f32;
        let uv = Rect::from_min_max(
            ((rect.min - origin) / side).to_pos2(),
            ((rect.max - origin) / side).to_pos2(),
        );
        let mut mesh = Mesh::with_texture(self.tile.id());
        mesh.add_rect_with_uv(rect, uv, Color32::WHITE);
        painter.add(Shape::mesh(mesh));
    }

    pub fn draw_swatch(&self, painter: &Painter, rect: Rect) {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(self.swatch.id(), rect, whole, Color32::WHITE);
    }
}

fn stripe_image(
    side: usize,
    [red, green, blue]: [u8; 3],
    opacity: f32,
    is_line: impl Fn(f32, f32) -> bool,
) -> ColorImage {
    let step = 1.0 / SAMPLES_PER_SIDE as f32;
    let coverage = |column: usize, row: usize| {
        let hits = (0..SAMPLES_PER_SIDE * SAMPLES_PER_SIDE)
            .filter(|sample| {
                let x = column as f32 + ((sample % SAMPLES_PER_SIDE) as f32 + 0.5) * step;
                let y = row as f32 + ((sample / SAMPLES_PER_SIDE) as f32 + 0.5) * step;
                is_line(x, y)
            })
            .count();
        hits as f32 * step * step
    };
    let pixels: Vec<u8> = (0..side * side)
        .flat_map(|index| {
            let alpha = coverage(index % side, index / side) * opacity * 255.0;
            [red, green, blue, alpha.round() as u8]
        })
        .collect();
    ColorImage::from_rgba_unmultiplied([side, side], &pixels)
}
