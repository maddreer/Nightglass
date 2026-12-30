//! The visualizer on the whole screen: the music, and in a corner what is playing.

use std::sync::atomic::Ordering::Relaxed;

use egui::{Align2, Color32, CursorIcon, Mesh, Rect, Ui, ViewportCommand as Command, pos2, vec2};

use super::{Action, App};
use crate::theme::{bold, medium};
use crate::tidal;
use crate::visual::Style;
use crate::widgets::{fitted, paint_picture};

/// How long the pointer rests before it and the keys' names go, in seconds.
const REST: f64 = 2.5;

impl App {
    pub(super) fn set_theater(&mut self, on: bool) {
        self.theater = on;
        self.pointer_moved = self.ctx.input(|i| i.time);
        self.ctx.send_viewport_cmd(Command::Fullscreen(on));
    }

    /// The style on the whole screen, which always has one.
    fn theater_style(&self) -> Style {
        if self.settings.visualizer == Style::Off { Style::Stage } else { self.settings.visualizer }
    }

    pub(super) fn theater_ui(&mut self, ui: &mut Ui, mood: Option<Color32>, actions: &mut Vec<Action>) {
        let night = Color32::from_rgb(5, 5, 9);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(night)).show(ui, |ui| {
            let full = ui.max_rect();
            // The artwork's colour glows where the floor meets the dark.
            let glow = night.lerp_to_gamma(mood.unwrap_or(Color32::from_rgb(40, 34, 90)), 0.45);
            let mut sky = Mesh::default();
            for (y, color) in [(0.0, night), (0.62, glow), (1.0, night)] {
                let y = full.top() + full.height() * y;
                sky.colored_vertex(pos2(full.left(), y), color);
                sky.colored_vertex(pos2(full.right(), y), color);
            }
            for i in [0, 2] {
                sky.add_triangle(i, i + 1, i + 2);
                sky.add_triangle(i + 1, i + 2, i + 3);
            }
            ui.painter().add(sky);

            // Everything is measured by the screen's height, so it looks alike on every monitor.
            let unit = (full.height() / 1080.0).clamp(0.6, 2.0);
            let style = self.theater_style();
            let head = 170.0 * unit;
            let below = if style.solid() { 30.0 * unit } else { 0.0 };
            let stage = Rect::from_min_max(full.min + vec2(48.0 * unit, head), full.max - vec2(48.0 * unit, below));
            let stage = if style == Style::Needles { stage.shrink2(vec2(stage.width() * 0.12, stage.height() * 0.12)) } else { stage };
            self.paint_visual(ui, stage, style, 0.95);

            if let Some(t) = self.queue.current() {
                let side = 104.0 * unit;
                let cover = Rect::from_min_size(full.min + vec2(44.0, 40.0) * unit, egui::Vec2::splat(side));
                paint_picture(ui, tidal::image(t.cover.as_deref(), 640), cover, false);
                let left = cover.right() + 24.0 * unit;
                let room = full.right() - left - 48.0 * unit;
                let title = fitted(ui, egui::RichText::new(&t.title).font(bold(30.0 * unit)).color(Color32::WHITE), room);
                let artist = fitted(ui, egui::RichText::new(&t.artist).font(medium(18.0 * unit)).color(Color32::from_white_alpha(170)), room);
                let top = cover.center().y - (title.size().y + artist.size().y + 6.0 * unit) / 2.0;
                let under = top + title.size().y + 6.0 * unit;
                ui.painter().galley(pos2(left, top), title, Color32::WHITE);
                ui.painter().galley(pos2(left, under), artist, Color32::WHITE);
            }

            let now = ui.input(|i| i.time);
            if ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { .. }))) {
                self.pointer_moved = now;
            }
            let shown = ui.ctx().animate_bool(ui.id().with("keys"), now - self.pointer_moved < REST);
            if shown > 0.0 {
                let play = if self.player.status.playing.load(Relaxed) { "pause" } else { "play" };
                let text = format!("V  {}      C  {}      Space  {play}      Esc  close", style.label(), self.settings.visualizer_colors.label());
                let galley = ui.painter().layout_no_wrap(text, medium(14.0 * unit), Color32::WHITE);
                let rect = Align2::CENTER_BOTTOM.anchor_size(full.center_bottom() - vec2(0.0, 26.0 * unit), galley.size() + vec2(36.0, 18.0) * unit);
                ui.painter().rect_filled(rect, rect.height() / 2.0, Color32::from_black_alpha(170).gamma_multiply(shown));
                ui.painter().galley_with_override_text_color(rect.min + vec2(18.0, 9.0) * unit, galley, Color32::from_white_alpha(210).gamma_multiply(shown));
                // Awake again once it is time for them to go.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::None);
            }
            if ui.interact(full, ui.id().with("screen"), egui::Sense::click()).double_clicked() {
                actions.push(Action::Theater);
            }
        });
    }
}
