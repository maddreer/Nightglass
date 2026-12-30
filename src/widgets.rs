//! Nightglass's own controls, drawn with egui: buttons, bars, pictures and the like. They know nothing
//! of pages or the library; `app::views` builds those from them.

use egui::{Align, Color32, Layout, Rect, Response, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};

use crate::skin::{Button, Track, skin};
use crate::theme::{GOLD, Icon, TEAL, bold, medium, p, semibold};
use crate::tidal::Quality;

/// A tier's badge, as the player shows the quality playing: "MAX" in gold, "HIGH" in teal.
pub fn tier_badge(quality: Quality) -> egui::Button<'static> {
    let color = tier_color(quality);
    egui::Button::new(RichText::new(quality.name().to_uppercase()).font(bold(11.0)).color(color)).fill(color.gamma_multiply(0.14)).corner_radius(4.0)
}

/// A tier to choose, in its colour, highlighted when it's the one chosen.
pub fn tier_choice(ui: &mut Ui, quality: Quality, chosen: Quality) -> Response {
    ui.add(egui::Button::selectable(quality == chosen, RichText::new(quality.name()).color(tier_color(quality))))
}

/// A tier to choose from a menu: a radio button, the tier's badge and what it streams, the whole
/// row clickable.
pub fn tier_row(ui: &mut Ui, quality: Quality, chosen: Quality) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    // Anywhere on the row counts, over its badge and text too.
    if ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, 6.0, p().surface_hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let (center, color) = (pos2(rect.left() + 16.0, rect.center().y), tier_color(quality));
    ui.painter().circle_stroke(center, 7.0, Stroke::new(1.5, if quality == chosen { color } else { p().secondary }));
    if quality == chosen {
        ui.painter().circle_filled(center, 3.5, color);
    }
    let layout = egui::UiBuilder::new().max_rect(rect.with_min_x(rect.left() + 34.0)).layout(Layout::left_to_right(Align::Center));
    let mut row = ui.new_child(layout);
    row.add(tier_badge(quality).min_size(vec2(46.0, 0.0)).sense(Sense::hover()));
    row.add(egui::Label::new(RichText::new(quality.about()).size(13.0).color(p().secondary)).selectable(false));
    response
}

pub fn tier_color(quality: Quality) -> Color32 {
    match quality {
        Quality::Max => GOLD,
        Quality::High => TEAL,
        Quality::Low => p().secondary,
    }
}

/// The colour that marks the track playing, as Tidal does: its tier's, gold at Max and teal at
/// High. Low's grey wouldn't stand out from the other rows, so it takes the theme's accent.
pub fn playing_color(quality: Quality) -> Color32 {
    match quality {
        Quality::Low => p().accent,
        tier => tier_color(tier),
    }
}

pub fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// A section's title, with whatever `aside` adds at its right.
pub fn section(ui: &mut Ui, title: &str, aside: impl FnOnce(&mut Ui)) {
    ui.add_space(28.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(bold(22.0)).color(p().text));
        ui.with_layout(Layout::right_to_left(Align::Center), aside);
    });
    ui.add_space(10.0);
}

/// Text laid out on one line no wider than `width`, cut short with an ellipsis, to paint.
pub fn fitted(ui: &Ui, text: impl Into<egui::WidgetText>, width: f32) -> std::sync::Arc<egui::Galley> {
    text.into().into_galley(ui, Some(egui::TextWrapMode::Truncate), width, egui::TextStyle::Body)
}

pub fn clickable(response: Response) -> Response {
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Text that underlines on hover and clicks like a link, truncated to fit.
pub fn link_text(ui: &mut Ui, text: RichText) -> Response {
    let response = ui.add(egui::Label::new(text).truncate().selectable(false).sense(Sense::click()));
    if response.hovered() {
        ui.painter().hline(response.rect.x_range(), response.rect.bottom() - 1.0, Stroke::new(1.0, p().text));
    }
    clickable(response)
}

/// An icon that brightens to white on hover when it rests grey.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 10.0), Sense::click());
    let color = if response.hovered() { color.lerp_to_gamma(p().text, 0.5) } else { color };
    icon.image(color, size).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(size)));
    clickable(response)
}

