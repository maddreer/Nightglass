//! Draws the music: bars, blocks, a mirror, the waveform or two needles, in the theme's or the
//! artwork's colours. What it draws is measured in `spectrum`.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::solid;
use crate::spectrum::{Analyzer, Bar};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    Off,
    #[default]
    Bars,
    Blocks,
    Mirror,
    Wave,
    Needles,
    Stage,
    Skyline,
    Ring,
}

impl Style {
    pub const ALL: [Self; 9] = [Self::Bars, Self::Blocks, Self::Mirror, Self::Wave, Self::Needles, Self::Stage, Self::Skyline, Self::Ring, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Bars => "Bars",
            Self::Blocks => "Blocks",
            Self::Mirror => "Mirror",
            Self::Wave => "Wave",
            Self::Needles => "Needles",
            Self::Stage => "3D stage",
            Self::Skyline => "3D skyline",
            Self::Ring => "3D ring",
        }
    }

    /// Whether it is one of the 3D scenes, which want more room.
    pub fn solid(self) -> bool {
        matches!(self, Self::Stage | Self::Skyline | Self::Ring)
    }

    /// The one after this, for a key that steps through them.
    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Colors {
    /// The theme's accent colour.
    #[default]
    Accent,
    /// The playing artwork's colour.
    Artwork,
    /// Around the colour wheel from bass to treble.
    Rainbow,
    /// Green, amber and red by height, like a hi-fi's meters.
    Meter,
}

impl Colors {
    pub const ALL: [Self; 4] = [Self::Accent, Self::Artwork, Self::Rainbow, Self::Meter];

    /// The ones after these, for a key that steps through them.
    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|c| *c == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Accent => "Theme accent",
            Self::Artwork => "Album artwork",
            Self::Rainbow => "Rainbow",
            Self::Meter => "Hi-fi meter",
        }
    }
}

/// The colours to draw with, and how solidly.
#[derive(Clone, Copy)]
pub struct Paint {
    pub colors: Colors,
    pub accent: Color32,
    pub accent2: Color32,
    pub artwork: Option<Color32>,
    pub opacity: f32,
}

impl Paint {
    /// The colour `x` of the way from bass to treble and `y` of the way up.
    pub fn at(&self, x: f32, y: f32) -> Color32 {
        let color = match self.colors {
            Colors::Accent => self.accent.lerp_to_gamma(self.accent2, x),
            Colors::Artwork => self.artwork.map_or(self.accent, lift),
            Colors::Rainbow => egui::ecolor::Hsva::new(0.92 - 0.8 * x, 0.72, 1.0, 1.0).into(),
            Colors::Meter => {
                let (green, amber, red) = (Color32::from_rgb(64, 220, 120), Color32::from_rgb(250, 200, 60), Color32::from_rgb(255, 82, 72));
                if y < 0.6 { green.lerp_to_gamma(amber, (y / 0.6).powi(3)) } else { amber.lerp_to_gamma(red, ((y - 0.6) / 0.3).min(1.0)) }
            }
        };
        color.gamma_multiply(self.opacity)
    }
}

/// The artwork's colour made light enough to stand out on the same colour behind it.
fn lift(color: Color32) -> Color32 {
    let most = color.r().max(color.g()).max(color.b()).max(1);
    let scale = 255.0 / f32::from(most);
    let [r, g, b] = [color.r(), color.g(), color.b()].map(|c| (f32::from(c) * scale) as u8);
    Color32::from_rgb(r, g, b).lerp_to_gamma(Color32::WHITE, 0.35)
}

/// How many bars suit a space this wide.
pub fn bands(width: f32) -> usize {
    ((width / 14.0) as usize).clamp(12, 96)
}

/// Draws `style` in `rect`.
pub fn paint(painter: &Painter, rect: Rect, style: Style, a: &Analyzer, paint: Paint) {
    match style {
        Style::Off => {}
        Style::Bars => bars(painter, rect, &a.bars, paint),
        Style::Blocks => blocks(painter, rect, &a.bars, paint),
        Style::Mirror => mirror(painter, rect, &a.bars, paint),
        Style::Wave => wave(painter, rect, &a.scope, paint),
        Style::Needles => needles(painter, rect, a.needles, paint),
        // Solid things aren't see-through.
        Style::Stage => solid::stage(painter, rect, a, Paint { opacity: 1.0, ..paint }),
        Style::Skyline => solid::skyline(painter, rect, a, Paint { opacity: 1.0, ..paint }),
        Style::Ring => solid::ring(painter, rect, a, Paint { opacity: 1.0, ..paint }),
    }
}

/// Each bar with its place from bass to treble and its left and right edges.
fn columns(rect: Rect, bars: &[Bar]) -> impl Iterator<Item = (&Bar, f32, f32, f32)> {
    let step = rect.width() / bars.len().max(1) as f32;
    let gap = (step * 0.28).max(1.0);
    bars.iter().enumerate().map(move |(i, bar)| {
        let left = rect.left() + step * i as f32 + gap / 2.0;
        (bar, (i as f32 + 0.5) / bars.len() as f32, left, left + step - gap)
    })
}

