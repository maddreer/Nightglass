//! What lies behind the glass: the wallpaper, a landscape in the theme's colours, or the album
//! cover, made ready off the UI thread, both as it is and as frosted glass shows it.

use std::path::{Path, PathBuf};

use egui::Color32;

use crate::skin::{Look, lch, rgb};

/// Pictures are kept this wide at most: they are only ever seen blurred.
const WIDTH: usize = 1720;

/// What a picture is made from. Another one is made when this changes.
#[derive(Clone, PartialEq, Debug)]
pub struct Order {
    pub from: From,
    /// The look and colour of the landscape, which also stands in for a picture that can't be had.
    pub look: Look,
    pub accent: Color32,
    /// The glass's blur (sigma, in points).
    pub blur: f32,
    /// Points to pixels on the screen.
    pub scale: f32,
}

#[derive(Clone, PartialEq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum From {
    Scene,
    /// The screen behind the window, which `through` sees to.
    Through,
    /// A picture spread over the window.
    Picture(PathBuf),
    /// The desktop as Kitsune UI keeps it for glass, and where on the screen it is wanted. `veiled`:
    /// it is already seen through the glass that is asked for.
    Sheet {
        file: PathBuf,
        x: i32,
        y: i32,
        veiled: bool,
    },
    /// The wallpaper on the monitor at this place (x, y, width, height in pixels).
    Wallpaper {
        file: PathBuf,
        monitor: [i32; 4],
        changed: Option<std::time::SystemTime>,
    },
}

/// A picture ready to be looked at.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// As it is, and blurred. RGBA.
    pub clear: Vec<u8>,
    pub soft: Vec<u8>,
    /// The blur (in its own pixels) that is still to be made, where `soft` is empty.
    pub sigma: f32,
    /// It is BGRA instead, as screens are.
    pub bgra: bool,
    /// The part of the screen it shows, in pixels. None: it is spread over the window.
    pub at: Option<[i32; 4]>,
    /// The glass's colour is in it already.
    pub veiled: bool,
}

type Pixels = Vec<[u8; 3]>;

pub fn make(order: &Order) -> Picture {
    let (width, height, clear, at, veiled) = source(order);
    // How many of its own pixels make a point.
    let dense = at.map_or(width as f32 / 1500.0, |[_, _, w, _]| width as f32 / w as f32 * order.scale);
    // A sheet has been through some blur already.
    let blur = if veiled.is_some() { (order.blur - 4.0).max(0.0) } else { order.blur };
    finish(width, height, clear, at, blur * dense, veiled == Some(true))
}

/// What is on the screen (BGRA, `w` x `h`, of `at`) as a picture for glass over other windows: their
/// words would be as sharp as the ones on it, so it is never quite clear. The graphics card blurs it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn from_screen(pixels: Vec<u8>, w: usize, h: usize, at: [i32; 4], order: &Order) -> Picture {
    let sigma = order.blur.max(4.33) * order.scale * w as f32 / at[2].max(1) as f32;
    Picture { width: w, height: h, clear: pixels, soft: Vec::new(), sigma, bgra: true, at: Some(at), veiled: false }
}

/// Four bytes a pixel, half as wide and as high.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn halved(pixels: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (hw, hh) = (w / 2, h / 2);
    let mut half = Vec::with_capacity(hw * hh * 4);
    for y in 0..hh {
        let (one, two) = (&pixels[2 * y * w * 4..][..w * 4], &pixels[(2 * y + 1) * w * 4..][..w * 4]);
        for (a, b) in one.chunks_exact(8).zip(two.chunks_exact(8)) {
            half.extend((0..4).map(|k| ((u32::from(a[k]) + u32::from(a[k + 4]) + u32::from(b[k]) + u32::from(b[k + 4])) / 4) as u8));
        }
    }
    (half, hw, hh)
}

fn finish(width: usize, height: usize, clear: Pixels, at: Option<[i32; 4]>, sigma: f32, veiled: bool) -> Picture {
    let mut soft = clear.clone();
    blurred(&mut soft, width, height, sigma);
    let rgba = |px: Pixels| px.into_iter().flat_map(|[r, g, b]| [r, g, b, 255]).collect();
    Picture { width, height, clear: rgba(clear), soft: rgba(soft), sigma: 0.0, bgra: false, at, veiled }
}

