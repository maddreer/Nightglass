//! The mini player: the window made small and kept above the others, with the cover, what is playing
//! and its controls.

use egui::{Align, Color32, Layout, Rect, Sense, Ui, UiBuilder, Vec2, ViewportCommand as Command, WindowLevel, pos2, vec2};

use super::{Action, App};
use crate::glass::{self, Part};
use crate::skin::skin;
use crate::theme::{Icon, medium, p, semibold};
use crate::tidal;
use crate::widgets::{fitted, icon_button, paint_picture};

const SIZE: Vec2 = vec2(400.0, 132.0);
const LEAST: Vec2 = vec2(330.0, 132.0);
/// How long a window takes to become the other one, at most, in seconds.
const SETTLE: f64 = 1.0;

/// This program's window, for what egui has no word for.
#[cfg(windows)]
pub static WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Marks the window as a small helper, or as an ordinary one again: programs that arrange windows
/// leave helpers alone.
#[cfg(windows)]
fn helper(on: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
        WS_EX_TOOLWINDOW,
    };
    let window = WINDOW.load(std::sync::atomic::Ordering::Relaxed) as windows_sys::Win32::Foundation::HWND;
    if window.is_null() {
        return;
    }
    // SAFETY: a style of this program's own window.
    unsafe {
        let now = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let new = if on { now | WS_EX_TOOLWINDOW as isize } else { now & !(WS_EX_TOOLWINDOW as isize) };
        if new != now {
            SetWindowLongPtrW(window, GWL_EXSTYLE, new);
            SetWindowPos(window, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }
}

#[cfg(not(windows))]
fn helper(_: bool) {}

/// Whether some monitor still shows this place (in pixels): one may have been unplugged.
#[cfg(windows)]
fn on_screen(rect: Rect) -> bool {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
    let rect = RECT { left: rect.left() as i32, top: rect.top() as i32, right: rect.right() as i32, bottom: rect.bottom() as i32 };
    // SAFETY: a question about a rectangle of our own.
    !unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_null()
}

#[cfg(not(windows))]
fn on_screen(_: Rect) -> bool {
    true
}

impl App {
    pub(super) fn set_mini(&mut self, on: bool) {
        if self.mini == on {
            return;
        }
        self.mini = on;
        self.settling = self.ctx.input(|i| i.time) + SETTLE;
        let send = |command| self.ctx.send_viewport_cmd(command);
        if on {
            let (inner, scale) = self.ctx.input(|i| (i.viewport().inner_rect, i.pixels_per_point()));
            let kept = self.settings.mini.map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h).max(LEAST)));
            // At first it goes where the big window's lower right corner is.
            let place = kept.filter(|r| on_screen(*r * scale)).or_else(|| inner.map(|r| Rect::from_min_size(r.max - SIZE - vec2(24.0, 24.0), SIZE)));
            send(Command::Maximized(false));
            send(Command::MinInnerSize(LEAST));
            send(Command::InnerSize(place.map_or(SIZE, |r| r.size())));
            if let Some(place) = place {
                send(Command::OuterPosition(place.min));
            }
            send(Command::WindowLevel(WindowLevel::AlwaysOnTop));
        } else {
            helper(false);
            send(Command::WindowLevel(WindowLevel::Normal));
            send(Command::MinInnerSize(vec2(800.0, 500.0)));
            let [x, y, w, h] = self.settings.window.unwrap_or([80.0, 80.0, 1200.0, 800.0]);
            send(Command::InnerSize(vec2(w, h)));
            send(Command::OuterPosition(pos2(x, y)));
            if self.settings.maximized {
                send(Command::Maximized(true));
            }
        }
        self.settings.save(&self.data);
    }

    pub(super) fn mini_ui(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        helper(true);
        let full = ui.ctx().content_rect();
        let plain = skin().plain();
        let pane = if plain { full } else { full.shrink(5.0) };
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if plain {
                ui.painter().rect_filled(full, 0.0, p().panel);
                ui.painter().rect_stroke(full, 0.0, egui::Stroke::new(1.0, p().outline), egui::StrokeKind::Inside);
            } else {
                glass::pane(ui, pane, Part::Player, None, None);
            }
            // Anywhere without a button moves it.
            let hold = ui.interact(full, ui.id().with("hold"), Sense::click_and_drag());
            if hold.double_clicked() {
                actions.push(Action::Mini);
            } else if hold.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(Command::StartDrag);
            }
            let inside = pane.shrink(10.0);
            let side = inside.height().min(180.0);
            let cover = Rect::from_min_size(inside.min, Vec2::splat(side));
            let rest = Rect::from_min_max(pos2(cover.right() + 14.0, inside.top()), inside.max);
            if self.settings.bar_visualizer {
                let floor = Rect::from_min_max(pos2(rest.left(), pane.top() + 6.0), pos2(rest.right(), pane.bottom() - 1.0));
                self.paint_visual(ui, floor, crate::visual::Style::Bars, 0.22);
            }
            let over = ui.rect_contains_pointer(full);
            let shown = ui.ctx().animate_bool(ui.id().with("over"), over);
            let buttons = 64.0 * shown;
            match self.shown() {
                Some(t) => {
                    paint_picture(ui, tidal::image(t.cover.as_deref(), 160), cover, false);
                    let title = fitted(ui, egui::RichText::new(&t.title).font(semibold(14.5)), rest.width() - buttons);
                    let artist = fitted(ui, egui::RichText::new(&t.artist).font(medium(12.5)), rest.width() - buttons);
                    ui.painter().galley(rest.min, title, p().text);
                    ui.painter().galley(rest.min + vec2(0.0, 19.0), artist, p().secondary);
                }
                None => {
                    ui.painter().rect_filled(cover, 6.0, p().surface);
                    ui.painter().text(rest.min, egui::Align2::LEFT_TOP, "Nothing is playing", semibold(14.5), p().text);
                }
            }
            let foot = Rect::from_min_max(pos2(rest.left(), rest.bottom() - 74.0), rest.max);
            ui.scope_builder(UiBuilder::new().max_rect(foot).layout(Layout::top_down(Align::Center)), |ui| self.transport(ui, actions));
            if shown > 0.5 {
                let corner = Rect::from_min_size(pos2(rest.right() - 60.0, rest.top() - 5.0), vec2(62.0, 30.0));
                ui.scope_builder(UiBuilder::new().max_rect(corner).layout(Layout::right_to_left(Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icon_button(ui, Icon::Close, 16.0, p().secondary).on_hover_text("Close Nightglass").clicked() {
                        ui.ctx().send_viewport_cmd(Command::Close);
                    }
                    if icon_button(ui, Icon::Theater, 14.0, p().secondary).on_hover_text("Back to the big window (Ctrl+M)").clicked() {
                        actions.push(Action::Mini);
                    }
                });
            }
            self.wheel(ui, over, cover);
        });
    }

    /// The wheel turns the volume, which shows on the cover while it does.
    fn wheel(&mut self, ui: &Ui, over: bool, cover: Rect) {
        let id = ui.id().with("volume shown until");
        let now = ui.input(|i| i.time);
        // Another app's loudness is its own.
        let turned = if over && self.following.is_none() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
        if turned != 0.0 {
            self.settings.volume = (self.settings.volume + turned / 1000.0).clamp(0.0, 1.0);
            self.player.status.set_volume(self.settings.volume);
            ui.data_mut(|d| d.insert_temp(id, now + 1.0));
        }
        let until: f64 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        if now < until {
            ui.painter().rect_filled(cover, 4.0, Color32::from_black_alpha(150));
            let text = format!("{:.0}%", self.settings.volume * 100.0);
            ui.painter().text(cover.center(), egui::Align2::CENTER_CENTER, text, semibold(20.0), Color32::WHITE);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until - now + 0.02));
        }
    }
}
