//! The looks Nightglass can wear: its own, and those of Kitsune UI, with their glass. A look decides
//! the shapes and where the colours come from; what lies behind the glass is `backdrop`'s business.

use std::path::PathBuf;
use std::sync::RwLock;
use std::time::SystemTime;

use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::theme::{DARK, Palette};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Look {
    /// Nightglass's own: flat, edge to edge, in the colours of a palette file if one is chosen.
    #[default]
    Plain,
    Classic,
    Wave,
    Cards,
    Fluid,
    Bloom,
    Flair,
    Coast,
}

impl Look {
    pub const ALL: [Self; 8] = [Self::Plain, Self::Classic, Self::Wave, Self::Cards, Self::Fluid, Self::Bloom, Self::Flair, Self::Coast];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Nightglass",
            Self::Classic => "Classic",
            Self::Wave => "Wave",
            Self::Cards => "Cards",
            Self::Fluid => "Fluid",
            Self::Bloom => "Bloom",
            Self::Flair => "Flair",
            Self::Coast => "Coast",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().skip(1).find(|l| l.label().eq_ignore_ascii_case(name.trim()))
    }

    /// The glass it comes with.
    fn glass(self) -> Glass {
        match self {
            Self::Plain | Self::Cards | Self::Fluid | Self::Flair => Glass::Solid,
            Self::Classic => Glass::Frosted,
            Self::Wave => Glass::Liquid,
            Self::Bloom => Glass::Milky,
            Self::Coast => Glass::Dusk,
        }
    }

    /// The colour everything else follows from, and the second one of its lights.
    fn seeds(self) -> (Color32, Color32) {
        let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        match self {
            Self::Plain => (DARK.accent, DARK.accent),
            Self::Classic => (c(0x8fb4ff), c(0x8fb4ff)),
            Self::Wave => (c(0xc99bff), c(0xc99bff)),
            Self::Cards => (c(0xff8a94), c(0xff8a94)),
            Self::Fluid => (c(0x74e3c9), c(0x74e3c9)),
            Self::Bloom => (c(0x8cc4ff), c(0xcdb2f5)),
            Self::Flair => (c(0xff9aa6), c(0xffb48a)),
            Self::Coast => (c(0xff5ea6), c(0x45d6e6)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Glass {
    Clear,
    Liquid,
    Soft,
    Frosted,
    Drop,
    Milky,
    Dusk,
    Solid,
}

impl Glass {
    pub const ALL: [Self; 8] = [Self::Clear, Self::Liquid, Self::Soft, Self::Frosted, Self::Drop, Self::Milky, Self::Dusk, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Liquid => "Liquid (wavy)",
            Self::Soft => "Soft",
            Self::Frosted => "Frosted",
            Self::Drop => "Water drop (waviest)",
            Self::Milky => "Milky",
            Self::Dusk => "Dusk (dark)",
            Self::Solid => "None (solid)",
        }
    }

    /// Lengths are in points. The measures are those of Kitsune UI's glass in its windows.
    pub fn recipe(self) -> Recipe {
        let liquid = Recipe { blur: 4.33, tint: 0.30, bevel: 64.0, depth: 210.0, power: 0.342, split: 0.40, dome: 0.05, adapt: 0.35, solid: 0.0 };
        match self {
            Self::Clear => Recipe { blur: 2.0, ..liquid },
            Self::Liquid => liquid,
            Self::Soft => Recipe { blur: 10.0, tint: 0.44, split: 0.20, ..liquid },
            Self::Frosted => Recipe { blur: 16.0, tint: 0.54, depth: 140.0, split: 0.0, dome: 0.0, ..liquid },
            Self::Drop => Recipe { blur: 2.67, bevel: 96.0, depth: 260.0, power: 0.412, dome: 0.09, ..liquid },
            Self::Milky => Recipe { blur: 13.3, tint: 0.62, bevel: 14.0, depth: 26.0, power: 0.31, split: 0.0, dome: 0.0, adapt: 0.25, ..liquid },
            Self::Dusk => Recipe { blur: 11.3, tint: 0.80, bevel: 10.0, depth: 10.0, power: 0.23, split: 0.0, dome: 0.0, adapt: 0.15, ..liquid },
            Self::Solid => Recipe { blur: 16.0, tint: 0.60, bevel: 1.0, depth: 0.0, split: 0.0, dome: 0.0, solid: 1.0, ..liquid },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    /// The blur's sigma.
    pub blur: f32,
    /// How much of its own colour lies over what is behind, and how much more over what stands out.
    pub tint: f32,
    pub adapt: f32,
    /// How wide the curved rim is, how thick the glass, and how strongly it bends light.
    pub bevel: f32,
    pub depth: f32,
    pub power: f32,
    /// How far apart it bends the colours.
    pub split: f32,
    /// How much the middle magnifies.
    pub dome: f32,
    /// 1 when nothing shows through at all.
    pub solid: f32,
}

/// Where the colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    #[default]
    Theme,
    Kitsune,
    Cover,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "The theme's own",
            Self::Kitsune => "Kitsune UI's",
            Self::Cover => "The album cover",
        }
    }
}

/// What is seen through the glass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Behind {
    /// The desktop's wallpaper, where the window lies on it.
    #[default]
    Desktop,
    /// Whatever is really behind the window, other windows too.
    Through,
    /// A landscape in the theme's colours.
    Scene,
    Cover,
}

