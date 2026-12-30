//! The slab of glass on the page "my Music", with the note or a cover inside. It sways, and turns once around to show
//! something else, as in the video of 2002. The communities of "my Fluxer" are such slabs too.

use crate::picture::{self, Picture};
use rust_glass::wgpu::{self, util::DeviceExt};
use rust_glass::{Color, Context, ImageId, Rect, Ui, Vec2, rect, vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

/// Where the target is from the place of the slab, and its size. The shader knows the same size.
const FROM: Vec2 = vec2(-28.0, -3.0);
pub const SIZE: f32 = 228.0;
/// Seconds of one turn, and of one sway.
const TURN: f32 = 0.95;
const SWAY: f32 = 8.0;
const BARS: usize = 18;

struct Gear {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    look: wgpu::Buffer,
    sampler: wgpu::Sampler,
    parts: wgpu::TextureView,
}

#[derive(Default)]
pub struct Cube {
    gear: Option<Rc<Gear>>,
    coming: Option<mpsc::Receiver<Gear>>,
    target: Option<wgpu::Texture>,
    shown: Option<ImageId>,
    /// What is inside, and what will be once the slab is seen from the side. `None` is the note.
    now: Option<wgpu::TextureView>,
    next: Option<Option<wgpu::TextureView>>,
    /// When the last turn began, and how far it goes.
    turn: Option<(f64, f32)>,
    /// The seconds it has swayed, which it does while the window is in use, and when it was drawn last.
    swayed: f32,
    drawn: f64,
    /// When it was first seen.
    since: Option<f64>,
    pub still: bool,
    /// Another window is in use, so this one rests.
    pub away: bool,
    /// What is inside in place of the note, and no bars.
    parts: Option<wgpu::TextureView>,
    pub quiet: bool,
    /// How far it faces the user, from 0 to 1.
    pub face: f32,
    /// What it was drawn with last.
    last: Vec<f32>,
}

fn view(device: &wgpu::Device, queue: &wgpu::Queue, p: &Picture) -> wgpu::TextureView {
    let size = wgpu::Extent3d { width: p.width, height: p.height, depth_or_array_layers: 1 };
    let usage = wgpu::TextureUsages::TEXTURE_BINDING;
    let desc = wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage,
        view_formats: &[],
    };
    device.create_texture_with_data(queue, &desc, Default::default(), &p.rgba).create_view(&Default::default())
}

