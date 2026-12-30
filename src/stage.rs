//! How windows come and go, as in the videos of 2002: a new one swings in from the left, and a minimized one is drawn
//! into its button in the taskbar. A window can't show anything outside of itself, so for that time it is empty, and
//! a see-through window as large as the screen shows its picture.

use std::cell::RefCell;
use std::time::Instant;

use rust_glass::wgpu;
use rust_glass::{Context, Gpu, Stage, Step, Vec2, vec2};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// Moments of one frame that are laid over each other, which blurs what is fast.
const MOMENTS: usize = 12;
const BYTES: usize = 16 + 16 * 48;

/// Where a window is, in pixels of the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl From<RECT> for Place {
    fn from(r: RECT) -> Self {
        Place { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move {
    Open,
    Close,
    /// Out of the sidebar, a little too far, and back into it.
    Fly,
    Leave,
    /// Into this button, and out of it.
    Sink(Place),
    Rise(Place),
    /// From another place and size.
    Grow(Place),
}

/// What happens to the window after it.
#[derive(Clone, Copy, PartialEq)]
pub enum Then {
    Stay,
    Minimize,
    Hide,
    Close,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Move {
    fn seconds(self) -> f32 {
        match self {
            Move::Open => 0.5,
            Move::Close => 0.2,
            Move::Fly => 0.35,
            Move::Leave => 0.16,
            Move::Sink(_) => 0.3,
            Move::Rise(_) => 0.4,
            Move::Grow(_) => 0.22,
        }
    }

    /// The corners after this part of the time, from the upper left one around to the lower left one, and the opacity.
    pub fn corners(self, r: Place, t: f32) -> ([Vec2; 4], f32) {
        let t = t.clamp(0.0, 1.0);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        // Turned like a door, with the right side in front, smaller, and further to the left.
        let turned = |far: f32, small: f32| {
            let (sin, cos) = (1.1 * far).sin_cos();
            let size = 1.0 - small * far;
            let middle = vec2((r.left + r.right) / 2.0 - 0.3 * w * far, (r.top + r.bottom) / 2.0 + 0.06 * h * far);
            [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y): (f32, f32)| {
                let near = 1.7 / (1.7 - x * sin) * size;
                middle + vec2(x * w * cos, y * h) * near
            })
        };
        let quad = |top: (f32, f32, f32), low: (f32, f32, f32)| [vec2(top.0, top.2), vec2(top.1, top.2), vec2(low.1, low.2), vec2(low.0, low.2)];
        match self {
            Move::Open => (turned((1.0 - t).powi(4), 0.5), (t / 0.22).min(1.0)),
            Move::Close => (turned(0.75 * t * t, 0.4), 1.0 - t * t),
            Move::Fly | Move::Leave => {
                let (x, opacity) = if self == Move::Fly { ((1.0 - t).powi(2) * (1.0 - 3.2 * t), (t / 0.15).min(1.0)) } else { (t * t, 1.0 - t * t) };
                (quad((r.left + x * w, r.right + x * w, r.top), (r.left + x * w, r.right + x * w, r.bottom)), opacity)
            }
            Move::Rise(b) => Move::Sink(b).corners(r, 1.0 - t),
            Move::Sink(b) => {
                // It first goes up a little. The lower edge is the first to arrive.
                let ease = |t: f32| t * t * (2.0 * t - 1.0);
                let (top, low) = (ease(t), ease((t * 1.4).min(1.0)));
                let edge = |y: f32, e: f32| (mix(r.left, b.left, e), mix(r.right, b.right, e), mix(y, b.top, e));
                let (top, mut low) = (edge(r.top, top), edge(r.bottom, low));
                low.2 = low.2.max(top.2 + 1.0);
                (quad(top, low), ((1.0 - t) / 0.15).min(1.0))
            }
            Move::Grow(from) => {
                let e = 1.0 - (1.0 - t).powi(3);
                let at = |a: f32, b: f32| mix(a, b, e);
                let (left, right) = (at(from.left, r.left), at(from.right, r.right));
                (quad((left, right, at(from.top, r.top)), (left, right, at(from.bottom, r.bottom))), 1.0)
            }
        }
    }
}

/// The matrix, row by row, from the plane of these corners to a square from 0 to 1.
pub fn flatten([a, b, c, d]: [Vec2; 4]) -> [[f32; 3]; 3] {
    let (e, f) = ((b - c), (d - c));
    let g = a - b + c - d;
    let det = e.x * f.y - f.x * e.y;
    let (i, j) = ((g.x * f.y - f.x * g.y) / det, (e.x * g.y - g.x * e.y) / det);
    let m = [[b.x - a.x + i * b.x, d.x - a.x + j * d.x, a.x], [b.y - a.y + i * b.y, d.y - a.y + j * d.y, a.y], [i, j, 1.0]];
    let part = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let whole: f32 = (0..3).map(|c| m[0][c] * part(0, c)).sum();
    std::array::from_fn(|r| std::array::from_fn(|c| part(c, r) / whole))
}

/// Draws a picture as it moves.
pub struct Warp {
    pipeline: wgpu::RenderPipeline,
    look: wgpu::Buffer,
    sampler: wgpu::Sampler,
}

impl Warp {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("stage.wgsl"));
        Warp {
            pipeline: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("stage"),
                layout: None,
                vertex: wgpu::VertexState { module: &shader, entry_point: None, compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: None,
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            }),
            look: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    /// `seconds` after it began. `r` and `floor` are in pixels of the target.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &wgpu::Texture, target: &wgpu::TextureView, r: Place, floor: f32, how: (Move, f32), seconds: f32) {
        let mut look = vec![picture.width() as f32, picture.height() as f32, floor, MOMENTS as f32];
        for i in 0..MOMENTS {
            let earlier = i as f32 / MOMENTS as f32 / 75.0;
            let (corners, opacity) = how.0.corners(r, (seconds - earlier) / how.1);
            for (n, row) in flatten(corners).into_iter().enumerate() {
                look.extend(row);
                look.push(if n == 2 { opacity } else { 0.0 });
            }
        }
        look.resize(BYTES / 4, 0.0);
        queue.write_buffer(&self.look, 0, &look.iter().flat_map(|v| v.to_ne_bytes()).collect::<Vec<_>>());
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, self.look.as_entire_binding()),
                entry(1, wgpu::BindingResource::Sampler(&self.sampler)),
                entry(2, wgpu::BindingResource::TextureView(&picture.create_view(&Default::default()))),
            ],
        });
        let mut work = device.create_command_encoder(&Default::default());
        {
            let mut pass = work.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([work.finish()]);
    }
}