impl Behind {
    /// The ones to pick from; seeing through has its own switch.
    pub const ALL: [Self; 3] = [Self::Desktop, Self::Scene, Self::Cover];

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Your wallpaper",
            Self::Through => "What is really there",
            Self::Scene => "The theme's landscape",
            Self::Cover => "The album cover",
        }
    }
}

/// How a pane's edge is lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rim {
    None,
    /// A quiet line.
    Line,
    /// A thin line of light in the accent's colour, paler, and a stronger one in the accent itself.
    Lit,
    Soft,
    /// A bright line from one accent to the other.
    Neon,
}

/// The shape of the play button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Round,
    Pill,
    Flower,
    /// Round while paused, a soft square while playing.
    Soft,
}

/// How the seek and volume bars are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track {
    Line,
    /// Two pieces with an upright handle between them.
    Split,
    Thick,
}

/// Everything the drawing needs to know of the look in use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    pub look: Look,
    pub glass: Recipe,
    /// The space around the panes, and how round they are.
    pub gap: f32,
    pub radius: f32,
    /// How round what is picked in a list is.
    pub row: f32,
    pub rim: Rim,
    /// The side, top and bottom are one frame around the page.
    pub frame: bool,
    pub button: Button,
    pub track: Track,
    /// Narrow capitals for titles.
    pub narrow: bool,
}

const PLAIN: Skin = Skin {
    look: Look::Plain,
    glass: Recipe { blur: 0.0, tint: 1.0, adapt: 0.0, bevel: 1.0, depth: 0.0, power: 0.0, split: 0.0, dome: 0.0, solid: 1.0 },
    gap: 0.0,
    radius: 0.0,
    row: 8.0,
    rim: Rim::None,
    frame: false,
    button: Button::Round,
    track: Track::Line,
    narrow: false,
};

