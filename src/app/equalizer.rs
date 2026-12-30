//! The equalizer's panel: its switch, curves to start from, and ten bands to drag.

use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::equalizer::{BANDS, Curve, MOST, PITCHES, PRESETS, preset, response};
use crate::theme::{medium, p};
use crate::widgets::{setting, switch};

pub fn panel(ui: &mut Ui, curve: &mut Curve) {
    let name = preset(&curve.gains).unwrap_or("Your own");
    let detail = if curve.on { "Drag a band up or down, double-click it to level it" } else { "Shape the bass, voices and treble" };
    setting(ui, if curve.on { name } else { "Off" }, detail, |ui| {
        switch(ui, &mut curve.on);
    });
    ui.add_space(8.0);
    ui.add_enabled_ui(curve.on, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (label, gains) in PRESETS {
                if chip(ui, label, preset(&curve.gains) == Some(label)) {
                    curve.gains = gains;
                }
            }
        });
    });
    ui.add_space(8.0);
    ui.add_enabled_ui(curve.on, |ui| bands(ui, &mut curve.gains));
}

fn bands(ui: &mut Ui, gains: &mut [f32; BANDS]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 178.0), Sense::hover());
    let on = ui.is_enabled();
    let lit = |c: Color32| if on { c } else { c.gamma_multiply(0.5) };
    let field = Rect::from_min_max(rect.min + vec2(30.0, 18.0), rect.max - vec2(6.0, 22.0));
    let painter = ui.painter().clone();
    let y = |gain: f32| egui::remap(gain, MOST..=-MOST, field.top()..=field.bottom());
    let small = medium(10.5);
    for gain in [MOST, 0.0, -MOST] {
        painter.hline(field.x_range(), y(gain), Stroke::new(1.0, lit(p().outline)));
        let text = if gain == 0.0 { "0".into() } else { format!("{gain:+.0}") };
        painter.text(pos2(field.left() - 8.0, y(gain)), Align2::RIGHT_CENTER, text, small.clone(), lit(p().secondary));
    }
    let step = field.width() / BANDS as f32;
    let x = |i: f32| field.left() + step * (i + 0.5);
    // What all bands do together.
    let line: Vec<Pos2> = (0..=90)
        .map(|n| {
            let i = n as f32 / 90.0 * BANDS as f32 - 0.5;
            pos2(x(i), y(response(gains, 1000.0 * 2f32.powf(i - 5.0)).clamp(-MOST, MOST)))
        })
        .collect();
    let mut under = egui::Mesh::default();
    for (n, at) in line.iter().enumerate() {
        under.colored_vertex(*at, lit(p().accent).gamma_multiply(0.30));
        under.colored_vertex(pos2(at.x, y(0.0)), lit(p().accent).gamma_multiply(0.04));
        if n > 0 {
            let v = 2 * n as u32;
            under.add_triangle(v - 2, v - 1, v);
            under.add_triangle(v - 1, v, v + 1);
        }
    }
    painter.add(under);
    painter.add(egui::Shape::line(line, Stroke::new(2.0, lit(p().accent.lerp_to_gamma(p().accent2, 0.5)))));
    for (i, gain) in gains.iter_mut().enumerate() {
        let middle = x(i as f32);
        let lane = Rect::from_center_size(pos2(middle, field.center().y), vec2(step, field.height() + 16.0));
        let response = ui.interact(lane, ui.id().with(("band", i)), Sense::click_and_drag());
        if on {
            if response.double_clicked() {
                *gain = 0.0;
            } else if let Some(at) = response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked()) {
                let to = egui::remap_clamp(at.y, field.top()..=field.bottom(), MOST..=-MOST);
                // In halves, and it stays level near the middle.
                *gain = if to.abs() < 0.4 { 0.0 } else { (to * 2.0).round() / 2.0 };
            }
        }
        let active = on && (response.hovered() || response.dragged());
        painter.vline(middle, field.y_range(), Stroke::new(3.0, lit(p().surface_active)));
        let at = pos2(middle, y(*gain));
        painter.line_segment([pos2(middle, y(0.0)), at], Stroke::new(3.0, lit(p().accent)));
        painter.circle_filled(at, if active { 8.0 } else { 6.5 }, lit(p().text));
        if active {
            painter.text(pos2(middle, field.top() - 17.0), Align2::CENTER_TOP, format!("{gain:+.1} dB"), small.clone(), p().text);
        }
        let pitch = PITCHES[i];
        let text = if pitch >= 1000.0 { format!("{}k", pitch / 1000.0) } else { format!("{pitch}") };
        painter.text(pos2(middle, rect.bottom()), Align2::CENTER_BOTTOM, text, small.clone(), lit(p().secondary));
        crate::widgets::clickable(response);
    }
}

/// A curve to start from.
fn chip(ui: &mut Ui, label: &str, chosen: bool) -> bool {
    let on = ui.is_enabled();
    let lit = |c: Color32| if on { c } else { c.gamma_multiply(0.5) };
    let chosen = chosen && on;
    let galley = ui.painter().layout_no_wrap(label.into(), medium(12.5), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(20.0, 10.0), Sense::click());
    let fill = if chosen {
        p().accent
    } else if response.hovered() {
        p().surface_active
    } else {
        p().surface_hover
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, lit(fill));
    ui.painter().galley(rect.min + vec2(10.0, 5.0), galley, if chosen { p().window } else { lit(p().text) });
    crate::widgets::clickable(response).clicked()
}

/// The panel in the player bar's menu.
pub fn menu(ui: &mut Ui, curve: &mut Curve) {
    ui.set_width(440.0);
    ui.add_space(4.0);
    ui.label(RichText::new("Equalizer").font(crate::theme::semibold(16.0)).color(p().text));
    ui.add_space(6.0);
    panel(ui, curve);
}