/// Turns off what Windows itself shows when a window comes, goes or changes its size.
pub fn alone(h: HWND) {
    let on = BOOL::from(true);
    // SAFETY: the setting is a BOOL that lives until the call returns.
    let _ = unsafe { DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const on).cast(), 4) };
}

/// The window as large as the screen. It ends after its surface.
struct Glass(HWND);

impl Drop for Glass {
    fn drop(&mut self) {
        // SAFETY: it was made on this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Scene {
    surface: wgpu::Surface<'static>,
    glass: Glass,
    screen: Place,
    shown: bool,
}

impl Drop for Scene {
    fn drop(&mut self) {
        // What the window itself shows now has to be on the screen before this goes.
        // SAFETY: plain calls.
        let _ = unsafe { DwmFlush().and_then(|()| DwmFlush()) };
    }
}

unsafe extern "system" fn glass_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this with the arguments that belong to the message.
    unsafe { DefWindowProcW(h, m, w, l) }
}

impl Scene {
    fn new(gpu: &Gpu, owner: HWND) -> Option<Scene> {
        // SAFETY: plain calls, with structures that know their size, and a class that is made once.
        let (glass, r) = unsafe {
            let class = w!("LongDays Stage");
            let module = GetModuleHandleW(PCWSTR::null()).ok()?.into();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(glass_proc), hInstance: module, lpszClassName: class, ..Default::default() });
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut m).ok().ok()?;
            let r = m.rcMonitor;
            // Clicks go through it.
            let above = WINDOW_EX_STYLE(GetWindowLongPtrW(owner, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST;
            let style = above | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let h = CreateWindowExW(style, class, w!(""), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(owner), None, Some(module), None).ok()?;
            let glass = Glass(h);
            SetLayeredWindowAttributes(h, Default::default(), 255, LWA_ALPHA).ok()?;
            (glass, r)
        };
        let handle = wgpu::rwh::Win32WindowHandle::new(std::num::NonZeroIsize::new(glass.0.0 as isize)?);
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(wgpu::rwh::WindowsDisplayHandle::new())),
            raw_window_handle: handle.into(),
        };
        // SAFETY: `glass` ends after the surface, for it comes later in the structure.
        let surface = unsafe { gpu.instance.create_surface_unsafe(target) }.ok()?;
        let mut config = surface.get_default_config(&gpu.adapter, (r.right - r.left) as u32, (r.bottom - r.top) as u32)?;
        config.format = wgpu::TextureFormat::Bgra8Unorm;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&gpu.device, &config);
        Some(Scene { surface, glass, screen: r.into(), shown: false })
    }
}