/// A rounded button with an icon: white for a page's main action, grey otherwise.
pub fn pill(ui: &mut Ui, icon: Icon, text: &str, primary: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), semibold(14.0), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 70.0, 40.0), Sense::click());
    let (fill, ink) = match (primary, response.hovered()) {
        (true, hovered) if !skin().plain() => (p().accent.lerp_to_gamma(Color32::WHITE, if hovered { 0.2 } else { 0.0 }), p().window),
        (true, false) => (p().text, p().window),
        (true, true) => (p().text.gamma_multiply(0.85), p().window),
        (false, false) => (p().surface, p().text),
        (false, true) => (p().surface_hover, p().text),
    };
    ui.painter().rect_filled(rect, 20.0, fill);
    icon.image(ink, 16.0).paint_at(ui, Rect::from_min_size(rect.left_center() + vec2(22.0, -8.0), Vec2::splat(16.0)));
    ui.painter().galley(pos2(rect.left() + 46.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    clickable(response)
}

/// A rounded text field with a search icon.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32, id: egui::Id) -> Response {
    let frame = egui::Frame::new().fill(p().surface).corner_radius(18).inner_margin(egui::Margin::symmetric(12, 7));
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(Icon::Search.image(p().secondary, 15.0));
                ui.add(egui::TextEdit::singleline(text).id(id).hint_text(hint).frame(egui::Frame::NONE).desired_width(width - 23.0))
            })
            .inner
        })
        .inner
}

/// A thin slider drawn like a progress bar, with a knob while hovered or dragged.
pub fn bar(ui: &mut Ui, value: &mut f64, max: f64, width: f32, enabled: bool) -> Response {
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 16.0), sense);
    if let Some(p) = response.interact_pointer_pos() {
        *value = f64::from(((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0)) * max;
        response.mark_changed();
    }
    let active = enabled && (response.hovered() || response.dragged());
    let style = skin();
    let thick = match style.track {
        Track::Line => 4.0,
        Track::Split => 6.0,
        Track::Thick => 8.0,
    };
    let track = Rect::from_center_size(rect.center(), vec2(width, thick));
    let x = track.left() + track.width() * (*value / max.max(1e-9)).clamp(0.0, 1.0) as f32;
    let round = thick / 2.0;
    // From one of the theme's lights to the other, over the whole length.
    let end = p().accent.lerp_to_gamma(p().accent2, (x - track.left()) / track.width().max(1.0));
    let fill = |done: Rect| {
        if style.plain() {
            ui.painter().rect_filled(done, round, if active { p().text } else { p().secondary });
        } else if p().accent == p().accent2 {
            ui.painter().rect_filled(done, round, p().accent);
        } else if done.width() > 0.5 {
            ui.painter().add(blend(done, round, p().accent, end, vec2(1.0, 0.0)));
        }
    };
    if style.track == Track::Split {
        // Two pieces, and an upright handle in the gap between them.
        let (left, right) = (x - 6.0, x + 6.0);
        if left > track.left() + 1.0 {
            fill(Rect::from_min_max(track.min, pos2(left, track.max.y)));
        }
        if right < track.right() - 1.0 {
            ui.painter().rect_filled(Rect::from_min_max(pos2(right, track.min.y), track.max), round, p().surface_active);
        }
        let tall = if active { 16.0 } else { 14.0 };
        let handle = pos2(x.clamp(track.left() + 2.0, track.right() - 2.0), track.center().y);
        ui.painter().rect_filled(Rect::from_center_size(handle, vec2(4.0, tall)), 2.0, if active { p().text } else { end });
    } else {
        ui.painter().rect_filled(track, round, p().surface_hover);
        fill(Rect::from_min_max(track.min, pos2(x.max(track.left() + if style.track == Track::Thick { thick } else { 0.0 }), track.max.y)));
        if active {
            ui.painter().circle_filled(pos2(x, track.center().y), 6.0, p().text);
        }
    }
    if enabled { clickable(response) } else { response }
}

/// A sidebar entry, filled when selected or hovered.
pub fn nav_item(ui: &mut Ui, icon: Icon, text: &str, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click_and_drag());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let lit = selected || response.hovered();
    if lit {
        ui.painter().rect_filled(rect, skin().row, if selected { p().surface_hover } else { p().surface });
    }
    let color = if lit { p().text } else { p().secondary };
    let ink = if selected && !skin().plain() { p().accent } else { color };
    icon.image(ink, 18.0).paint_at(ui, Rect::from_min_size(rect.left_center() + vec2(10.0, -9.0), Vec2::splat(18.0)));
    let galley = fitted(ui, RichText::new(text).font(medium(14.0)), rect.width() - 48.0);
    ui.painter().galley(pos2(rect.left() + 40.0, rect.center().y - galley.size().y / 2.0), galley, color);
    clickable(response)
}

