//! Panes of glass, drawn by the graphics card beneath what is on them: a picture seen through a
//! rounded sheet whose rim is curved, so it bends there, with a little of the rainbow in it.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};

use eframe::{egui_glow, glow};
use egui::{Color32, Rect, Ui};
use glow::HasContext;

use crate::backdrop::Picture;
use crate::skin::{Rim, skin};
use crate::theme::p;

/// The part of the window a pane carries, which decides how much of its own colour it has.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    /// The whole window, behind everything.
    Ground,
    Title,
    Side,
    Page,
    Queue,
    Player,
}

/// A picture on its way to the graphics card, and where the last one belongs.
#[derive(Default)]
struct Shelf {
    fresh: Option<Picture>,
    at: Option<[i32; 4]>,
    size: (f32, f32),
}

static SHELF: LazyLock<Mutex<Shelf>> = LazyLock::new(Default::default);
static CARD: Mutex<Option<Card>> = Mutex::new(None);
/// This graphics card can't: the panes are plain then.
static FAILED: AtomicBool = AtomicBool::new(false);

pub fn show(picture: Picture) {
    let mut shelf = SHELF.lock().unwrap();
    shelf.at = picture.at;
    shelf.size = (picture.width as f32, picture.height as f32);
    shelf.fresh = Some(picture);
}

/// Whether the picture in use shows this place on the screen. One that isn't there yet will.
pub fn covers(x: i32, y: i32) -> bool {
    SHELF.lock().unwrap().at.is_none_or(|[l, t, w, h]| (l..l + w).contains(&x) && (t..t + h).contains(&y))
}

/// Colour from the top of a page that fades on the way down: `height` tall and `scrolled` up.
#[derive(Clone, Copy)]
pub struct Glow {
    pub color: Color32,
    pub scrolled: f32,
}

/// Draws the pane of `part` on `rect`. `wash` is a colour over all of it (its alpha says how much).
pub fn pane(ui: &Ui, rect: Rect, part: Part, wash: Option<Color32>, glow: Option<Glow>) {
    let s = skin();
    let c = p();
    let (radius, rim) = if part == Part::Ground { (0.0, Rim::None) } else { (s.radius, s.rim) };
    let solid = s.glass.solid > 0.0;
    // Its own colour over the glass; without glass there is nothing else.
    let (fill, much) = match part {
        Part::Ground if s.frame => (c.panel, 1.0),
        Part::Ground => (Color32::BLACK, if solid { 0.35 } else { 0.18 }),
        Part::Page if s.frame => (c.window, if solid { 0.62 } else { 0.10 }),
        Part::Page => (c.window, if solid { 1.0 } else { 0.18 }),
        Part::Player if s.look == crate::skin::Look::Cards => (c.panel.lerp_to_gamma(c.accent, 0.10), if solid { 1.0 } else { 0.10 }),
        Part::Player | Part::Title => (c.panel, if solid { 1.0 } else { 0.24 }),
        _ => (c.panel, if solid { 1.0 } else { 0.16 }),
    };
    let ctx = ui.ctx();
    if part != Part::Ground {
        let shadow = egui::epaint::Shadow { offset: [0, 3], blur: 14, spread: 0, color: Color32::from_black_alpha(70) };
        ui.painter().add(shadow.as_shape(rect, radius));
    }
    if FAILED.load(Relaxed) {
        ui.painter().rect_filled(rect, radius, fill.to_opaque());
        if let Some(wash) = wash {
            ui.painter().rect_filled(rect, radius, wash);
        }
        if rim != Rim::None {
            ui.painter().rect_stroke(rect, radius, egui::Stroke::new(1.0, c.accent.gamma_multiply(0.35)), egui::StrokeKind::Inside);
        }
        return;
    }
    let ppp = ctx.pixels_per_point();
    let window = ctx.content_rect();
    let corner = ctx.input(|i| i.viewport().inner_rect).map_or(egui::Pos2::ZERO, |r| r.min);
    let (at, size) = {
        let shelf = SHELF.lock().unwrap();
        (shelf.at, shelf.size)
    };
    // The picture's corner as seen from the pane's, and its size, all in pixels.
    let picture = match at {
        Some([x, y, w, h]) => {
            let here = (corner.to_vec2() + rect.min.to_vec2()) * ppp;
            [x as f32 - here.x, y as f32 - here.y, w as f32, h as f32]
        }
        None => {
            let (w, h) = (window.width() * ppp, window.height() * ppp);
            let grow = (w / size.0.max(1.0)).max(h / size.1.max(1.0));
            let (pw, ph) = (size.0 * grow, size.1 * grow);
            [(w - pw) / 2.0 - rect.left() * ppp, (h - ph) / 2.0 - rect.top() * ppp, pw, ph]
        }
    };
    let f = |c: Color32| [f32::from(c.r()) / 255.0, f32::from(c.g()) / 255.0, f32::from(c.b()) / 255.0];
    let with = |c: Color32, a: f32| {
        let [r, g, b] = f(c);
        [r, g, b, a]
    };
    let (one, two) = match rim {
        Rim::None => ([0.0; 4], [0.0; 4]),
        Rim::Line => (with(c.text, 0.13), with(c.text, 0.07)),
        Rim::Lit => (with(c.accent.lerp_to_gamma(Color32::WHITE, 0.45), 0.62), with(c.accent, 0.20)),
        Rim::Neon => (with(c.accent, 0.95), with(c.accent2, 0.95)),
    };
    let wash = wash.map_or([0.0; 4], |w| {
        let [r, g, b, a] = w.to_srgba_unmultiplied();
        [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0]
    });
    let set = Values {
        size: [rect.width() * ppp, rect.height() * ppp],
        picture,
        radius: radius * ppp,
        // A pane too small for its rim gets a narrower one.
        bevel: (s.glass.bevel * ppp).min(rect.height().min(rect.width()) * ppp * 0.42).max(1.0),
        bend: if part == Part::Ground { 0.0 } else { s.glass.bend * ppp * (rect.height().min(rect.width()) / 150.0).min(1.0) },
        split: s.glass.split,
        soft: if part == Part::Ground { 0.0 } else { 1.0 },
        fill: with(fill, much),
        wash,
        glow: glow.map_or([0.0; 4], |g| with(g.color, 0.55)),
        glow_at: glow.map_or([0.0, 1.0], |g| [-g.scrolled * ppp, 460.0 * ppp]),
        one,
        two,
        shine: if solid || part == Part::Ground {
            0.0
        } else if s.glass.bend > 20.0 {
            0.30
        } else {
            0.10
        },
        line: if rim == Rim::Neon { 1.6 } else { 1.1 } * ppp,
    };
    let callback = egui_glow::CallbackFn::new(move |_, painter| draw(painter.gl(), &set));
    ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(callback) });
}

