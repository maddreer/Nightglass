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
    veiled: bool,
}

static SHELF: LazyLock<Mutex<Shelf>> = LazyLock::new(Default::default);
static CARD: Mutex<Option<Card>> = Mutex::new(None);
/// This graphics card can't: the panes are plain then.
static FAILED: AtomicBool = AtomicBool::new(false);

pub fn show(picture: Picture) {
    let mut shelf = SHELF.lock().unwrap();
    shelf.at = picture.at;
    shelf.veiled = picture.veiled;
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
        Part::Ground => (Color32::BLACK, if solid { 0.30 } else { 0.10 }),
        Part::Page if s.frame => (c.window, if solid { 0.55 } else { 0.06 }),
        Part::Page => (c.window, if solid { 1.0 } else { 0.08 }),
        Part::Player if s.look == crate::skin::Look::Cards => (c.panel.lerp_to_gamma(c.accent, 0.09), if solid { 1.0 } else { 0.12 }),
        Part::Player | Part::Title => (c.panel, if solid { 1.0 } else { 0.14 }),
        _ => (c.panel, if solid { 1.0 } else { 0.08 }),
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
    let (at, size, veiled) = {
        let shelf = SHELF.lock().unwrap();
        (shelf.at, shelf.size, shelf.veiled)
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
        Rim::Line => (with(c.text, 0.13), with(c.text, 0.09)),
        Rim::Lit => (with(c.accent.lerp_to_gamma(Color32::WHITE, 0.45), 0.34), with(c.accent.lerp_to_gamma(Color32::WHITE, 0.45), 0.20)),
        Rim::Soft => (with(c.accent, 0.28), with(c.accent, 0.28)),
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
        bevel: s.glass.bevel * ppp,
        depth: if part == Part::Ground { 0.0 } else { s.glass.depth * ppp },
        power: s.glass.power,
        split: s.glass.split,
        dome: if part == Part::Ground { 0.0 } else { s.glass.dome },
        soft: if part == Part::Ground { 0.0 } else { 1.0 },
        veil: with(c.panel, if veiled || part == Part::Ground { 0.0 } else { s.glass.tint }),
        // Nothing holds back the light between the panes.
        hold: [if part == Part::Ground { 0.0 } else { 1.0 }, s.glass.adapt],
        fill: with(fill, much),
        wash,
        glow: glow.map_or([0.0; 4], |g| with(g.color, 0.55)),
        glow_at: glow.map_or([0.0, 1.0], |g| [-g.scrolled * ppp, 460.0 * ppp]),
        one,
        two,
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
    depth: f32,
    power: f32,
    split: f32,
    dome: f32,
    soft: f32,
    veil: [f32; 4],
    hold: [f32; 2],
    fill: [f32; 4],
    wash: [f32; 4],
    glow: [f32; 4],
    glow_at: [f32; 2],
    one: [f32; 4],
    two: [f32; 4],
    line: f32,
}

struct Card {
    program: glow::Program,
    corners: glow::VertexArray,
    clear: glow::Texture,
    soft: glow::Texture,
    ready: bool,
    /// What blurs a picture over here: its program, a texture for the way across, and what it draws to.
    blur: glow::Program,
    across: glow::Texture,
    canvas: glow::Framebuffer,
    /// The size and kind of the pictures the textures were made for.
    made: (i32, i32, bool),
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
uniform float radius, bevel, depth, power, split, dome, soft, line;
uniform vec2 hold;
uniform vec4 veil, fill, wash, glow, one, two;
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

    // Cut through, the rim is a quarter of a circle: level where it meets the middle, upright at the
    // end. The steeper it stands, the further away it shows what is behind, up to the glass's depth.
    vec2 from_middle = at - size * 0.5;
    float room = min(size.x, size.y) * 0.5;
    float wide = max(min(bevel, room), 1.0);
    float rise = clamp(1.0 - max(deep, 0.0) / wide, 0.0, 1.0);
    float incline = rise / sqrt(max(1.0 - rise * rise, 1e-5));
    float thrown = min(incline * power, 1.0) * rise * rise * depth * wide / bevel;
    // Away from the middle. Across a corner the direction turns gradually, as on a cushion.
    vec2 across = from_middle / (size * 0.5);
    vec2 way = across * across * across / size;
    way /= max(length(way), 1e-7);
    // The middle lies a little closer to the eye.
    vec2 spot = at + way * thrown - from_middle * dome;

    vec3 c;
    if (split > 0.0 && thrown > 0.5) {
        c = vec3(behind(spot - way * thrown * split).r, behind(spot).g, behind(spot + way * thrown * split).b);
    } else {
        c = behind(spot);
    }

    // Light text lies on it: what is very bright is held back, less so at the rim, and keeps its hue.
    const vec3 EYE = vec3(0.2126, 0.7152, 0.0722);
    float bright = max(dot(c, EYE), 0.8 * max(c.r, max(c.g, c.b)));
    float held = bright > 0.22 ? 0.22 + 0.27 * (1.0 - exp((0.22 - bright) / 0.27)) : bright;
    held = mix(held, bright, 0.45 * rise * rise);
    c *= mix(1.0, held / max(bright, 1e-4), hold.x);
    // The glass's own colour, and more of it over what differs a lot from it.
    float apart = clamp(abs(dot(c, EYE) - dot(veil.rgb, EYE)) * 2.0 - 0.35, 0.0, 1.0);
    c = mix(c, veil.rgb, min(veil.a * (1.0 + hold.y * apart), max(veil.a, 0.76)));
    c = mix(c, fill.rgb, fill.a);
    float down = clamp((at.y - glow_at.x) / glow_at.y, 0.0, 1.0);
    c = mix(c, glow.rgb, glow.a * (1.0 - down) * step(glow_at.x, at.y));
    c = mix(c, wash.rgb, wash.a);

    float edge = 1.0 - smoothstep(line * 0.6, line * 1.5, abs(deep - line * 0.6));
    float along = clamp((place.x + place.y) * 0.5, 0.0, 1.0);
    vec4 rim = mix(one, two, smoothstep(0.1, 0.9, along));
    c = mix(c, rim.rgb, rim.a * edge);
    // Neon also glows a little inwards.
    c += rim.rgb * 0.10 * step(0.9, rim.a) * exp(-max(deep, 0.0) / (line * 5.0));
    color = vec4(clamp(c, 0.0, 1.0) * seen, seen);
}";

/// One way of a round blur: the means of pairs of pixels, weighed by how far off they are.
const BLUR: &str = "
precision highp float;
out vec4 color;
uniform sampler2D source;
uniform vec2 pixel, way;
uniform float sigma;
void main() {
    vec2 at = gl_FragCoord.xy * pixel;
    vec3 sum = texture(source, at).rgb;
    float all = 1.0;
    for (float i = 1.0; i < min(3.0 * sigma + 1.0, 60.0); i += 2.0) {
        float a = exp(-0.5 * i * i / (sigma * sigma));
        float b = exp(-0.5 * (i + 1.0) * (i + 1.0) / (sigma * sigma));
        vec2 off = way * pixel * (i + b / (a + b));
        sum += (texture(source, at + off).rgb + texture(source, at - off).rgb) * (a + b);
        all += 2.0 * (a + b);
    }
    color = vec4(sum / all, 1.0);
}";

impl Card {
    fn new(gl: &glow::Context) -> Result<Self, String> {
        let version = egui_glow::ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return Err("too old a graphics driver".into());
        }
        // SAFETY: OpenGL calls on the context that egui draws with, on its thread.
        let program = |fragment: &str| unsafe {
            let program = gl.create_program()?;
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, fragment)] {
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
            if gl.get_program_link_status(program) { Ok(program) } else { Err(gl.get_program_info_log(program)) }
        };
        let (glass, blur) = (program(FRAGMENT)?, program(BLUR)?);
        // SAFETY: as above.
        unsafe {
            Ok(Self {
                program: glass,
                corners: gl.create_vertex_array()?,
                clear: gl.create_texture()?,
                soft: gl.create_texture()?,
                ready: false,
                blur,
                across: gl.create_texture()?,
                canvas: gl.create_framebuffer()?,
                made: (0, 0, false),
            })
        }
    }

    fn load(&mut self, gl: &glow::Context, picture: &Picture) {
        let (w, h) = (picture.width as i32, picture.height as i32);
        let blur = picture.soft.is_empty();
        // Of the same size as the last one, it goes where that was: moving pictures are quick then.
        let same = self.made == (w, h, blur);
        self.made = (w, h, blur);
        let layout = if picture.bgra { glow::BGRA } else { glow::RGBA };
        // SAFETY: as above; each picture that is there is width x height x 4 bytes.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            for (texture, pixels) in [(self.across, None), (self.soft, Some(&picture.soft).filter(|_| !blur)), (self.clear, Some(&picture.clear))] {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                let data = glow::PixelUnpackData::Slice(pixels.map(Vec::as_slice));
                if same {
                    if pixels.is_some() {
                        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w, h, layout, glow::UNSIGNED_BYTE, data);
                    }
                } else {
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, layout, glow::UNSIGNED_BYTE, data);
                    let small = if texture == self.across { glow::LINEAR } else { glow::LINEAR_MIPMAP_LINEAR };
                    for (name, value) in [
                        (glow::TEXTURE_MIN_FILTER, small),
                        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                    ] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
                    }
                }
                // The rim squeezes many of its pixels into one.
                if pixels.is_some() {
                    gl.generate_mipmap(glow::TEXTURE_2D);
                }
            }
            if blur {
                self.soften(gl, w, h, picture.sigma.max(0.1));
            }
        }
        self.ready = true;
    }

    /// Blurs `clear` into `soft`, first across and then down.
    unsafe fn soften(&self, gl: &glow::Context, w: i32, h: i32, sigma: f32) {
        // SAFETY: as above. What egui had set for its drawing is put back.
        unsafe {
            let before = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            let mut view = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut view);
            let cut = gl.is_enabled(glow::SCISSOR_TEST);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            // Plain numbers in and out, as the picture came.
            let srgb = gl.is_enabled(glow::FRAMEBUFFER_SRGB);
            if srgb {
                gl.disable(glow::FRAMEBUFFER_SRGB);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.canvas));
            gl.viewport(0, 0, w, h);
            gl.use_program(Some(self.blur));
            gl.bind_vertex_array(Some(self.corners));
            gl.active_texture(glow::TEXTURE0);
            let at = |name: &str| gl.get_uniform_location(self.blur, name);
            gl.uniform_1_i32(at("source").as_ref(), 0);
            gl.uniform_2_f32(at("pixel").as_ref(), 1.0 / w as f32, 1.0 / h as f32);
            gl.uniform_1_f32(at("sigma").as_ref(), sigma);
            for (from, to, x, y) in [(self.clear, self.across, 1.0, 0.0), (self.across, self.soft, 0.0, 1.0)] {
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(to), 0);
                gl.bind_texture(glow::TEXTURE_2D, Some(from));
                gl.uniform_2_f32(at("way").as_ref(), x, y);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, before);
            gl.viewport(view[0], view[1], view[2], view[3]);
            if cut {
                gl.enable(glow::SCISSOR_TEST);
            }
            if srgb {
                gl.enable(glow::FRAMEBUFFER_SRGB);
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(self.soft));
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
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
        card.load(
            gl,
            &Picture { width: 1, height: 1, clear: vec![12, 12, 16, 255], soft: vec![20, 20, 26, 255], sigma: 0.0, bgra: false, at: None, veiled: false },
        );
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
        gl.uniform_2_f32_slice(at("hold").as_ref(), &v.hold);
        for (name, value) in [("picture", v.picture), ("veil", v.veil), ("fill", v.fill), ("wash", v.wash), ("glow", v.glow), ("one", v.one), ("two", v.two)] {
            gl.uniform_4_f32_slice(at(name).as_ref(), &value);
        }
        for (name, value) in [
            ("radius", v.radius),
            ("bevel", v.bevel),
            ("depth", v.depth),
            ("power", v.power),
            ("split", v.split),
            ("dome", v.dome),
            ("soft", v.soft),
            ("line", v.line),
        ] {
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
            gl.delete_program(card.blur);
            gl.delete_texture(card.across);
            gl.delete_framebuffer(card.canvas);
        }
    }
}