/// Artwork in the layout. It takes no clicks, so a click on it reaches what it sits in (a track
/// row); `.interact(Sense::click())` makes it a button of its own.
pub fn picture(ui: &mut Ui, url: Option<String>, side: f32, round: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    paint_picture(ui, url, rect, round);
    response
}

/// Artwork, loaded only once it scrolls into view so long shelves and grids don't fill memory.
pub fn paint_picture(ui: &Ui, url: Option<String>, rect: Rect, round: bool) {
    let radius = if round { rect.width() / 2.0 } else { (rect.width() / 28.0).clamp(4.0, 8.0) };
    ui.painter().rect_filled(rect, radius, p().surface);
    if let Some(url) = url
        && ui.is_rect_visible(rect)
    {
        crate::art::drawn(ui.ctx(), &url);
        // Artwork that can't be had leaves the plain tile rather than egui's error mark.
        let image = egui::Image::new(url).corner_radius(radius);
        if image.load_for_size(ui.ctx(), rect.size()).is_ok() {
            image.paint_at(ui, rect);
        }
    }
}

/// The tide along the bottom of the lyrics view: three layers of water drifting across each other,
/// standing higher and rolling faster as the music gets louder.
#[derive(Default)]
pub struct Tide {
    /// How high it stands, 0 to 1.
    swell: f32,
    /// How far the water has rolled.
    travel: f64,
}

impl Tide {
    /// Moves on `dt` seconds toward the music's loudness (RMS `level`). Returns whether it is still
    /// settling.
    pub fn step(&mut self, level: f32, dt: f32) -> bool {
        let target = (level * 3.0).min(1.0);
        // Slow both ways, so it follows verses and choruses rather than each drum hit.
        let rate = if target > self.swell { 2.5 } else { 0.8 };
        self.swell += (target - self.swell) * (1.0 - (-rate * dt).exp());
        self.travel += f64::from(dt * (0.6 + 1.4 * self.swell));
        self.swell > 0.005
    }

    pub fn paint(&self, ui: &Ui, rect: Rect) {
        const STEPS: u32 = 96;
        let (swell, travel) = (self.swell, self.travel);
        let painter = ui.painter_at(rect);
        // Back to front: fainter, higher and slower behind; each layer drifts its own way.
        for (layer, (alpha, scale, speed, offset)) in [(10u8, 0.7, 0.21, 0.0), (16, 0.85, -0.29, 2.1), (24, 1.0, 0.37, 4.2)].into_iter().enumerate() {
            let base = rect.bottom() - rect.height() * (0.55 - 0.15 * layer as f32);
            let height = (4.0 + 30.0 * swell) * scale;
            let k = std::f32::consts::TAU / (rect.width() * (0.9 - 0.2 * layer as f32)).max(1.0);
            let turn = |rate: f64| (travel * speed * rate).rem_euclid(std::f64::consts::TAU) as f32 + offset;
            let (long, short) = (turn(1.0), turn(-1.4));
            let (crest, deep) = (Color32::from_white_alpha(alpha), Color32::from_white_alpha(alpha / 4));
            let mut water = egui::Mesh::default();
            water.reserve_vertices(2 * STEPS as usize + 2);
            water.reserve_triangles(2 * STEPS as usize);
            for i in 0..=STEPS {
                let x = rect.left() + rect.width() * i as f32 / STEPS as f32;
                let u = k * (x - rect.left());
                let y = base - height * (0.65 * (u + long).sin() + 0.35 * (2.3 * u + short).sin());
                water.colored_vertex(pos2(x, y), crest);
                water.colored_vertex(pos2(x, rect.bottom()), deep);
                if i > 0 {
                    let v = 2 * i;
                    water.add_triangle(v - 2, v - 1, v);
                    water.add_triangle(v - 1, v, v + 1);
                }
            }
            painter.add(water);
        }
    }
}