thread_local! {
    /// Made at its first use, for that takes a while.
    static WARP: RefCell<Option<Warp>> = const { RefCell::new(None) };
}

pub struct Show {
    owner: isize,
    how: (Move, f32),
    then: Then,
    /// Keeps it above the lower edge of the window, where the taskbar begins.
    behind_bar: bool,
    /// Seconds since it began, and when the last frame was.
    at: f32,
    last: Option<Instant>,
    /// Frames to leave out. The first ones of a new window take long.
    wait: u32,
    /// What gives the window its new size, once the picture of the old one covers it.
    change: Option<SHOW_WINDOW_CMD>,
    /// The size of that picture, and for how many frames to wait for another one.
    old: Option<(u32, u32, u32)>,
    scene: Option<Scene>,
}

impl Show {
    pub fn new(owner: isize, how: Move, then: Then) -> Box<Show> {
        Box::new(Show { owner, how: (how, how.seconds()), then, behind_bar: false, at: 0.0, last: None, wait: if how == Move::Open { 4 } else { 0 }, change: None, old: None, scene: None })
    }

    /// Changes the size of the window from this one.
    pub fn grow(owner: isize, from: Place, change: SHOW_WINDOW_CMD) -> Box<Show> {
        let mut show = Show::new(owner, Move::Grow(from), Then::Stay);
        show.change = Some(change);
        show
    }

    /// For Start and the list of music, which end above the taskbar.
    pub fn quick(owner: isize, how: Move, then: Then, seconds: f32) -> Box<Show> {
        Box::new(Show { owner, how: (how, seconds), then, behind_bar: true, at: 0.0, last: None, wait: 0, change: None, old: None, scene: None })
    }

    fn draw(&mut self, gpu: &Gpu, picture: &wgpu::Texture) -> Option<bool> {
        if self.wait > 0 {
            self.wait -= 1;
            return Some(true);
        }
        if self.scene.is_none() {
            self.scene = Some(Scene::new(gpu, HWND(self.owner as _))?);
        }
        let size = (picture.width(), picture.height());
        if self.scene.as_ref().is_some_and(|s| s.shown)
            && let Some(change) = self.change.take()
        {
            // SAFETY: a plain call for our own window.
            let _ = unsafe { ShowWindowAsync(HWND(self.owner as _), change) };
            self.old = Some((size.0, size.1, 20));
        }
        self.old = self.old.filter(|o| (o.0, o.1) == size && o.2 > 0).map(|o| (o.0, o.1, o.2 - 1));
        let holds = self.change.is_some() || self.old.is_some();
        let s = self.scene.as_mut()?;
        WARP.with_borrow_mut(|warp| {
            let warp = warp.get_or_insert_with(|| Warp::new(&gpu.device, wgpu::TextureFormat::Bgra8Unorm));
            use wgpu::CurrentSurfaceTexture as C;
            let (C::Success(frame) | C::Suboptimal(frame)) = s.surface.get_current_texture() else { return None };
            // A frame that takes long must not swallow half of the way.
            let now = Instant::now();
            let step = self.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f32().min(1.0 / 28.0));
            self.at += if holds { 0.0 } else { step };
            let at = self.at;
            let own = |p: Place| Place { left: p.left - s.screen.left, right: p.right - s.screen.left, top: p.top - s.screen.top, bottom: p.bottom - s.screen.top };
            let how = match self.how.0 {
                Move::Sink(p) => Move::Sink(own(p)),
                Move::Rise(p) => Move::Rise(own(p)),
                Move::Grow(p) => Move::Grow(own(p)),
                other => other,
            };
            // It may be dragged meanwhile.
            let mut r = RECT::default();
            // SAFETY: a plain call that fills in `r`.
            unsafe { GetWindowRect(HWND(self.owner as _), &mut r) }.ok()?;
            let r = own(r.into());
            let floor = if self.behind_bar { r.bottom } else { f32::MAX };
            warp.draw(&gpu.device, &gpu.queue, picture, &frame.texture.create_view(&Default::default()), r, floor, (how, self.how.1), at);
            gpu.queue.present(frame);
            if !s.shown {
                s.shown = true;
                // SAFETY: plain calls. The window itself gets empty once this one is on the screen.
                unsafe {
                    let _ = ShowWindow(s.glass.0, SW_SHOWNA);
                    let _ = DwmFlush();
                    if self.then == Then::Close {
                        // It is empty from now on, so clicks are for what is behind it.
                        let h = HWND(self.owner as _);
                        let style = GetWindowLongPtrW(h, GWL_EXSTYLE) | (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize;
                        SetWindowLongPtrW(h, GWL_EXSTYLE, style);
                    }
                }
            }
            Some(at < self.how.1)
        })
    }
}