impl Skin {
    pub fn new(look: Look, glass: Option<Glass>) -> Self {
        let base = Self { look, glass: glass.unwrap_or(look.glass()).recipe(), gap: 8.0, radius: 18.0, row: 12.0, rim: Rim::Line, ..PLAIN };
        match look {
            Look::Plain => PLAIN,
            Look::Classic => Self { radius: 14.0, row: 10.0, ..base },
            Look::Wave => Self { radius: 23.0, row: 14.0, rim: Rim::Lit, button: Button::Pill, ..base },
            Look::Cards => Self { gap: 12.0, radius: 30.0, row: 17.0, rim: Rim::None, button: Button::Soft, track: Track::Split, ..base },
            Look::Fluid => Self { gap: 12.0, radius: 28.0, row: 17.0, rim: Rim::None, frame: true, button: Button::Pill, track: Track::Split, ..base },
            Look::Bloom => Self { gap: 10.0, radius: 28.0, row: 17.0, rim: Rim::Soft, button: Button::Flower, track: Track::Thick, ..base },
            Look::Flair => Self { gap: 8.0, radius: 18.0, row: 10.0, rim: Rim::Line, track: Track::Thick, ..base },
            Look::Coast => Self { radius: 18.0, row: 8.0, rim: Rim::Neon, button: Button::Soft, narrow: true, ..base },
        }
    }

    pub fn plain(&self) -> bool {
        self.look == Look::Plain
    }
}

static SKIN: RwLock<Skin> = RwLock::new(PLAIN);

/// The look in use.
pub fn skin() -> Skin {
    *SKIN.read().unwrap()
}

pub fn wear(skin: Skin) {
    *SKIN.write().unwrap() = skin;
}

/// The colours of `look`, from its own seed or from `accents`.
pub fn palette(look: Look, accents: Option<(Color32, Color32)>) -> Palette {
    let own = look.seeds();
    let (one, two) = accents.unwrap_or(own);
    // Coast is one fixed evening: plum ground, pink and blue light.
    if look == Look::Coast && accents.is_none() {
        let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        return colors([c(0x211a2e), c(0x2c243b), c(0x392f4c)], [c(0xf6f1fa), c(0xcbc0d8), c(0x9f93b3)], c(0x9488a8), one, two);
    }
    // Everything is a tone of the accent: three grounds that are nearly grey, and text that is nearly white.
    let (_, chroma, hue) = lch(one);
    let strong = if chroma < 0.03 { chroma.max(0.015) } else { chroma.clamp(0.07, 0.16) };
    let (grey, quiet) = ((strong * 0.12).min(0.014), (strong * 0.25).min(0.03));
    let (levels, colour) = match look {
        // Nearly black, with hardly any colour.
        Look::Flair => ([0.135, 0.175, 0.225], 0.7),
        // More of the accent in the ground.
        Look::Wave | Look::Cards => ([0.185, 0.23, 0.285], 2.4),
        Look::Coast => ([0.235, 0.275, 0.325], 2.0),
        _ => ([0.17, 0.215, 0.26], 1.0),
    };
    colors(levels.map(|l| rgb(l, grey * colour, hue)), [rgb(0.945, grey, hue), rgb(0.825, quiet, hue), rgb(0.67, quiet, hue)], rgb(0.62, quiet, hue), one, two)
}

/// The palette for these grounds (page, panels, raised), texts (from bright to dim), line and lights.
fn colors(ground: [Color32; 3], text: [Color32; 3], line: Color32, one: Color32, two: Color32) -> Palette {
    let clear = |c: Color32, a: f32| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0) as u8);
    let readable = |c: Color32| {
        let (l, ch, h) = lch(c);
        rgb(l.max(0.74), ch.min(0.19), h)
    };
    Palette {
        dark: true,
        window: ground[0],
        panel: ground[1],
        // On glass these are washes of light, so what is behind stays alive in them.
        surface: clear(text[0], 0.075),
        surface_hover: clear(text[0], 0.135),
        surface_active: clear(text[0], 0.19),
        outline: clear(line, 0.34),
        text: text[0],
        secondary: text[1],
        dim: text[2],
        accent: readable(one),
        accent2: readable(two),
        danger: Color32::from_rgb(0xff, 0x7a, 0x78),
        overlay: ground[2],
        shadow: Color32::from_black_alpha(170),
    }
}