#[derive(Clone, Copy)]
struct Values {
    size: [f32; 2],
    picture: [f32; 4],
    radius: f32,
    bevel: f32,
    bend: f32,
    split: f32,
    soft: f32,
    fill: [f32; 4],
    wash: [f32; 4],
    glow: [f32; 4],
    glow_at: [f32; 2],
    one: [f32; 4],
    two: [f32; 4],
    shine: f32,
    line: f32,
}

struct Card {
    program: glow::Program,
    corners: glow::VertexArray,
    clear: glow::Texture,
    soft: glow::Texture,
    ready: bool,
}

const VERTEX: &str = "
out vec2 place;
void main() {
    vec2 corner = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    place = vec2(corner.x, 1.0 - corner.y);
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}";

const FRAGMENT: &str = "
precision highp float;
in vec2 place;
out vec4 color;
uniform sampler2D clear_picture;
uniform sampler2D soft_picture;
uniform vec2 size;
uniform vec4 picture;
uniform float radius, bevel, bend, split, soft, shine, line;
uniform vec4 fill, wash, glow, one, two;
uniform vec2 glow_at;

// How far outside the rounded sheet a point is.
float outside(vec2 at, float r) {
    vec2 q = abs(at - size * 0.5) - size * 0.5 + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

vec3 behind(vec2 at) {
    vec2 uv = (at - picture.xy) / picture.zw;
    // Past the picture's edge it is seen in a mirror.
    uv = 1.0 - abs(1.0 - mod(uv, 2.0));
    return mix(texture(clear_picture, uv).rgb, texture(soft_picture, uv).rgb, soft);
}

void main() {
    vec2 at = place * size;
    float deep = -outside(at, radius);
    float seen = radius > 0.0 ? clamp(deep + 0.5, 0.0, 1.0) : 1.0;
    if (seen <= 0.0) discard;

    // The rim is a quarter of a round edge: flat inside, steep at the very end.
    // Its corners are as round as the rim is wide, or it would have a crease along each diagonal.
    float turn = min(max(radius, bevel * 1.5), min(size.x, size.y) * 0.5);
    float rise = clamp(1.0 + outside(at, turn) / bevel, 0.0, 1.0);
    vec2 e = vec2(1.0, 0.0);
    vec2 way = vec2(outside(at + e.xy, turn) - outside(at - e.xy, turn), outside(at + e.yx, turn) - outside(at - e.yx, turn));
    way = length(way) > 0.001 ? normalize(way) : vec2(0.0);
    float slope = rise * rise * (0.35 + 0.65 * rise * rise);
    vec2 push = -way * slope * bend;

    vec3 c;
    if (split > 0.0 && slope > 0.002) {
        c = vec3(behind(at + push * (1.0 - split * 0.35)).r, behind(at + push).g, behind(at + push * (1.0 + split * 0.35)).b);
    } else {
        c = behind(at + push);
    }
    c = mix(c, fill.rgb, fill.a);
    float down = clamp((at.y - glow_at.x) / glow_at.y, 0.0, 1.0);
    c = mix(c, glow.rgb, glow.a * (1.0 - down) * step(glow_at.x, at.y));
    c = mix(c, wash.rgb, wash.a);

    // Light from the upper left on the curve, and some of it back from the other side.
    float lit = max(dot(way, normalize(vec2(-0.45, -0.9))), 0.0);
    float back = max(dot(way, normalize(vec2(0.45, 0.9))), 0.0);
    c += shine * pow(rise, 5.0) * (pow(lit, 2.0) + 0.45 * pow(back, 3.0));

    float edge = 1.0 - smoothstep(line * 0.6, line * 1.5, abs(deep - line * 0.6));
    float along = clamp((place.x + place.y) * 0.5, 0.0, 1.0);
    vec4 rim = mix(one, two, smoothstep(0.1, 0.9, along));
    c = mix(c, rim.rgb, rim.a * edge);
    // Neon also glows a little inwards.
    c += rim.rgb * 0.10 * step(0.9, rim.a) * exp(-max(deep, 0.0) / (line * 5.0));
    color = vec4(clamp(c, 0.0, 1.0) * seen, seen);
}";

impl Card {
    fn new(gl: &glow::Context) -> Result<Self, String> {
        let version = egui_glow::ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return Err("too old a graphics driver".into());
        }
        // SAFETY: OpenGL calls on the context that egui draws with, on its thread.
        unsafe {
            let program = gl.create_program()?;
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{}\n{text}", version.version_declaration()));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            Ok(Self { program, corners: gl.create_vertex_array()?, clear: gl.create_texture()?, soft: gl.create_texture()?, ready: false })
        }
    }

    fn load(&mut self, gl: &glow::Context, picture: &Picture) {
        // SAFETY: as above; both pictures are width x height x 4 bytes.
        unsafe {
            for (texture, pixels) in [(self.clear, &picture.clear), (self.soft, &picture.soft)] {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                let (w, h) = (picture.width as i32, picture.height as i32);
                let data = glow::PixelUnpackData::Slice(Some(pixels));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, data);
                // The rim squeezes many of its pixels into one.
                gl.generate_mipmap(glow::TEXTURE_2D);
                for (name, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
                }
            }
        }
        self.ready = true;
    }
}