/// A rectangle fading from one colour at its top to another at its bottom.
fn fade(mesh: &mut Mesh, rect: Rect, top: Color32, bottom: Color32) {
    let at = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(at, at + 1, at + 2);
    mesh.add_triangle(at + 1, at + 2, at + 3);
}

fn bars(painter: &Painter, rect: Rect, bars: &[Bar], paint: Paint) {
    let mut mesh = Mesh::default();
    for (bar, x, left, right) in columns(rect, bars) {
        let top = rect.bottom() - (rect.height() - 5.0) * bar.level;
        fade(&mut mesh, Rect::from_min_max(pos2(left, top), pos2(right, rect.bottom())), paint.at(x, bar.level), paint.at(x, 0.0).gamma_multiply(0.35));
        if bar.cap > 0.01 {
            let y = rect.bottom() - (rect.height() - 5.0) * bar.cap - 4.0;
            let cap = paint.at(x, bar.cap);
            fade(&mut mesh, Rect::from_min_max(pos2(left, y), pos2(right, y + 2.0)), cap, cap);
        }
    }
    painter.add(mesh);
}

fn blocks(painter: &Painter, rect: Rect, bars: &[Bar], paint: Paint) {
    let rows = ((rect.height() / 9.0) as usize).max(4);
    let step = rect.height() / rows as f32;
    let mut mesh = Mesh::default();
    for (bar, x, left, right) in columns(rect, bars) {
        let lit = (bar.level * rows as f32).round() as usize;
        let cap = (bar.cap * rows as f32).round() as usize;
        for row in 0..rows {
            let bottom = rect.bottom() - step * row as f32;
            let color = paint.at(x, (row as f32 + 0.5) / rows as f32);
            let color = if row < lit || (cap > 0 && row + 1 == cap) { color } else { color.gamma_multiply(0.09) };
            fade(&mut mesh, Rect::from_min_max(pos2(left, bottom - step + 2.0), pos2(right, bottom)), color, color);
        }
    }
    painter.add(mesh);
}

fn mirror(painter: &Painter, rect: Rect, bars: &[Bar], paint: Paint) {
    let middle = rect.center().y;
    let mut mesh = Mesh::default();
    for (bar, x, left, right) in columns(rect, bars) {
        let reach = (rect.height() / 2.0 * bar.level).max(1.0);
        let (tip, heart) = (paint.at(x, bar.level), paint.at(x, 0.0).gamma_multiply(0.45));
        fade(&mut mesh, Rect::from_min_max(pos2(left, middle - reach), pos2(right, middle)), tip, heart);
        fade(&mut mesh, Rect::from_min_max(pos2(left, middle), pos2(right, middle + reach)), heart, tip);
    }
    painter.add(mesh);
}

fn wave(painter: &Painter, rect: Rect, scope: &[f32], paint: Paint) {
    let last = scope.len().saturating_sub(1).max(1) as f32;
    let points: Vec<Pos2> =
        scope.iter().enumerate().map(|(i, s)| pos2(rect.left() + rect.width() * i as f32 / last, rect.center().y - s * rect.height() * 0.48)).collect();
    // A wide faint line under a thin bright one reads as a glow.
    for (width, strength) in [(9.0, 0.1), (5.0, 0.2), (2.0, 1.0)] {
        for (i, pair) in points.chunks(16).enumerate() {
            let from = i * 16;
            let line = points[from..(from + pair.len() + 1).min(points.len())].to_vec();
            painter.add(Shape::line(line, Stroke::new(width, paint.at(from as f32 / last, 0.0).gamma_multiply(strength))));
        }
    }
}

/// Two dials, left and right, side by side.
fn needles(painter: &Painter, rect: Rect, levels: [f32; 2], paint: Paint) {
    let height = rect.height().min(rect.width() / 4.0);
    let size = vec2(height * 1.7, height);
    for (side, level) in levels.into_iter().enumerate() {
        let x = rect.center().x + (side as f32 - 0.5) * (size.x + height * 0.2);
        let dial = Rect::from_center_size(pos2(x, rect.center().y), size);
        painter.rect_filled(dial, height * 0.08, Color32::from_black_alpha((90.0 * paint.opacity) as u8));
        let pivot = pos2(dial.center().x, dial.bottom() + height * 0.18);
        let reach = height * 0.92;
        let point = |t: f32, r: f32| {
            let angle = (t - 0.5) * 1.5;
            pivot + vec2(angle.sin(), -angle.cos()) * r
        };
        for tick in 0..=20 {
            let t = tick as f32 / 20.0;
            let long = tick % 5 == 0;
            // The loud end is marked, whatever the colours.
            let color = if t > 0.8 { Color32::from_rgb(255, 82, 72).gamma_multiply(paint.opacity) } else { paint.at(t, t).gamma_multiply(0.8) };
            painter.line_segment([point(t, reach), point(t, reach * if long { 0.88 } else { 0.94 })], Stroke::new(if long { 2.0 } else { 1.0 }, color));
        }
        let clipped = painter.with_clip_rect(dial.intersect(painter.clip_rect()));
        clipped.line_segment([pivot, point(level, reach * 0.9)], Stroke::new(2.0, paint.at(level, level)));
        clipped.circle_filled(pivot, height * 0.26, paint.at(0.0, 0.0).gamma_multiply(0.5));
    }
}
