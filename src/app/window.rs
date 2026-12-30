use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use egui::viewport::ResizeDirection;
use egui::{Color32, CursorIcon, Rect, Sense, Stroke, Ui, ViewportCommand as Command, pos2, vec2};
use fastframe_tray::{Event, MenuItem, Tray};

use super::panes::Pane;
use super::{Action, App};
use crate::glass::Part;
use crate::skin::skin;
use crate::theme::{p, semibold};

/// A later launch asked for the window (see `main`), and the context to wake for it.
static SURFACE: AtomicBool = AtomicBool::new(false);
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

/// Answers a later launch: bring this copy's window up.
pub fn surface_request(request: &str) -> Option<String> {
    (request == "show").then(|| {
        SURFACE.store(true, Relaxed);
        CONTEXT.get().map(egui::Context::request_repaint);
        "ok".into()
    })
}

/// The tray item, with playback controls in its menu.
pub(super) fn tray(ctx: &egui::Context) -> Option<Tray> {
    let _ = CONTEXT.set(ctx.clone());
    let menu = [("show", "Show Nightglass"), ("mini", "Mini player"), ("play", "Play / Pause"), ("next", "Next"), ("previous", "Previous"), ("quit", "Quit")];
    let config = fastframe_tray::Config {
        id: "nightglass",
        title: "Nightglass".into(),
        icon: crate::theme::logo,
        template_icon: None,
        themed_icon: false,
        menu_on_click: false,
        menu: menu.into_iter().map(|(id, label)| MenuItem::action(id, label)).collect(),
    };
    let ctx = ctx.clone();
    Tray::spawn(config, move || ctx.request_repaint())
}

/// The title bar's height, and how near the window's edge resizes it.
const BAR: f32 = 38.0;
const EDGE: f32 = 5.0;

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Minimize,
    Maximize,
    Close,
}