fn draw(gl: &glow::Context, v: &Values) {
    let mut card = CARD.lock().unwrap();
    if card.is_none() && !FAILED.load(Relaxed) {
        match Card::new(gl) {
            Ok(made) => *card = Some(made),
            Err(e) => {
                eprintln!("no glass: {e}");
                FAILED.store(true, Relaxed);
            }
        }
    }
    let Some(card) = card.as_mut() else { return };
    if let Some(picture) = SHELF.lock().unwrap().fresh.take() {
        card.load(gl, &picture);
    }
    if !card.ready {
        // Black until the first picture is there, a moment after the start.
        card.load(gl, &Picture { width: 1, height: 1, clear: vec![12, 12, 16, 255], soft: vec![20, 20, 26, 255], at: None });
    }
    // SAFETY: as above. egui sets its own state again after a callback.
    unsafe {
        gl.use_program(Some(card.program));
        gl.bind_vertex_array(Some(card.corners));
        for (unit, texture) in [(glow::TEXTURE1, card.soft), (glow::TEXTURE0, card.clear)] {
            gl.active_texture(unit);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        }
        let at = |name: &str| gl.get_uniform_location(card.program, name);
        gl.uniform_1_i32(at("clear_picture").as_ref(), 0);
        gl.uniform_1_i32(at("soft_picture").as_ref(), 1);
        gl.uniform_2_f32_slice(at("size").as_ref(), &v.size);
        gl.uniform_2_f32_slice(at("glow_at").as_ref(), &v.glow_at);
        for (name, value) in [("picture", v.picture), ("fill", v.fill), ("wash", v.wash), ("glow", v.glow), ("one", v.one), ("two", v.two)] {
            gl.uniform_4_f32_slice(at(name).as_ref(), &value);
        }
        for (name, value) in
            [("radius", v.radius), ("bevel", v.bevel), ("bend", v.bend), ("split", v.split), ("soft", v.soft), ("shine", v.shine), ("line", v.line)]
        {
            gl.uniform_1_f32(at(name).as_ref(), value);
        }
        gl.enable(glow::BLEND);
        gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        gl.bind_vertex_array(None);
    }
}

/// Gives back what the graphics card holds.
pub fn close(gl: &glow::Context) {
    if let Some(card) = CARD.lock().unwrap().take() {
        // SAFETY: as above.
        unsafe {
            gl.delete_program(card.program);
            gl.delete_vertex_array(card.corners);
            gl.delete_texture(card.clear);
            gl.delete_texture(card.soft);
        }
    }
}
