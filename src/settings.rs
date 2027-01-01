use std::collections::HashMap;
use std::path::Path;

use egui::{RichText, Ui};
use serde::{Deserialize, Serialize};

use fastframe_theme::Catalog;

use crate::app::Action;
use crate::equalizer::Curve;
use crate::skin::{Behind, Glass, Look, Source};
use crate::theme::{Palette, bold, p};
use crate::tidal::Quality;
use crate::view::Sort;
use crate::visual::{Colors, Style};
use crate::widgets::{section, setting as row, switch, tier_choice};

/// What Nightglass remembers between runs, besides the sign-in and the queue: `data/settings.json`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub quality: Quality,
    pub volume: f32,
    /// Scale each track to Tidal's reference loudness.
    pub normalize: bool,
    /// For how many seconds one track runs into the next; none is gapless.
    pub crossfade: f32,
    /// An album played in order isn't faded: its tracks may belong together.
    pub albums_whole: bool,
    pub equalizer: Curve,
    /// Closing the window hides it in the tray rather than quitting.
    pub close_to_tray: bool,
    /// The output device by name, or the system default.
    pub device: Option<String>,
    /// The theme: a palette file's name in `data/themes`, or Nightglass's own look.
    pub theme: Option<String>,
    /// The look, unless it is to be the one Kitsune UI wears; its glass, or the one it comes with;
    /// and where its colours and what is behind the glass come from.
    pub look: Look,
    pub follow_kitsune: bool,
    pub glass: Option<Glass>,
    pub colors_from: Source,
    pub behind: Behind,
    /// See what is really behind the window instead, and that moving.
    pub see_through: bool,
    pub see_live: bool,
    /// Waves along the bottom of the lyrics view that move with the music.
    pub tide: bool,
    /// The visualizer in the lyrics view, and its colours.
    pub visualizer: Style,
    pub visualizer_colors: Colors,
    /// Bars behind the player bar too, whatever page is open.
    pub bar_visualizer: bool,
    /// Look for a new version at each start.
    pub updates: bool,
    /// Show what is playing on the user's Discord profile.
    pub discord: bool,
    /// The window's outer position and inner size (x, y, width, height), while not maximized.
    pub window: Option<[f32; 4]>,
    /// Where the mini player was, and its size.
    pub mini: Option<[f32; 4]>,
    pub maximized: bool,
    /// YouTube Music and Spotify show inside this window, rather than being followed elsewhere.
    pub inside: bool,
    /// No advertisements in YouTube Music's page there.
    pub block_ads: bool,
    /// Playlists of other services, in the sidebar.
    pub links: Vec<crate::links::Link>,
    /// Each kind of list page's sort, and whether it is reversed.
    pub sorts: HashMap<String, (Sort, bool)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: Quality::Max,
            volume: 1.0,
            normalize: false,
            crossfade: 0.0,
            albums_whole: true,
            equalizer: Curve::default(),
            close_to_tray: false,
            device: None,
            theme: None,
            look: Look::default(),
            follow_kitsune: false,
            glass: None,
            colors_from: Source::default(),
            behind: Behind::default(),
            see_through: false,
            see_live: false,
            tide: false,
            visualizer: Style::default(),
            visualizer_colors: Colors::default(),
            bar_visualizer: true,
            updates: true,
            discord: false,
            window: None,
            mini: None,
            maximized: false,
            inside: true,
            block_ads: false,
            links: Vec::new(),
            sorts: HashMap::new(),
        }
    }
}

impl Settings {
    pub fn load(data: &Path) -> Self {
        crate::json::load(&data.join("settings.json")).unwrap_or_default()
    }

    pub fn save(&self, data: &Path) {
        let _ = crate::json::save(&data.join("settings.json"), self);
    }
}

/// The settings page: one card per section, a row per setting with its control on the right. It
/// edits `s` directly; quality goes through an action, since it reloads the playing track.
pub fn page(ui: &mut Ui, s: &mut Settings, themes: &Catalog<Palette>, kitsune: bool, lastfm_user: Option<&str>, data: &Path, actions: &mut Vec<Action>) {
    // One column down the middle of the page, however wide the window.
    let width = ui.available_width().min(760.0);
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - width) / 2.0);
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.add_space(12.0);
            ui.label(RichText::new("Settings").font(bold(32.0)).color(p().text));
            cards(ui, s, themes, kitsune, lastfm_user, data, actions);
            ui.add_space(24.0);
        });
    });
}