/// The picture asked for; the last part says that it is a sheet, and whether it is ready as it is.
fn source(order: &Order) -> (usize, usize, Pixels, Option<[i32; 4]>, Option<bool>) {
    let found = match &order.from {
        From::Scene | From::Through => None,
        From::Picture(file) => open(file, None).map(|(w, h, px)| (w, h, px, None, None)),
        From::Wallpaper { file, monitor, .. } => {
            open(file, Some(monitor[2] as f32 / monitor[3].max(1) as f32)).map(|(w, h, px)| (w, h, px, Some(*monitor), None))
        }
        From::Sheet { file, x, y, veiled } => {
            std::fs::read(file).ok().and_then(|data| sheet(&data, *x, *y)).map(|(w, h, px, at)| (w, h, px, Some(at), Some(*veiled)))
        }
    };
    found.unwrap_or_else(|| {
        let (w, h) = (1600, 900);
        (w, h, landscape(w, h, order.look, order.accent), None, None)
    })
}

/// A picture file, cut in the middle to `shape` (width over height) as a wallpaper is.
fn open(file: &Path, shape: Option<f32>) -> Option<(usize, usize, Pixels)> {
    let picture = image::load_from_memory(&std::fs::read(file).ok()?).ok()?;
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    let shape = shape.unwrap_or(w / h);
    let (cw, ch) = if w / h > shape { (h * shape, h) } else { (w, w / shape) };
    let part = picture.crop_imm(((w - cw) / 2.0) as u32, ((h - ch) / 2.0) as u32, cw.max(1.0) as u32, ch.max(1.0) as u32);
    let width = (cw as u32).clamp(1, WIDTH as u32);
    let small = part.resize_exact(width, ((width as f32 / shape) as u32).max(1), image::imageops::FilterType::Triangle).to_rgb8();
    Some((small.width() as usize, small.height() as usize, small.pixels().map(|p| p.0).collect()))
}