/// For a shader that fills a texture.
pub fn pipeline(device: &wgpu::Device, shader: wgpu::ShaderModuleDescriptor) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(shader);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState { module: &shader, entry_point: None, compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// Something to draw on, and to show.
pub fn canvas(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Fills the texture, and shows it in place of the picture `shown`.
pub fn paint(ctx: &mut Context, queue: (&wgpu::Device, &wgpu::Queue), pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, target: &wgpu::Texture, shown: &mut Option<ImageId>) -> ImageId {
    let mut work = queue.0.create_command_encoder(&Default::default());
    {
        let to = target.create_view(&Default::default());
        let mut pass = work.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &to,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.1.submit([work.finish()]);
    // The library shows a texture anew only under another id.
    let new = ctx.add_texture(target.clone());
    if let Some(old) = shown.replace(new) {
        ctx.remove_image(old);
    }
    new
}

fn gear(device: wgpu::Device, queue: wgpu::Queue) -> Option<Gear> {
    let parts = picture::from_png(include_bytes!("../assets/files-cube.png")).ok()?;
    let pipeline = pipeline(&device, wgpu::include_wgsl!("cube.wgsl"));
    Some(Gear {
        look: device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
        sampler: device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        }),
        parts: view(&device, &queue, &parts),
        pipeline,
        device,
        queue,
    })
}

/// How far a turn is, from 0 to 1, after this part of its time. It starts at once and settles slowly.
fn settle(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powf(2.4)
}

/// An angle within a quarter turn that looks the same, for both faces show the same.
fn front(turn: f32) -> f32 {
    turn - (turn / PI).round() * PI
}

/// How high the bars are. They jump eight times a second and are higher at the sides.
fn bars(time: f32) -> [f32; BARS] {
    let beat = (time * 8.0) as u32;
    std::array::from_fn(|i| {
        let mut x = (beat.wrapping_mul(0x9E37_79B9)) ^ (i as u32 / 2).wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
        x ^= x >> 13;
        let side = (i as f32 / (BARS - 1) as f32 * 2.0 - 1.0).abs();
        (1.0 + (x % 100) as f32 / 100.0 * (2.5 + 3.5 * side)).floor()
    })
}

impl Cube {
    /// A slab with something else than the note: its left half is the back, its right half what stands before that.
    pub fn with(ctx: &Context, parts: &Picture, swayed: f32) -> Cube {
        let parts = ctx.gpu().map(|(device, queue)| view(device, queue, parts));
        Cube { parts, swayed, quiet: true, ..Cube::default() }
    }

    /// Uses the shader of another slab, so that it is made only once.
    pub fn share(&mut self, other: &Cube) {
        self.gear.clone_from(&other.gear);
    }

    /// Turns once around.
    pub fn spin(&mut self, time: f64) {
        if self.since.is_some() && !self.still {
            self.turn = Some((time, self.left(time) + TAU));
        }
    }

    /// The picture that was drawn last.
    pub fn shown(&self) -> Option<ImageId> {
        self.shown
    }

    /// Turns around and has this cover then, or the note.
    pub fn show(&mut self, ctx: &Context, cover: Option<&Picture>) {
        let Some((device, queue)) = ctx.gpu() else { return };
        self.last.clear();
        let new = cover.filter(|c| c.width.min(c.height) > 0).map(|c| view(device, queue, &c.square(256)));
        if self.since.is_none() || self.still {
            (self.now, self.next) = (new, None);
            return;
        }
        // A turn that has not come to the change yet gets the newer cover. Any other one goes on for one turn more.
        if self.next.is_none() {
            let left = self.left(ctx.time);
            self.turn = Some((ctx.time, left + TAU));
        }
        self.next = Some(new);
    }

    /// How much of the turn is left.
    fn left(&self, time: f64) -> f32 {
        self.turn.map_or(0.0, |(at, far)| far * (1.0 - settle((time - at) as f32 / TURN)))
    }

    /// Seconds since the slab was first seen, with which the rest of the banner comes.
    pub fn age(&self, time: f64) -> f32 {
        if self.still { 100.0 } else { self.since.map_or(0.0, |s| (time - s) as f32) }
    }

    /// Draws the slab, which is about 116 points wide, near the middle of the upper left of `at`.
    pub fn draw(&mut self, ui: &mut Ui, at: Vec2) {
        let Some(image) = self.render(ui, 1.0) else { return };
        let o = at + FROM;
        let whole = Rect { min: vec2(0.0, 0.0), max: vec2(1.0, 1.0) };
        let level = (self.age(ui.ctx.time) / 0.2).min(1.0);
        ui.painter().image(rect(o.x, o.y, SIZE, SIZE), 0.0, image, whole, Color::white(level));
    }

    /// Whether it can be drawn. Until then, this gets it ready.
    pub fn ready(&mut self, ui: &mut Ui) -> bool {
        if self.gear.is_none() {
            // Making the shader takes a while, so the page does not wait for it.
            let Some((device, queue)) = ui.ctx.gpu().cloned() else { return false };
            let waker = ui.ctx.waker();
            let coming = self.coming.get_or_insert_with(|| {
                let (to, coming) = mpsc::channel();
                std::thread::spawn(move || {
                    if let Some(g) = gear(device, queue) {
                        let _ = to.send(g);
                    }
                    if let Some(w) = waker {
                        w.wake();
                    }
                });
                coming
            });
            self.gear = coming.try_recv().ok().map(Rc::new);
        }
        self.gear.is_some()
    }

    /// The slab as it is now, `zoom` times as large as on the page.
    pub fn render(&mut self, ui: &mut Ui, zoom: f32) -> Option<ImageId> {
        let time = ui.ctx.time;
        if !self.ready(ui) {
            return None;
        }
        if self.since.is_none() {
            self.since = Some(time);
            self.turn = Some((time, 1.5 * TAU / 2.0));
        }
        let age = self.age(time);
        let left = if self.still { 0.0 } else { self.left(time) };
        let moves = !self.still && (!self.away || left > 0.01 || age < 3.0);
        if moves {
            self.swayed += ((time - self.drawn) as f32).clamp(0.0, 0.1);
        }
        self.drawn = time;
        let sway = if self.still { 0.35 } else { 0.36 + 0.31 * (self.swayed * TAU / SWAY).cos() };
        let far = self.turn.map_or(0.0, |t| t.1);
        if self.next.is_some() && (sway - left + FRAC_PI_2).div_euclid(PI) > (sway - far + FRAC_PI_2).div_euclid(PI) {
            self.now = self.next.take().flatten();
            self.last.clear();
        }
        let turn = front(sway * (1.0 - self.face) - left);

        let g = self.gear.as_ref()?;
        let pixels = (SIZE * zoom * ui.ctx.pixels_per_point).round().max(1.0) as u32;
        let mut look = vec![pixels as f32, turn, self.now.is_some() as u32 as f32, -0.36 + 1.45 * turn];
        look.extend(if self.quiet { [0.0; BARS] } else { bars(self.swayed) });
        look.resize(24, 0.0);
        if self.shown.is_some() && self.last == look {
            return self.shown;
        }
        g.queue.write_buffer(&g.look, 0, &look.iter().flat_map(|v| v.to_ne_bytes()).collect::<Vec<_>>());
        if self.target.as_ref().is_none_or(|t| t.width() != pixels) {
            self.target = Some(canvas(&g.device, pixels, pixels));
        }
        let target = self.target.as_ref()?;
        let parts = self.parts.as_ref().unwrap_or(&g.parts);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &g.pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, g.look.as_entire_binding()),
                entry(1, wgpu::BindingResource::Sampler(&g.sampler)),
                entry(2, wgpu::BindingResource::TextureView(parts)),
                entry(3, wgpu::BindingResource::TextureView(self.now.as_ref().unwrap_or(parts))),
            ],
        });
        let image = paint(ui.ctx, (&g.device, &g.queue), &g.pipeline, &group, target, &mut self.shown);
        self.last = look;
        if left > 0.01 || age < 3.0 {
            ui.ctx.request_repaint();
        } else if moves {
            ui.ctx.request_repaint_after(Duration::from_millis(33));
        }
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns() {
        assert_eq!((settle(0.0), settle(1.0), settle(9.0)), (0.0, 1.0, 1.0));
        for turn in [-7.0, -1.6, 0.0, 0.4, 1.5, 1.7, 20.0] {
            assert!(front(turn).abs() <= FRAC_PI_2 + 0.001);
            assert!((front(turn).tan() - turn.tan()).abs() < 0.01 * turn.tan().abs().max(1.0));
        }
        for t in 0..200 {
            assert!(bars(t as f32 * 0.13).iter().all(|b| (1.0..8.0).contains(b)));
        }
    }
}