/// The accents in a cover's colour.
pub fn from_cover(color: Color32) -> (Color32, Color32) {
    let (_, c, h) = lch(color);
    (rgb(0.80, (c * 1.1).clamp(0.02, 0.15), h), rgb(0.82, (c * 0.9).clamp(0.02, 0.13), h + 50.0))
}

/// What Kitsune UI says about itself in its folder: the style it wears and its colours.
#[derive(Default)]
pub struct Kitsune {
    pub look: Option<Look>,
    pub glass: Option<Glass>,
    accents: Option<(Color32, Color32)>,
    surface: Option<Color32>,
    /// The file with the desktop as its windows see it.
    pub sheet: Option<PathBuf>,
    stamps: Vec<Option<SystemTime>>,
}

impl Kitsune {
    /// Whether it is there at all.
    pub fn found(&self) -> bool {
        self.accents.is_some()
    }

    /// Its colours, in the way `look` wears them.
    pub fn palette(&self, look: Look) -> Option<Palette> {
        // Coast brings its own evening light whatever the wallpaper is.
        let accents = self.accents.filter(|_| look != Look::Coast);
        let mut p = palette(look, Some(accents.or(self.accents.map(|_| look.seeds()))?));
        if look == Look::Coast {
            return Some(palette(look, None));
        }
        if let Some(surface) = self.surface.filter(|_| look != Look::Flair) {
            let (l, c, h) = lch(surface);
            // Light desktops keep a dark player: its text and artwork are made for that.
            if l < 0.4 {
                // Wave has a good part of the accent in its ground.
                let (_, strong, hue) = lch(p.accent);
                let some = if look == Look::Wave { 0.2 } else { 0.0 };
                let ground = |up: f32| rgb(l + up, c, h).lerp_to_gamma(rgb(0.37, strong.clamp(0.07, 0.16), hue), some);
                p.window = ground(0.0);
                p.panel = ground(0.045);
                p.overlay = ground(0.09);
            }
        }
        Some(p)
    }

    /// Reads what changed since the last time. Returns whether anything did.
    pub fn refresh(&mut self) -> bool {
        let (Some(roaming), Some(local)) = (std::env::var_os("APPDATA"), std::env::var_os("LOCALAPPDATA")) else { return false };
        let folder = PathBuf::from(roaming).join("Dynamio");
        let glass = PathBuf::from(local).join("Dynamio").join("glass");
        let (config, scheme) = (folder.join("config.toml"), folder.join("scheme.json"));
        let changed = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let stamps = vec![changed(&config), changed(&scheme), changed(&glass)];
        if stamps == self.stamps {
            return false;
        }
        self.stamps = stamps;
        (self.look, self.glass) = std::fs::read_to_string(&config).map(|text| style(&text)).unwrap_or_default();
        let colors = std::fs::read(&scheme).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
        (self.accents, self.surface) = colors.as_ref().map(scheme_colors).unwrap_or_default();
        // The newest one is the one in use; the others are on their way out.
        self.sheet = std::fs::read_dir(&glass).ok().and_then(|files| {
            files
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|e| e == "bin"))
                .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
                .map(|f| f.path())
        });
        true
    }
}

/// The style and glass named in the `[style]` part of Kitsune's settings.
fn style(text: &str) -> (Option<Look>, Option<Glass>) {
    let mut inside = false;
    let (mut look, mut glass) = (None, None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.starts_with("[style]");
        } else if let Some((key, value)) = line.split_once('=').filter(|_| inside) {
            let value = value.split('#').next().unwrap_or_default().trim().trim_matches(['"', '\'']);
            match key.trim() {
                "name" => look = Look::named(value),
                "glass_look" => glass = Glass::ALL[..5].iter().copied().find(|g| format!("{g:?}").eq_ignore_ascii_case(value)),
                _ => {}
            }
        }
    }
    // Only Wave lets one choose; there "clear" is what it has unless told otherwise.
    let look = look.or(Some(Look::Classic));
    (look, if look == Some(Look::Wave) { glass.or(Some(Glass::Clear)) } else { None })
}