/// The desktop under the monitor at (`x`, `y`) from Kitsune UI's file: a count, then for each monitor
/// its place, its picture's size and where that begins, then the pictures.
fn sheet(data: &[u8], x: i32, y: i32) -> Option<(usize, usize, Pixels, [i32; 4])> {
    let number = |at: usize| Some(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if data.get(..8)? != b"DGLASS01" {
        return None;
    }
    let mut best = None;
    for i in 0..number(8)?.clamp(0, 16) as usize {
        let head = 12 + 28 * i;
        let at = [number(head)?, number(head + 4)?, number(head + 8)?, number(head + 12)?];
        let inside = (at[0]..at[0] + at[2]).contains(&x) && (at[1]..at[1] + at[3]).contains(&y);
        if inside || best.is_none() {
            best = Some((at, number(head + 16)? as usize, number(head + 20)? as usize, number(head + 24)? as usize));
        }
        if inside {
            break;
        }
    }
    let (at, w, h, from) = best?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || at[2] <= 0 || at[3] <= 0 {
        return None;
    }
    let px = data.get(from..from + w * h * 4)?;
    Some((w, h, px.chunks_exact(4).map(|p| [p[2], p[1], p[0]]).collect(), at))
}

/// Three box blurs each way, which come close to a round one of `sigma`.
fn blurred(px: &mut Pixels, w: usize, h: usize, sigma: f32) {
    let r = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round() as usize;
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut line = Vec::new();
    for _ in 0..3 {
        for y in 0..h {
            smooth(px, y * w, 1, w, r, &mut line);
        }
        for x in 0..w {
            smooth(px, x, w, h, r, &mut line);
        }
    }
}

/// The running mean of `count` pixels, `step` apart from `start` on.
fn smooth(px: &mut Pixels, start: usize, step: usize, count: usize, r: usize, line: &mut Vec<[u8; 3]>) {
    line.clear();
    line.extend((0..count).map(|i| px[start + i * step]));
    let at = |i: isize| line[i.clamp(0, count as isize - 1) as usize].map(u32::from);
    let mut sum = [0u32; 3];
    for i in -(r as isize)..=r as isize {
        let c = at(i);
        (0..3).for_each(|k| sum[k] += c[k]);
    }
    let n = 2 * r as u32 + 1;
    for i in 0..count {
        px[start + i * step] = sum.map(|s| ((s + n / 2) / n) as u8);
        let (new, old) = (at((i + r + 1) as isize), at(i as isize - r as isize));
        (0..3).for_each(|k| sum[k] = sum[k] + new[k] - old[k]);
    }
}

/// Evening over mountains, or over the sea for Coast, in the colour of `accent`.
pub fn landscape(w: usize, h: usize, look: Look, accent: Color32) -> Pixels {
    let coast = look == Look::Coast;
    let (_, chroma, hue) = lch(accent);
    let c = chroma.clamp(0.02, 0.17);
    let color = |c: Color32| [c.r(), c.g(), c.b()].map(f32::from);
    // From the top of the sky down to the horizon.
    let sky = if coast {
        [rgb(0.30, 0.13, 292.0), rgb(0.50, 0.21, 335.0), rgb(0.70, 0.19, 20.0), rgb(0.84, 0.14, 68.0)]
    } else {
        [rgb(0.14, c * 0.5, hue + 6.0), rgb(0.27, c * 0.8, hue + 3.0), rgb(0.48, c * 0.9, hue), rgb(0.72, c * 0.8, hue - 8.0)]
    }
    .map(color);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) };
    let horizon = 0.66;
    // A small noise that is the same every time.
    let hash = |n: i64| {
        let mut n = n.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64) as u64;
        n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        ((n ^ (n >> 27)) % 10_000) as f32 / 10_000.0
    };
    let hills = |x: f32, seed: i64| {
        let (mut sum, mut size, mut step) = (0.0, 0.5, 3.0);
        for _ in 0..6 {
            let at = x * step;
            let (i, f) = (at.floor() as i64, at.fract());
            let f = f * f * (3.0 - 2.0 * f);
            let (a, b) = (hash(i * 131 + seed * 977), hash((i + 1) * 131 + seed * 977));
            sum += (a + (b - a) * f) * size;
            (size, step) = (size * 0.5, step * 2.1);
        }
        sum
    };
    let wide = w as f32 / h as f32;
    let (sun_x, sun_y, sun_r) = if coast { (0.72 * wide, 0.60, 0.17) } else { (0.70 * wide, 0.27, 0.062) };
    let disc = if coast { [255.0, 236.0, 178.0] } else { color(rgb(0.97, 0.03, hue + 40.0)) };
    let ridges: Vec<([f32; 3], Vec<f32>)> = (0..if coast { 1 } else { 4 })
        .map(|i| {
            let deep = i as f32 / 3.0;
            let tone = if coast { [38.0, 20.0, 66.0] } else { color(rgb(0.44 - 0.31 * deep, c * (0.85 - 0.35 * deep), hue + 4.0)) };
            let base = if coast { 0.90 } else { 0.60 + 0.115 * i as f32 };
            let tall = if coast { 0.08 } else { 0.27 - 0.02 * i as f32 };
            (tone, (0..w).map(|x| base + tall * (0.5 - hills(x as f32 / w as f32 * wide * 0.62 + i as f32 * 3.7, i as i64 + 5))).collect())
        })
        .collect();
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        let v = y as f32 / h as f32;
        let t = (v / horizon).min(1.0) * 3.0;
        let i = (t as usize).min(2);
        let air = mix(sky[i], sky[i + 1], t - i as f32);
        for x in 0..w {
            let u = x as f32 / w as f32 * wide;
            let mut c = air;
            let far = (u - sun_x).hypot(v - sun_y);
            if !coast && v < 0.5 && hash((y * w + x) as i64) > 0.9994 {
                c = mix(c, [255.0; 3], 0.75 * (1.0 - v * 2.0));
            }
            c = mix(c, disc, 0.42 * (-(far - sun_r).max(0.0) * if coast { 5.0 } else { 9.0 }).exp());
            c = mix(c, disc, ((sun_r - far) * h as f32).clamp(0.0, 1.0));
            if coast && v > horizon {
                // The sea: the sky upside down, darker, with the sun lying on it in stripes.
                let up = (v - horizon) / (1.0 - horizon);
                c = mix(sky[3], [84.0, 30.0, 110.0], (up * 1.5).min(1.0));
                let stripe = ((up * 26.0).fract() < 0.42) as u8 as f32;
                let across = (1.0 - (u - sun_x).abs() / (sun_r * (1.0 - 0.35 * up))).clamp(0.0, 0.12) / 0.12;
                c = mix(c, disc, 0.75 * stripe * across * (1.0 - up * 0.8));
            }
            for (tone, top) in &ridges {
                let under = ((v - top[x]) * h as f32).clamp(0.0, 1.0);
                // Mist lies in the valleys.
                let mist = if coast { 0.0 } else { ((v - top[x]) * 2.2).clamp(0.0, 0.42) };
                c = mix(c, mix(*tone, sky[2], mist), under);
            }
            px.push(c.map(|v| v as u8));
        }
    }
    px
}