fn cards(ui: &mut Ui, s: &mut Settings, themes: &Catalog<Palette>, kitsune: bool, lastfm_user: Option<&str>, data: &Path, actions: &mut Vec<Action>) {
    card(ui, "Appearance", |ui| {
        gallery(ui, s);
        ui.add_space(4.0);
        if kitsune {
            ui.separator();
            row(ui, "Match Kitsune UI", "Wears the style, glass and colours your desktop has, and changes along with it", |ui| {
                switch(ui, &mut s.follow_kitsune)
            });
        }
        let follow = kitsune && s.follow_kitsune;
        if (s.look != Look::Plain || follow) && crate::through::possible() {
            ui.separator();
            row(ui, "See through the window", "Shows what is really behind it, other windows too, instead of only the wallpaper", |ui| {
                switch(ui, &mut s.see_through)
            });
            if s.see_through {
                ui.separator();
                let detail = "For videos and games behind it. Uses more power, and screenshots and shared screens leave Nightglass out while it's on";
                row(ui, "Keep it moving", detail, |ui| switch(ui, &mut s.see_live));
            }
        }
        if s.look != Look::Plain && !follow {
            ui.separator();
            row(ui, "Glass", "How the panes bend and blur what is behind them", |ui| {
                let shown = s.glass.map_or("As the theme has it", Glass::label);
                egui::ComboBox::from_id_salt("glass").width(200.0).height(400.0).selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.glass, None, "As the theme has it");
                    for glass in Glass::ALL {
                        ui.selectable_value(&mut s.glass, Some(glass), glass.label());
                    }
                });
            });
            ui.separator();
            let detail = if s.see_through && crate::through::possible() {
                "What you see through it while seeing through the window is off"
            } else {
                "What you see through it"
            };
            row(ui, "Behind the glass", detail, |ui| {
                egui::ComboBox::from_id_salt("behind").width(200.0).selected_text(s.behind.label()).show_ui(ui, |ui| {
                    for behind in Behind::ALL {
                        ui.selectable_value(&mut s.behind, behind, behind.label());
                    }
                });
            });
            ui.separator();
            row(ui, "Theme colours", "Where the theme takes its colours from", |ui| {
                egui::ComboBox::from_id_salt("colors from").width(200.0).selected_text(s.colors_from.label()).show_ui(ui, |ui| {
                    for source in [Source::Theme, Source::Kitsune, Source::Cover].into_iter().filter(|source| kitsune || *source != Source::Kitsune) {
                        ui.selectable_value(&mut s.colors_from, source, source.label());
                    }
                });
            });
        }
        if s.look == Look::Plain && !follow {
            ui.separator();
            row(ui, "Palette", "Copy a palette in its folder and edit the colours to make your own", |ui| {
                if ui.button("Open folder").clicked() {
                    let _ = open::that(crate::theme::folder(data));
                }
                let shown = s.theme.as_deref().map_or("Nightglass", fastframe_theme::display_name);
                egui::ComboBox::from_id_salt("theme").width(200.0).selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.theme, None, "Nightglass");
                    for theme in themes.picker_themes() {
                        ui.selectable_value(&mut s.theme, Some(theme.filename.clone()), fastframe_theme::display_name(&theme.filename));
                    }
                });
            });
        }
        ui.separator();
        row(ui, "Tide", "Waves along the bottom of the lyrics view that rise and roll with the music", |ui| switch(ui, &mut s.tide));
    });
    card(ui, "Visualizer", |ui| {
        row(ui, "Style", "What moves with the music in the lyrics view. V steps through them, and F11 fills the screen", |ui| {
            egui::ComboBox::from_id_salt("visualizer").width(200.0).selected_text(s.visualizer.label()).show_ui(ui, |ui| {
                for style in Style::ALL {
                    ui.selectable_value(&mut s.visualizer, style, style.label());
                }
            });
        });
        ui.separator();
        row(ui, "Colours", "Where the visualizer takes its colours from", |ui| {
            egui::ComboBox::from_id_salt("visualizer colors").width(200.0).selected_text(s.visualizer_colors.label()).show_ui(ui, |ui| {
                for colors in Colors::ALL {
                    ui.selectable_value(&mut s.visualizer_colors, colors, colors.label());
                }
            });
        });
        ui.separator();
        row(ui, "Player bar", "Soft bars behind the playback controls, on every page", |ui| switch(ui, &mut s.bar_visualizer));
    });
    card(ui, "Playback", |ui| {
        row(ui, "Streaming quality", s.quality.about(), |ui| {
            for q in Quality::ALL.into_iter().rev() {
                if tier_choice(ui, q, s.quality).clicked() {
                    actions.push(Action::Quality(q));
                }
            }
        });
        ui.separator();
        row(ui, "Output device", "Where Nightglass plays, whatever the system default is", |ui| {
            // The devices are listed once each time the menu opens; nothing is opened to list them.
            let listed = egui::Id::new("devices");
            let combo = egui::ComboBox::from_id_salt("device").width(260.0).selected_text(s.device.as_deref().unwrap_or("System default")).show_ui(ui, |ui| {
                let names = ui.data_mut(|d| d.get_temp_mut_or_insert_with(listed, || fastframe_audio::output_device_names().unwrap_or_default()).clone());
                ui.selectable_value(&mut s.device, None, "System default");
                for name in names {
                    ui.selectable_value(&mut s.device, Some(name.clone()), name);
                }
            });
            if combo.inner.is_none() {
                ui.data_mut(|d| d.remove::<Vec<String>>(listed));
            }
        });
        ui.separator();
        row(ui, "Normalize volume", "Play every track at about the same loudness, as Tidal does", |ui| switch(ui, &mut s.normalize));
        ui.separator();
        let mut fades = s.crossfade > 0.0;
        row(ui, "Crossfade", "Each track fades into the next. Off, they follow each other without a gap", |ui| {
            let before = fades;
            switch(ui, &mut fades);
            if fades != before {
                s.crossfade = if fades { 5.0 } else { 0.0 };
            }
            if fades {
                let mut seconds = f64::from(s.crossfade) - 1.0;
                ui.label(RichText::new(format!("{:.0} s", s.crossfade)).color(p().text));
                if crate::widgets::bar(ui, &mut seconds, 11.0, 140.0, true).changed() {
                    s.crossfade = (seconds.round() + 1.0) as f32;
                }
            }
        });
        if fades {
            ui.separator();
            row(ui, "Keep albums whole", "Tracks that follow each other on an album play without a gap instead", |ui| switch(ui, &mut s.albums_whole));
        }
    });
    card(ui, "Equalizer", |ui| crate::app::equalizer::panel(ui, &mut s.equalizer));
    if crate::follow::possible() {
        card(ui, "YouTube Music and Spotify", |ui| {
            let text = "Their websites open in this window. Off, Nightglass follows what plays in your browser or the Spotify app";
            row(ui, "Show them inside Nightglass", text, |ui| switch(ui, &mut s.inside));
            if s.inside {
                let text = "No ads in YouTube Music's page. YouTube's terms don't allow ad blockers, so this is your choice; its changes can break it at times";
                row(ui, "Block ads in YouTube Music", text, |ui| switch(ui, &mut s.block_ads));
            }
        });
    }
    card(ui, "Window", |ui| {
        row(ui, "Close to tray", "Closing the window keeps Nightglass playing in the system tray", |ui| switch(ui, &mut s.close_to_tray));
    });
    card(ui, "Connections", |ui| {
        let detail = lastfm_user.map_or("Scrobble what you play to your Last.fm profile".into(), |user| format!("Scrobbling as {user}"));
        row(ui, "Last.fm", &detail, |ui| match lastfm_user {
            Some(_) if ui.button("Disconnect").clicked() => actions.push(Action::DisconnectLastFm),
            None if ui.button("Connect").clicked() => actions.push(Action::ConnectLastFm),
            _ => {}
        });
        ui.separator();
        // Once it's on, the line says how it is going; it is looked at again each second.
        let detail =
            if s.discord { crate::discord::state() } else { "Show what you're listening to on your Discord profile while the Discord app is open".into() };
        row(ui, "Discord", &detail, |ui| switch(ui, &mut s.discord));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    });
    card(ui, "About", |ui| {
        let home = data.parent().unwrap_or(data);
        row(ui, "Updates", &crate::updates::state(), |ui| {
            switch(ui, &mut s.updates);
            if ui.button("Check now").clicked() {
                actions.push(Action::CheckUpdates);
            }
        });
        ui.separator();
        row(ui, concat!("Nightglass ", env!("CARGO_PKG_VERSION")), &format!("Settings, sign-in and cache live in {}", home.display()), |ui| {
            if ui.button("Open folder").clicked() {
                let _ = open::that(home);
            }
        });
    });
}