impl Stage for Show {
    fn show(&mut self, ctx: &mut Context, gpu: &Gpu, picture: &wgpu::Texture) -> Step {
        // Without the picture on the stage, the window comes or goes at once.
        if self.draw(gpu, picture) == Some(true) {
            return Step::More;
        }
        match self.then {
            Then::Stay => return Step::Back,
            Then::Hide => ctx.hide_window(),
            Then::Close => {
                // Now, and not only when the program ends.
                // SAFETY: a plain call for our own window.
                let _ = unsafe { ShowWindow(HWND(self.owner as _), SW_HIDE) };
                ctx.host_commands.push(rust_glass::context::HostCommand::Close);
            }
            Then::Minimize => {
                // It gets its picture back for the previews, and must not be seen with it until it is down.
                crate::window::cloak(self.owner, true);
                // SAFETY: a plain call for our own window.
                let _ = unsafe { ShowWindowAsync(HWND(self.owner as _), SW_MINIMIZE) };
                return Step::Back;
            }
        }
        Step::Gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves() {
        let r = Place { left: 100.0, top: 50.0, right: 900.0, bottom: 650.0 };
        let b = Place { left: 700.0, top: 1060.0, right: 860.0, bottom: 1080.0 };
        let whole = [vec2(100.0, 50.0), vec2(900.0, 50.0), vec2(900.0, 650.0), vec2(100.0, 650.0)];
        let near = |a: [Vec2; 4], b: [Vec2; 4]| a.iter().zip(b).all(|(a, b)| (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01);
        // They end, or begin, exactly where the window is.
        for (how, t) in [(Move::Open, 1.0), (Move::Rise(b), 1.0), (Move::Grow(b), 1.0), (Move::Close, 0.0), (Move::Sink(b), 0.0), (Move::Fly, 1.0), (Move::Leave, 0.0)] {
            let (corners, opacity) = how.corners(r, t);
            assert!(near(corners, whole) && opacity == 1.0, "{how:?} {corners:?}");
        }
        assert_eq!(Move::Sink(b).corners(r, 1.0).1, 0.0);
        // Each corner is found again, at all times.
        for how in [Move::Open, Move::Close, Move::Sink(b), Move::Grow(b)] {
            for t in 0..=20 {
                let corners = how.corners(r, t as f32 / 20.0).0;
                let m = flatten(corners);
                for (c, to) in corners.into_iter().zip([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]) {
                    let [x, y, z] = m.map(|m| m[0] * c.x + m[1] * c.y + m[2]);
                    assert!(z > 0.0 && (x / z - to.0).abs() < 0.02 && (y / z - to.1).abs() < 0.02, "{how:?} {t} {x} {y} {z}");
                }
            }
        }
    }
}