/// A round-cornered shape whose colour runs from `one` to `two` along `way`.
fn blend(rect: Rect, round: f32, one: Color32, two: Color32, way: Vec2) -> egui::Shape {
    let round = round.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let along = |at: egui::Pos2| {
        let part = (at - rect.min) / rect.size();
        one.lerp_to_gamma(two, ((part.x * way.x + part.y * way.y) / (way.x + way.y)).clamp(0.0, 1.0))
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), along(rect.center()));
    // The edge, and the same half a point further out and clear, which smooths it.
    const STEPS: usize = 12;
    for corner in 0..4 {
        let middle = [
            rect.right_bottom() - Vec2::splat(round),
            rect.left_bottom() + vec2(round, -round),
            rect.min + Vec2::splat(round),
            rect.right_top() + vec2(-round, round),
        ][corner];
        for step in 0..=STEPS {
            let out = Vec2::angled((corner as f32 + step as f32 / STEPS as f32) * std::f32::consts::FRAC_PI_2);
            let color = along(middle + out * round);
            mesh.colored_vertex(middle + out * (round - 0.3), color);
            mesh.colored_vertex(middle + out * (round + 0.5), Color32::TRANSPARENT);
        }
    }
    let count = 4 * (STEPS as u32 + 1);
    for i in 0..count {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % count));
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    egui::Shape::mesh(mesh)
}

/// The sorted column's small arrow, pointing up or down.
pub fn arrow(ui: &Ui, c: egui::Pos2, up: bool) {
    let (tip, base) = if up { (-3.0, 2.0) } else { (3.0, -2.0) };
    let points = vec![c + vec2(-4.0, base), c + vec2(4.0, base), c + vec2(0.0, tip)];
    ui.painter().add(egui::Shape::convex_polygon(points, p().accent, Stroke::NONE));
}

/// The white round play (or pause) button, a little bigger while hovered.
pub fn play_disc(ui: &Ui, center: egui::Pos2, radius: f32, hovered: bool, icon: Icon) {
    let style = skin();
    let base = if style.plain() { p().text } else { p().accent };
    let (radius, fill) =
        if hovered { (radius + 1.0, base.lerp_to_gamma(if style.plain() { p().window } else { Color32::WHITE }, 0.15)) } else { (radius, base) };
    match style.button {
        Button::Round if style.plain() || p().accent == p().accent2 => _ = ui.painter().circle_filled(center, radius, fill),
        Button::Round | Button::Soft => {
            // Square with soft corners while it plays.
            let round = if style.button == Button::Soft && icon == Icon::Pause { radius * 0.62 } else { radius };
            let light = |c: Color32| if hovered { c.lerp_to_gamma(Color32::WHITE, 0.18) } else { c };
            // Cards has a white one.
            let (one, two) = if style.look == crate::skin::Look::Cards { (p().text, p().text) } else { (light(p().accent), light(p().accent2)) };
            ui.painter().add(blend(Rect::from_center_size(center, Vec2::splat(radius * 2.0)), round, one, two, vec2(1.0, 1.0)));
        }
        Button::Pill => _ = ui.painter().rect_filled(Rect::from_center_size(center, vec2(radius * 2.5, radius * 1.9)), radius * 0.62, fill),
        Button::Flower => {
            let petals = |i: usize| {
                let turn = i as f32 / 90.0 * std::f32::consts::TAU;
                center + egui::Vec2::angled(turn) * (radius * 1.08) * (1.0 - 0.085 * (1.0 - (turn * 8.0).cos()))
            };
            ui.painter().add(egui::Shape::convex_polygon((0..90).map(petals).collect(), fill, egui::Stroke::NONE));
        }
    }
    let nudge = if icon == Icon::Play { 1.0 } else { 0.0 };
    icon.image(p().window, 16.0).paint_at(ui, Rect::from_center_size(center + vec2(nudge, 0.0), Vec2::splat(16.0)));
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, on: &mut bool) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(40.0, 22.0), egui::Sense::click());
    if clickable(response.clone()).clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    ui.painter().rect_filled(rect, 11.0, p().surface_hover.lerp_to_gamma(p().accent, t));
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 8.0, p().text);
}

/// A setting: its name and a line about it on the left, its control on the right.
pub fn setting(ui: &mut Ui, title: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    // The words make room for the control: they wrap rather than run under it.
    egui::Sides::new().shrink_left().show(
        ui,
        |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(medium(15.0)).color(p().text));
                ui.label(RichText::new(detail).size(13.0).color(p().secondary));
            });
        },
        control,
    );
}

/// A rounded link to another page, such as a genre.
pub fn chip(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), medium(14.0), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(32.0, 18.0), Sense::click());
    ui.painter().rect_filled(rect, rect.height() / 2.0, if response.hovered() { p().surface_hover } else { p().surface });
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p().text);
    clickable(response)
}