/// The app's own title bar, one piece with the panels below it: the logo, room to drag the window
/// by, and the window's buttons. While the lyrics are open it takes on the artwork's colour.
/// With a new version (`update` says what to call it) it has a button for that, and returns
/// whether it was clicked.
pub(super) fn title_bar(ui: &mut Ui, mood: Option<Color32>, update: Option<&str>) -> bool {
    let mut wanted = false;
    let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    let ink = if mood.is_some() {
        Color32::from_white_alpha(200)
    } else if skin().plain() {
        p().secondary
    } else {
        p().text
    };
    let pane = Pane::new(Part::Title, egui::Margin::ZERO, mood.unwrap_or(p().panel));
    egui::Panel::top("title bar").exact_size(BAR + pane.extra()).show_separator_line(false).frame(pane.frame).show(ui, |ui| {
        let bar = pane.draw(ui, None, None);
        let drag = ui.interact(bar, ui.id().with("drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(Command::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(Command::StartDrag);
        }
        let logo = Rect::from_center_size(pos2(bar.left() + 25.0, bar.center().y), egui::Vec2::splat(20.0));
        egui::Image::new(egui::include_image!("../../assets/nightglass.svg")).paint_at(ui, logo);
        let name = if mood.is_some() { Color32::WHITE } else { p().text };
        ui.painter().text(pos2(logo.right() + 10.0, bar.center().y), egui::Align2::LEFT_CENTER, "Nightglass", semibold(13.0), name);
        for (from_right, button) in [Button::Close, Button::Maximize, Button::Minimize].into_iter().enumerate() {
            let size = vec2(46.0, bar.height());
            let rect = Rect::from_min_size(pos2(bar.right() - size.x * (from_right + 1) as f32, bar.top()), size);
            if window_button(ui, rect, button, maximized, ink) {
                ui.ctx().send_viewport_cmd(match button {
                    Button::Minimize => Command::Minimized(true),
                    Button::Maximize => Command::Maximized(!maximized),
                    Button::Close => Command::Close,
                });
            }
        }
        if let Some(text) = update {
            let galley = ui.painter().layout_no_wrap(text.into(), semibold(12.0), Color32::BLACK);
            let size = galley.size() + vec2(22.0, 8.0);
            let rect = Rect::from_center_size(pos2(bar.right() - 46.0 * 3.0 - 12.0 - size.x / 2.0, bar.center().y), size);
            let button = ui.interact(rect, ui.id().with("update"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let fill = if button.hovered() { p().accent.lerp_to_gamma(Color32::WHITE, 0.3) } else { p().accent };
            ui.painter().rect_filled(rect, size.y / 2.0, fill);
            ui.painter().galley(rect.min + vec2(11.0, 4.0), galley, Color32::BLACK);
            wanted = button.clicked();
        }
    });
    wanted
}

/// One of the window's buttons, drawn in thin lines. Returns whether it was clicked.
fn window_button(ui: &Ui, rect: Rect, button: Button, maximized: bool, ink: Color32) -> bool {
    let (id, label) = match button {
        Button::Minimize => ("minimize", "Minimize"),
        Button::Maximize => ("maximize", if maximized { "Restore" } else { "Maximize" }),
        Button::Close => ("close", "Close"),
    };
    let response = ui.interact(rect, ui.id().with(id), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let lit = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
    let (glow, bright) = if button == Button::Close { (Color32::from_rgb(232, 62, 74), Color32::WHITE) } else { (ink.gamma_multiply(0.16), p().text) };
    let painter = ui.painter();
    // Among round panes the light under a button is round too.
    if skin().plain() || skin().frame {
        painter.rect_filled(rect, 0.0, glow.gamma_multiply(lit));
    } else {
        painter.rect_filled(rect.shrink2(vec2(6.0, 5.0)), 14.0, glow.gamma_multiply(lit));
    }
    let stroke = Stroke::new(1.2, ink.lerp_to_gamma(bright, lit));
    let (c, r) = (rect.center(), 5.0);
    match button {
        Button::Minimize => _ = painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], stroke),
        Button::Maximize if maximized => {
            let front = Rect::from_min_max(c + vec2(-r, -r + 2.5), c + vec2(r - 2.5, r));
            painter.rect_stroke(front, 1.5, stroke, egui::StrokeKind::Middle);
            // The window behind it, of which only the top and right show.
            painter.add(egui::Shape::line(vec![c + vec2(-r + 2.5, -r), c + vec2(r, -r), c + vec2(r, r - 2.5)], stroke));
        }
        Button::Maximize => _ = painter.rect_stroke(Rect::from_center_size(c, egui::Vec2::splat(r * 2.0)), 1.5, stroke, egui::StrokeKind::Middle),
        Button::Close => {
            painter.line_segment([c - vec2(r, r), c + vec2(r, r)], stroke);
            painter.line_segment([c + vec2(-r, r), c + vec2(r, -r)], stroke);
        }
    }
    response.clicked()
}

/// Resizes the window by its edges and corners, which a window without a system frame has to do
/// itself. Called last, so its cursor wins over whatever is at the edge.
pub(super) fn resize_edges(ctx: &egui::Context) {
    let fixed = ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
    let Some(at) = ctx.input(|i| i.pointer.latest_pos()).filter(|_| !fixed) else { return };
    // Something already being dragged, such as the volume, may pass over the edge.
    if ctx.input(|i| i.pointer.primary_down() && !i.pointer.primary_pressed()) {
        return;
    }
    let Some((direction, cursor)) = edge(ctx.input(|i| i.content_rect()), at) else { return };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(Command::BeginResize(direction));
    }
}

/// The edge or corner of `window` that `at` is on.
fn edge(window: Rect, at: egui::Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    use ResizeDirection as D;
    // Corners reach further along the edges, so they are easy to catch.
    let near = |distance: f32, reach: f32| (0.0..reach).contains(&distance);
    let (left, right, top, bottom) = (at.x - window.left(), window.right() - at.x, at.y - window.top(), window.bottom() - at.y);
    let any = [left, right, top, bottom].into_iter().any(|d| near(d, EDGE));
    let corner = EDGE * 3.0;
    if !any || !window.expand(1.0).contains(at) {
        return None;
    }
    Some(match (near(left, corner), near(right, corner), near(top, corner), near(bottom, corner)) {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeNwSe),
        (true, ..) => (D::West, CursorIcon::ResizeHorizontal),
        (_, true, ..) => (D::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (D::North, CursorIcon::ResizeVertical),
        _ => (D::South, CursorIcon::ResizeVertical),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners_resize_and_the_middle_does_not() {
        let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0));
        let at = |x, y| edge(window, pos2(x, y)).map(|(d, _)| d);
        assert_eq!(at(500.0, 350.0), None);
        assert_eq!(at(20.0, 20.0), None);
        assert_eq!(at(2.0, 350.0), Some(ResizeDirection::West));
        assert_eq!(at(998.0, 350.0), Some(ResizeDirection::East));
        assert_eq!(at(500.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(at(500.0, 699.0), Some(ResizeDirection::South));
        assert_eq!(at(998.0, 690.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(12.0, 2.0), Some(ResizeDirection::NorthWest));
    }
}

impl App {
    /// The tray's menu, a later launch asking for the window, and closing the window (which hides
    /// it in the tray instead, when that is turned on).
    pub(super) fn window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let mut show = SURFACE.swap(false, Relaxed);
        let mut hide = false;
        for event in self.tray.as_ref().map(Tray::events).unwrap_or_default() {
            match event {
                Event::Show => show = true,
                Event::Toggle | Event::Menu("show") => (show, hide) = (self.hidden, !self.hidden),
                Event::Menu("mini") => {
                    actions.push(Action::Mini);
                    show = self.hidden;
                }
                Event::Menu("play") => actions.push(Action::Toggle),
                Event::Menu("next") => actions.push(Action::Next),
                Event::Menu("previous") => actions.push(Action::Prev),
                Event::Menu("quit") => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(Command::Close);
                }
                Event::Menu(_) => {}
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.settings.close_to_tray && !self.quitting && self.tray.is_some() {
            ctx.send_viewport_cmd(Command::CancelClose);
            hide = true;
        }
        if hide {
            self.hidden = true;
            self.save_state();
            ctx.send_viewport_cmd(Command::Visible(false));
        }
        if show {
            self.hidden = false;
            for command in [Command::Visible(true), Command::Minimized(false), Command::Focus] {
                ctx.send_viewport_cmd(command);
            }
        }
        // Where the window is, to open there next time; not while it is becoming another one.
        if ctx.input(|i| i.time) < self.settling {
            return;
        }
        ctx.input(|i| {
            let v = i.viewport();
            // On the whole screen it isn't anywhere of its own.
            if self.theater || v.fullscreen == Some(true) {
                return;
            }
            if self.mini {
                if let (Some(outer), Some(inner)) = (v.outer_rect, v.inner_rect) {
                    self.settings.mini = Some([outer.min.x, outer.min.y, inner.width(), inner.height()]);
                }
                return;
            }
            self.settings.maximized = v.maximized.unwrap_or(false);
            if !self.settings.maximized
                && v.minimized != Some(true)
                && let (Some(outer), Some(inner)) = (v.outer_rect, v.inner_rect)
            {
                self.settings.window = Some([outer.min.x, outer.min.y, inner.width(), inner.height()]);
            }
        });
    }
}