/// The looks as little windows to pick from.
fn gallery(ui: &mut Ui, s: &mut Settings) {
    let gap = 12.0;
    let columns = 4;
    let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
    for looks in Look::ALL.chunks(columns) {
        ui.horizontal(|ui| {
            for look in looks {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(width, width * 0.62 + 24.0), egui::Sense::click());
                let chosen = !s.follow_kitsune && s.look == *look;
                preview(ui, egui::Rect::from_min_size(rect.min, egui::vec2(width, width * 0.62)), *look, chosen, response.hovered());
                let ink = if chosen { p().accent } else { p().text };
                ui.painter().text(rect.center_bottom() - egui::vec2(0.0, 1.0), egui::Align2::CENTER_BOTTOM, look.label(), crate::theme::medium(13.0), ink);
                if crate::widgets::clickable(response).clicked() {
                    (s.look, s.follow_kitsune, s.glass) = (*look, false, None);
                }
            }
        });
    }
}

/// One look in small: its evening sky, its panes, and its two lights.
fn preview(ui: &Ui, rect: egui::Rect, look: Look, chosen: bool, hovered: bool) {
    use crate::skin::{Rim, Skin, palette, rgb};
    let skin = Skin::new(look, None);
    let c = if look == Look::Plain { crate::theme::DARK } else { palette(look, None) };
    let painter = ui.painter_at(rect.expand(3.0));
    let (_, chroma, hue) = crate::skin::lch(c.accent);
    let sky = match look {
        Look::Plain => [c.window, c.window],
        Look::Coast => [rgb(0.38, 0.16, 305.0), rgb(0.72, 0.18, 30.0)],
        _ => [rgb(0.22, chroma * 0.8, hue + 4.0), rgb(0.60, chroma, hue)],
    };
    painter.add(egui::Shape::gradient_rect(rect, egui::Direction::TopDown, sky));
    if skin.frame {
        painter.rect_filled(rect, 0.0, c.panel);
    }
    let seen = if skin.glass.solid > 0.0 { 1.0 } else { skin.glass.tint.max(0.45) };
    let g = if skin.plain() { 0.0 } else { 4.0 };
    let r = skin.radius * 0.28;
    let side = rect.width() * 0.25;
    let foot = rect.bottom() - rect.height() * 0.24;
    let page = egui::Rect::from_min_max(egui::pos2(rect.left() + side + g, rect.top() + g), egui::pos2(rect.right() - g, foot - g));
    if skin.frame {
        painter.add(egui::Shape::gradient_rect(page, egui::Direction::TopDown, sky));
        painter.rect_filled(page, r, c.window.gamma_multiply(0.7));
    } else {
        let left = egui::Rect::from_min_max(rect.min + egui::vec2(g, g), egui::pos2(rect.left() + side, foot - g));
        let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + g, foot), rect.max - egui::vec2(g, g));
        for (pane, color) in [(left, c.panel), (page, c.window), (bar, c.panel)] {
            painter.rect_filled(pane, r, color.gamma_multiply(seen));
            let line = match skin.rim {
                Rim::None => continue,
                Rim::Line => c.text.gamma_multiply(0.18),
                Rim::Lit | Rim::Soft => c.accent.gamma_multiply(0.6),
                Rim::Neon => c.accent.lerp_to_gamma(c.accent2, if pane == bar { 1.0 } else { 0.2 }),
            };
            painter.rect_stroke(pane, r, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);
        }
    }
    for i in 0..3 {
        let at = egui::pos2(rect.left() + g + 7.0, rect.top() + g + 9.0 + 8.0 * i as f32);
        painter.rect_filled(
            egui::Rect::from_min_size(at, egui::vec2(side * (0.62 - 0.1 * i as f32), 3.0)),
            1.5,
            if i == 0 { c.accent } else { c.secondary.gamma_multiply(0.6) },
        );
    }
    let bars = 11;
    for i in 0..bars {
        let x = page.left() + 8.0 + (page.width() - 16.0) * i as f32 / bars as f32;
        let tall = page.height() * (0.25 + 0.5 * (i as f32 * 1.7 + 0.8).sin().abs());
        let bar =
            egui::Rect::from_min_max(egui::pos2(x, page.bottom() - 5.0 - tall), egui::pos2(x + (page.width() - 16.0) / bars as f32 * 0.6, page.bottom() - 5.0));
        painter.rect_filled(bar, 1.0, c.accent.lerp_to_gamma(c.accent2, i as f32 / bars as f32));
    }
    painter.circle_filled(egui::pos2(rect.center().x, foot + (rect.bottom() - foot - g) / 2.0), 5.0, if skin.plain() { c.text } else { c.accent });
    let edge = if chosen { egui::Stroke::new(2.0, p().accent) } else { egui::Stroke::new(1.0, p().text.gamma_multiply(if hovered { 0.5 } else { 0.14 })) };
    painter.rect_stroke(rect, 4.0, edge, egui::StrokeKind::Outside);
}

fn card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    section(ui, title, |_| {});
    egui::Frame::new().fill(p().surface).corner_radius(10).inner_margin(egui::Margin::symmetric(20, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}
