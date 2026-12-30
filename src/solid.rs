//! The visualizer's 3D styles: solid bars on a polished floor, drawn back to front as shaded faces
//! with their reflections underneath. Everything is projected here and drawn as one flat mesh.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2};

use crate::spectrum::{Analyzer, ROWS};
use crate::visual::Paint;

/// How strong a reflection is where it meets the floor, and how far down it lasts.
const SHINE: f32 = 0.42;
const SUNK: f32 = 0.75;

type Point = [f32; 3];

/// A camera above the front of the scene, looking down at it, fitted to a rectangle.
struct Camera {
    eye: Point,
    pitch: f32,
    scale: f32,
    offset: Vec2,
}

impl Camera {
    /// Fits the scene between `low` and `high` into `rect`, then leans the eye sideways by `lean`.
    fn new(rect: Rect, eye: Point, pitch: f32, low: Point, high: Point, lean: f32) -> Self {
        let mut camera = Self { eye, pitch, scale: 1.0, offset: Vec2::ZERO };
        let mut seen = Rect::NOTHING;
        for i in 0..8 {
            let pick = |axis: usize| if i >> axis & 1 == 0 { low[axis] } else { high[axis] };
            seen.extend_with(camera.see([pick(0), pick(1), pick(2)]));
        }
        camera.scale = (rect.width() / seen.width()).min(rect.height() / seen.height());
        camera.offset = rect.center() - seen.center() * camera.scale;
        // Leaning turns the view around the scene's middle, which stays where it was.
        let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
        let before = camera.see(middle);
        camera.eye[0] += lean;
        camera.offset.x += before.x - camera.see(middle).x;
        camera
    }

    fn depth(&self, [_, y, z]: Point) -> f32 {
        ((z - self.eye[2]) * self.pitch.cos() - (y - self.eye[1]) * self.pitch.sin()).max(0.05)
    }

    fn see(&self, point: Point) -> Pos2 {
        let (x, y, z) = (point[0] - self.eye[0], point[1] - self.eye[1], point[2] - self.eye[2]);
        let up = y * self.pitch.cos() + z * self.pitch.sin();
        let depth = self.depth(point);
        pos2(x / depth * self.scale, -up / depth * self.scale) + self.offset
    }
}

/// One solid bar standing on the floor.
struct Block {
    x: f32,
    z: f32,
    /// Half its width and half its depth.
    size: [f32; 2],
    turn: f32,
    height: f32,
    top: Color32,
    base: Color32,
}

impl Block {
    fn draw(&self, mesh: &mut Mesh, camera: &Camera, reflected: bool) {
        let (sin, cos) = self.turn.sin_cos();
        let corner = |i: usize, y: f32| {
            let [w, d] = self.size;
            let (a, b) = [(-w, -d), (w, -d), (w, d), (-w, d)][i % 4];
            camera.see([self.x + a * cos - b * sin, if reflected { -y } else { y }, self.z + a * sin + b * cos])
        };
        // A reflection fades with distance below the floor and stops there.
        let height = if reflected { self.height.min(SUNK) } else { self.height };
        let shown = |color: Color32, y: f32| if reflected { color.gamma_multiply(SHINE * (1.0 - y / SUNK).max(0.0).powi(2)) } else { color };
        let tip = self.base.lerp_to_gamma(self.top, (height / self.height.max(1e-3)).min(1.0));
        for side in 0..4 {
            let quad = [corner(side, height), corner(side + 1, height), corner(side, 0.0), corner(side + 1, 0.0)];
            // Only the faces turned toward the eye; a mirrored one winds the other way.
            let (a, b) = (quad[1] - quad[0], quad[2] - quad[0]);
            if (a.x * b.y - a.y * b.x > 0.0) == reflected {
                continue;
            }
            // Light comes from the front and a little to the left.
            let angle = self.turn + side as f32 * std::f32::consts::FRAC_PI_2;
            let light = (0.62 + 0.38 * (angle + 0.45).cos()).clamp(0.3, 1.0);
            let shade = |c: Color32| Color32::BLACK.lerp_to_gamma(c, light);
            // Two steps, so the fade of a reflection curves rather than running straight.
            let middle = [quad[0].lerp(quad[2], 0.5), quad[1].lerp(quad[3], 0.5)];
            let half = shown(shade(self.base.lerp_to_gamma(tip, 0.5)), height * 0.5);
            let (high, low) = (shown(shade(tip), height), shown(shade(self.base), 0.0));
            four(mesh, [quad[0], quad[1], middle[0], middle[1]], high, half);
            four(mesh, [middle[0], middle[1], quad[2], quad[3]], half, low);
        }
        if !reflected {
            let lid = self.top.lerp_to_gamma(Color32::WHITE, 0.4);
            four(mesh, [corner(3, height), corner(2, height), corner(0, height), corner(1, height)], lid, lid);
        }
    }
}