/// Windows' own copy of the wallpaper, and the monitor at a place on the screen.
#[cfg(windows)]
pub fn wallpaper(x: i32, y: i32) -> Option<From> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    let file = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    let none = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: none, rcWork: none, dwFlags: 0 };
    // SAFETY: plain calls; `info` is ours, with its size filled in.
    let known = unsafe { GetMonitorInfoW(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), &mut info) };
    let r = info.rcMonitor;
    let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    (known != 0 && changed.is_some()).then_some(From::Wallpaper { file, monitor: [r.left, r.top, r.right - r.left, r.bottom - r.top], changed })
}

#[cfg(not(windows))]
pub fn wallpaper(_: i32, _: i32) -> Option<From> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_becomes_a_picture_half_its_size() {
        let order = Order { from: From::Through, look: Look::Wave, accent: Color32::WHITE, blur: 0.0, scale: 1.0 };
        // Blue on the left, red on the right, in the screen's order of colours.
        let px: Vec<u8> = (0..80 * 41).flat_map(|i| if i % 80 < 40 { [255, 0, 0, 0] } else { [0, 0, 255, 0] }).collect();
        let (half, w, h) = halved(&px, 80, 41);
        let p = from_screen(half, w, h, [-80, 5, 80, 41], &order);
        assert_eq!((p.width, p.height, p.at, p.clear.len()), (40, 20, Some([-80, 5, 80, 41]), 40 * 20 * 4));
        assert_eq!((&p.clear[..3], &p.clear[39 * 4..39 * 4 + 3]), (&[255, 0, 0][..], &[0, 0, 255][..]));
        // Never sharp: half of the least blur, for half the size.
        assert!(p.bgra && p.soft.is_empty() && (p.sigma - 2.165).abs() < 0.001);
    }

    #[test]
    fn a_blur_softens_an_edge_and_leaves_a_plain_picture_alone() {
        let mut plain = vec![[40, 50, 60]; 30 * 20];
        blurred(&mut plain, 30, 20, 4.0);
        assert!(plain.iter().all(|p| *p == [40, 50, 60]));
        let mut edge: Pixels = (0..30 * 20).map(|i| if i % 30 < 15 { [0; 3] } else { [255; 3] }).collect();
        blurred(&mut edge, 30, 20, 2.0);
        let row = &edge[10 * 30..11 * 30];
        assert!(row[0][0] < 5 && row[29][0] > 250 && (60..200).contains(&row[14][0]));
        assert!(row.windows(2).all(|p| p[0][0] <= p[1][0]));
    }

    #[test]
    fn kitsunes_sheets_are_read() {
        let mut data = b"DGLASS01".to_vec();
        let (w, h) = (4usize, 2usize);
        data.extend(2u32.to_le_bytes());
        for (i, at) in [[-8i32, 0, 8, 4], [0, 0, 8, 4]].iter().enumerate() {
            at.iter().for_each(|v| data.extend(v.to_le_bytes()));
            [w, h, 12 + 56 + i * w * h * 4].iter().for_each(|v| data.extend((*v as u32).to_le_bytes()));
        }
        data.extend([1, 2, 3, 0].repeat(w * h));
        data.extend([4, 5, 6, 0].repeat(w * h));
        let (gw, gh, px, at) = sheet(&data, 3, 1).unwrap();
        assert_eq!((gw, gh, px[0], at), (4, 2, [6, 5, 4], [0, 0, 8, 4]));
        assert_eq!(sheet(&data, -3, 1).unwrap().2[0], [3, 2, 1]);
        // Nowhere on it: the first one. Cut short or something else: none.
        assert_eq!(sheet(&data, 900, 900).unwrap().3[0], -8);
        assert!(sheet(&data[..data.len() - 1], 3, 1).is_none() && sheet(b"PNG", 0, 0).is_none() && sheet(b"", 0, 0).is_none());
    }

    #[test]
    fn there_is_always_a_picture() {
        let order = |from| Order { from, look: Look::Wave, accent: Color32::from_rgb(200, 155, 255), blur: 4.0, scale: 1.0 };
        for from in [From::Scene, From::Picture("/nowhere".into()), From::Sheet { file: "/nowhere".into(), x: 0, y: 0, veiled: true }] {
            let p = make(&order(from));
            assert_eq!((p.clear.len(), p.soft.len(), p.at), (p.width * p.height * 4, p.width * p.height * 4, None));
        }
    }
}