fn scheme_colors(v: &Value) -> (Option<(Color32, Color32)>, Option<Color32>) {
    let color = |key: &str| Color32::from_hex(v[key].as_str()?).ok();
    (color("primary").map(|one| (one, color("tertiary").unwrap_or(one))), color("surface"))
}

/// Lightness, chroma and hue (degrees) as the eye sees them: OKLCH.
pub fn lch(c: Color32) -> (f32, f32, f32) {
    let linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (linear(c.r()), linear(c.g()), linear(c.b()));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let (a, b) = (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s);
    (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
}

pub fn rgb(l: f32, c: f32, h: f32) -> Color32 {
    let (l, mut c) = (l.clamp(0.0, 1.0), c);
    let at = |c: f32| {
        let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
        let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
            -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
            -0.004_196_086 * x - 0.703_418_6 * y + 1.707_614_7 * z,
        ]
    };
    // A colour no screen can show gives up strength, not its hue.
    while c > 0.001 && at(c).iter().any(|v| !(-0.001..=1.001).contains(v)) {
        c *= 0.94;
    }
    let [r, g, b] = at(c).map(|v| {
        let v = v.clamp(0.0, 1.0);
        ((if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    });
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let f = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b()) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn colors_survive_the_way_there_and_back() {
        for c in [Color32::WHITE, Color32::BLACK, Color32::from_rgb(255, 94, 166), Color32::from_rgb(20, 40, 90), Color32::from_rgb(120, 230, 200)] {
            let (l, ch, h) = lch(c);
            let back = rgb(l, ch, h);
            for i in 0..3 {
                assert!(back.to_array()[i].abs_diff(c.to_array()[i]) <= 2, "{c:?} came back as {back:?}");
            }
        }
    }

    #[test]
    fn every_look_is_readable_in_any_color() {
        let seeds = [
            None,
            Some(Color32::from_rgb(10, 10, 60)),
            Some(Color32::from_rgb(255, 240, 0)),
            Some(Color32::from_rgb(128, 128, 128)),
            Some(Color32::from_rgb(200, 0, 0)),
        ];
        for look in Look::ALL.into_iter().skip(1) {
            for seed in seeds {
                let p = palette(look, seed.map(from_cover));
                for ground in [p.window, p.panel, p.overlay] {
                    assert!(contrast(p.text, ground) > 10.0, "{look:?} {seed:?}");
                    assert!(contrast(p.secondary, ground) > 6.0, "{look:?} {seed:?}");
                    assert!(contrast(p.dim, ground) > 3.5, "{look:?} {seed:?}");
                    assert!(contrast(p.accent, ground) > 4.5, "{look:?} {seed:?}");
                }
            }
        }
    }

    #[test]
    fn kitsunes_settings_are_understood() {
        let text = "[general]\nname = \"no\"\n[style]\nname = \"wave\"   # classic | wave\nglass_look = \"drop\"\n[dock]\nname = \"x\"";
        assert_eq!(style(text), (Some(Look::Wave), Some(Glass::Drop)));
        assert_eq!(style("[style]\nname = 'Coast'"), (Some(Look::Coast), None));
        assert_eq!(style("[style]\nname = \"wave\""), (Some(Look::Wave), Some(Glass::Clear)));
        assert_eq!(style(""), (Some(Look::Classic), None));
        let v = serde_json::json!({ "dark": true, "primary": "#ff8040", "tertiary": "#40ff80", "surface": "#101418" });
        assert_eq!(scheme_colors(&v), (Some((Color32::from_rgb(255, 128, 64), Color32::from_rgb(64, 255, 128))), Some(Color32::from_rgb(16, 20, 24))));
        assert_eq!(scheme_colors(&Value::Null), (None, None));
    }
}