/// A four-cornered face (top left, top right, bottom left, bottom right).
fn four(mesh: &mut Mesh, [a, b, c, d]: [Pos2; 4], top: Color32, bottom: Color32) {
    let at = mesh.vertices.len() as u32;
    for (point, color) in [(a, top), (b, top), (c, bottom), (d, bottom)] {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(at, at + 1, at + 2);
    mesh.add_triangle(at + 1, at + 2, at + 3);
}

/// Draws the blocks furthest first: every reflection, then every bar over them.
fn scene(painter: &Painter, camera: &Camera, mut blocks: Vec<Block>) {
    let depth = |b: &Block| camera.depth([b.x, 0.0, b.z]) + (b.x - camera.eye[0]).abs() * 0.01;
    blocks.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
    let mut mesh = Mesh::default();
    for reflected in [true, false] {
        blocks.iter().for_each(|block| block.draw(&mut mesh, camera, reflected));
    }
    painter.add(mesh);
}

/// The loudest of each run of bars, so there are at most `most` of them.
pub fn gather(levels: impl ExactSizeIterator<Item = f32>, most: usize) -> Vec<f32> {
    let run = levels.len().div_ceil(most.max(1)).max(1);
    let mut out = vec![0.0f32; levels.len().div_ceil(run)];
    levels.enumerate().for_each(|(i, level)| out[i / run] = out[i / run].max(level));
    out
}

fn block(paint: Paint, along: f32, level: f32, x: f32, z: f32, size: [f32; 2], turn: f32) -> Block {
    let base = Color32::BLACK.lerp_to_gamma(paint.at(along, 0.0), 0.5);
    Block { x, z, size, turn, height: 0.02 + level, top: paint.at(along, level), base }
}

/// A row of solid bars, the view drifting slowly from side to side.
pub fn stage(painter: &Painter, rect: Rect, a: &Analyzer, paint: Paint) {
    let levels = gather(a.bars.iter().map(|b| b.level), 48);
    let half = (rect.width() / rect.height().max(1.0) * 0.72).max(0.8);
    let eye = [0.0, 1.0 + half * 0.35, -half * 1.5 - 1.2];
    let camera = Camera::new(rect, eye, 0.24, [-half * 1.04, -0.5, 0.0], [half * 1.04, 1.0, 0.0], (a.spin * 0.35).sin() * half * 0.3);
    let step = 2.0 * half / levels.len() as f32;
    let count = levels.len() as f32;
    let blocks = levels.iter().enumerate().map(|(i, level)| {
        let x = -half + step * (i as f32 + 0.5);
        block(paint, (i as f32 + 0.5) / count, *level, x, 0.0, [step * 0.34, step * 0.34], 0.0)
    });
    scene(painter, &camera, blocks.collect());
}

/// The last moments of the music as rows of towers, rolling away into the distance.
pub fn skyline(painter: &Painter, rect: Rect, a: &Analyzer, paint: Paint) {
    let half = (rect.width() / rect.height().max(1.0) * 0.62).max(0.8);
    let gap = half * 0.16;
    let far = gap * ROWS as f32;
    let eye = [0.0, 1.2 + half * 0.25, -half * 1.1 - 1.0];
    let camera = Camera::new(rect, eye, 0.26, [-half * 1.06, -0.35, 0.0], [half * 1.06, 0.8, far], (a.spin * 0.25).sin() * half * 0.25);
    let mut blocks = Vec::new();
    for (row, levels) in a.history.iter().enumerate() {
        let age = (row as f32 + a.roll) / ROWS as f32;
        let step = 2.0 * half / levels.len().max(1) as f32;
        // Rows dim into the distance, and the newest rises out of the floor as it arrives.
        let dim = Paint { opacity: paint.opacity * (1.0 - age).clamp(0.0, 1.0).powf(0.8), ..paint };
        let rise = if row == 0 { a.roll } else { 1.0 };
        blocks.extend(levels.iter().enumerate().map(|(i, level)| {
            let x = -half + step * (i as f32 + 0.5);
            block(dim, (i as f32 + 0.5) / levels.len() as f32, level * rise * 0.8, x, far * age, [step * 0.36, gap * 0.3], 0.0)
        }));
    }
    scene(painter, &camera, blocks);
}

/// The bars in a turning ring, bass meeting bass at the front and back.
pub fn ring(painter: &Painter, rect: Rect, a: &Analyzer, paint: Paint) {
    let levels = gather(a.bars.iter().map(|b| b.level), 32);
    let radius = (rect.width() / rect.height().max(1.0) * 0.55).clamp(1.0, 1.7);
    let eye = [0.0, 1.9, -radius * 2.0 - 2.0];
    let camera = Camera::new(rect, eye, 0.36, [-radius, -0.5, -radius], [radius, 0.9, radius], 0.0);
    // Once up the scale and once back down, so the ring has no seam.
    let around: Vec<(f32, f32)> = {
        let count = levels.len() as f32;
        let up = levels.iter().enumerate().map(|(i, l)| ((i as f32 + 0.5) / count, *l));
        up.clone().chain(up.rev()).collect()
    };
    let step = std::f32::consts::TAU / around.len() as f32;
    let wide = radius * step * 0.34;
    let blocks = around.iter().enumerate().map(|(i, (along, level))| {
        let angle = step * i as f32 + a.spin * 0.3;
        block(paint, *along, *level * 0.9, radius * angle.sin(), -radius * angle.cos(), [wide, wide], angle)
    });
    scene(painter, &camera, blocks.collect());
}
