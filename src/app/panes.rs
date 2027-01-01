//! The parts of the window as panes: flat and edge to edge in Nightglass's own look, sheets with
//! space around them in the others. And what is behind them, kept up to date.

use egui::{Color32, Margin, Rect, Ui};

use super::App;
use crate::backdrop::{self, From, Order};
use crate::glass::{self, Glow, Part};
use crate::skin::{self, Behind, Look, Skin, Source, skin};
use crate::theme::{self, p};

pub struct Pane {
    part: Part,
    inner: Margin,
    outer: Margin,
    pub frame: egui::Frame,
}

impl Pane {
    /// `inner` is the space around what is on it, and `flat` its colour in the plain look.
    pub fn new(part: Part, inner: Margin, flat: Color32) -> Self {
        let s = skin();
        let g = s.gap as i8;
        let outer = match part {
            _ if s.plain() => Margin::ZERO,
            Part::Page if s.frame => Margin { left: 0, right: g, top: 0, bottom: 0 },
            _ if s.frame => Margin::ZERO,
            Part::Ground => Margin::ZERO,
            Part::Title => Margin { left: g, right: g, top: g, bottom: 0 },
            Part::Side => Margin { left: g, right: 0, top: g, bottom: g },
            Part::Page => Margin::same(g),
            Part::Queue => Margin { left: 0, right: g, top: g, bottom: g },
            Part::Player => Margin { left: g, right: g, top: 0, bottom: g },
        };
        let frame = egui::Frame::new().inner_margin(inner).outer_margin(outer);
        Self { part, inner, outer, frame: if s.plain() { frame.fill(flat) } else { frame } }
    }

    /// How much longer its panel has to be for the space around it.
    pub fn extra(&self) -> f32 {
        match self.part {
            Part::Side => self.outer.sum().x,
            _ => self.outer.sum().y,
        }
    }

    /// Draws it under what follows, and returns where it is.
    pub fn draw(&self, ui: &Ui, wash: Option<Color32>, glow: Option<Glow>) -> Rect {
        let rect = ui.max_rect() + self.inner;
        let s = skin();
        // The frame of Fluid is the ground itself.
        if !s.plain() && (!s.frame || self.part == Part::Page) {
            glass::pane(ui, rect, self.part, wash, glow);
        }
        rect
    }
}

/// How often Kitsune UI and the wallpaper are looked at, in seconds.
const LOOK: f64 = 2.0;

impl App {
    /// Puts on the look that is chosen, or the one Kitsune UI wears.
    pub(super) fn apply_theme(&mut self) {
        let s = &self.settings;
        let follow = s.follow_kitsune && self.kitsune.found();
        let look = if follow { self.kitsune.look.unwrap_or(Look::Classic) } else { s.look };
        let worn = Skin::new(look, if follow { self.kitsune.glass } else { s.glass });
        let palette = if look == Look::Plain {
            s.theme.as_ref().and_then(|name| self.themes.find(name)).map_or(theme::DARK, |theme| theme.palette)
        } else {
            let own = || skin::palette(look, None);
            match if follow { Source::Kitsune } else { s.colors_from } {
                Source::Theme => own(),
                Source::Kitsune => self.kitsune.palette(look).unwrap_or_else(own),
                Source::Cover => self.cover_color.map_or_else(own, |c| skin::palette(look, Some(skin::from_cover(c)))),
            }
        };
        if palette != p() || worn != skin() {
            skin::wear(worn);
            theme::apply(&self.ctx, palette);
            self.ctx.request_repaint();
        }
    }

    /// Once a frame: follows what Kitsune UI, the cover and the wallpaper do, and has the picture
    /// behind the glass made anew when it no longer fits.
    pub(super) fn tend_backdrop(&mut self) {
        let now = self.ctx.input(|i| i.time);
        let due = now - self.looked >= LOOK || self.looked == 0.0;
        if due {
            self.looked = now.max(0.001);
            if self.kitsune.refresh() {
                self.apply_theme();
            }
        }
        let cover = self.shown().and_then(|t| t.cover);
        let color = [640, 160].into_iter().find_map(|size| crate::art::tint(&crate::tidal::image(cover.as_deref(), size)?));
        let other = self.following.as_ref().and_then(|_| crate::art::there(&self.cache.join("art"), &crate::tidal::image(cover.as_deref(), 640)?));
        if self.settings.colors_from == Source::Cover && color.is_some() && color != self.cover_color {
            self.cover_color = color;
            self.apply_theme();
        }
        let s = skin();
        if s.plain() {
            self.backdrop = None;
            crate::through::wish(None);
            return;
        }
        if !self.out_of_sight() {
            // The wallpaper can change while nothing here moves.
            self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(LOOK + 0.5));
        }
        let follow = self.settings.follow_kitsune && self.kitsune.found();
        let before = self.backdrop.as_ref();
        // Seeing through comes first, where it can be had.
        let see = self.settings.see_through && crate::through::possible() && !self.theater;
        let from = match if see {
            Behind::Through
        } else if follow {
            Behind::Desktop
        } else {
            self.settings.behind
        } {
            Behind::Through => From::Through,
            Behind::Scene => From::Scene,
            // Until the next cover is there, the last one stays.
            Behind::Cover => if self.following.is_some() { other } else { self.cover_file.1.clone() }
                .map(From::Picture)
                .or_else(|| before.map(|o| o.from.clone()))
                .unwrap_or(From::Scene),
            Behind::Desktop => self.desktop(due, follow),
        };
        let order = Order { from, look: s.look, accent: p().accent, blur: s.glass.blur, scale: self.ctx.pixels_per_point() };
        crate::through::wish((see && !self.out_of_sight()).then(|| crate::through::Wish { order: order.clone(), live: self.settings.see_live }));
        if see {
            // Its pictures come by themselves.
            self.backdrop = Some(order);
            return;
        }
        if before == Some(&order) {
            return;
        }
        self.backdrop = Some(order.clone());
        self.spawn(async move {
            let making = order.clone();
            let picture = tokio::task::spawn_blocking(move || backdrop::make(&making)).await?;
            Ok(super::then(move |app| {
                // Only the last one asked for counts.
                if app.backdrop.as_ref() == Some(&order) {
                    glass::show(picture);
                }
            }))
        });
    }

    /// The desktop where the window is: as Kitsune UI keeps it, which knows live wallpapers too, or
    /// else Windows' own wallpaper.
    fn desktop(&self, due: bool, veiled: bool) -> From {
        let before = self.backdrop.as_ref().map(|o| &o.from);
        let Some(window) = self.ctx.input(|i| i.viewport().inner_rect) else { return From::Scene };
        let middle = window.center() * self.ctx.pixels_per_point();
        let (x, y) = (middle.x as i32, middle.y as i32);
        if let Some(file) = &self.kitsune.sheet {
            // While the window stays on the same monitor, the same picture will do.
            if let Some(From::Sheet { file: last, x: lx, y: ly, veiled: lv }) = before
                && last == file
                && *lv == veiled
                && glass::covers(x, y)
            {
                return From::Sheet { file: file.clone(), x: *lx, y: *ly, veiled };
            }
            return From::Sheet { file: file.clone(), x, y, veiled };
        }
        match before {
            Some(last @ From::Wallpaper { .. }) if !due => last.clone(),
            _ => backdrop::wallpaper(x, y).unwrap_or(From::Scene),
        }
    }
}
