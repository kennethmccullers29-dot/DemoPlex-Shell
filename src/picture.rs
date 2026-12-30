//! Pictures from Windows: icons of windows and programs, and small versions of photos.

use rust_glass::{Context, ImageId};
use windows::Win32::Foundation::{COLORREF, HWND, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage};
use windows::Win32::UI::Shell::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetIconInfo, HICON, ICONINFO, PW_RENDERFULLCONTENT};
use windows::core::{HSTRING, Interface};

/// Pixels in RGBA order.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn upload(self, ctx: &mut Context) -> ImageId {
        ctx.add_image(self.width, self.height, self.rgba)
    }

    /// The middle of the picture as a square of `n` pixels, each the average of those it stands for.
    pub fn square(&self, n: u32) -> Self {
        let short = self.width.min(self.height);
        self.part([(self.width - short) / 2, (self.height - short) / 2, short, short], n, n)
    }

    /// A part of the picture, given as x, y, width and height, in another size, as `square` makes it.
    pub fn part(&self, [left, top, w, h]: [u32; 4], wide: u32, tall: u32) -> Self {
        let range = |i: u32, from: u32, len: u32, n: u32| {
            let a = from + i * len / n;
            a..(from + (i + 1) * len / n).max(a + 1)
        };
        let mut rgba = Vec::with_capacity((wide * tall * 4) as usize);
        for y in 0..tall {
            for x in 0..wide {
                let (mut sum, mut count) = ([0u32; 4], 0);
                for py in range(y, top, h, tall) {
                    for px in range(x, left, w, wide) {
                        let c = &self.rgba[((py * self.width + px) * 4) as usize..][..4];
                        (0..4).for_each(|i| sum[i] += c[i] as u32);
                        count += 1;
                    }
                }
                rgba.extend(sum.map(|s| (s / count) as u8));
            }
        }
        Self { width: wide, height: tall, rgba }
    }

    /// Turned a little to the left, as the two large programs of Start are. It gets smaller, so that no corner is lost.
    pub fn tilted(&self) -> Self {
        let (sin, cos) = 7f32.to_radians().sin_cos();
        let (w, h) = (self.width as i32, self.height as i32);
        let grow = sin + cos;
        let mut rgba = Vec::with_capacity(self.rgba.len());
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = ((x as f32 + 0.5 - w as f32 / 2.0) * grow, (y as f32 + 0.5 - h as f32 / 2.0) * grow);
                let (sx, sy) = (dx * cos - dy * sin + w as f32 / 2.0 - 0.5, dx * sin + dy * cos + h as f32 / 2.0 - 0.5);
                // Mixes the four nearest pixels by their opacity.
                let mut sum = [0f32; 4];
                for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (px, py) = (sx.floor() as i32 + ox, sy.floor() as i32 + oy);
                    if px < 0 || py < 0 || px >= w || py >= h {
                        continue;
                    }
                    let part = (1.0 - (sx - px as f32).abs()) * (1.0 - (sy - py as f32).abs());
                    let c = &self.rgba[((py * w + px) * 4) as usize..][..4];
                    let a = part * c[3] as f32;
                    (0..3).for_each(|i| sum[i] += a * c[i] as f32);
                    sum[3] += a;
                }
                let a = sum[3].max(0.001);
                rgba.extend([sum[0] / a, sum[1] / a, sum[2] / a, sum[3]].map(|v| v.round() as u8));
            }
        }
        Self { rgba, ..*self }
    }

    /// Blurs an opaque picture. Three averages over `2 * radius + 1` pixels come close to a soft lens.
    pub fn blurred(mut self, radius: usize) -> Self {
        let (w, h) = (self.width as usize, self.height as usize);
        for _ in 0..3 {
            blur_lines(&mut self.rgba, w, h, 1, w, radius);
            blur_lines(&mut self.rgba, h, w, w, 1, radius);
        }
        self
    }
}

/// Averages along `lines` lines of `n` pixels. The next pixel of a line is `step` further, and the next line `next`.
fn blur_lines(rgba: &mut [u8], n: usize, lines: usize, step: usize, next: usize, radius: usize) {
    let mut old = vec![[0u32; 3]; n];
    let count = 2 * radius as u32 + 1;
    for line in 0..lines {
        for (i, o) in old.iter_mut().enumerate() {
            let at = (line * next + i * step) * 4;
            *o = [0, 1, 2].map(|c| rgba[at + c] as u32);
        }
        // Past the ends, the last pixel goes on.
        let pixel = |i: isize| old[i.clamp(0, n as isize - 1) as usize];
        let r = radius as isize;
        let mut sum = [0u32; 3];
        (-r..=r).for_each(|i| (0..3).for_each(|c| sum[c] += pixel(i)[c]));
        for i in 0..n as isize {
            let at = (line * next + i as usize * step) * 4;
            for c in 0..3 {
                rgba[at + c] = ((sum[c] + count / 2) / count) as u8;
                sum[c] = sum[c] + pixel(i + r + 1)[c] - pixel(i - r)[c];
            }
        }
    }
}

/// What the screen shows at `r`, at half the size.
pub fn from_screen(r: RECT) -> Option<Picture> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    // SAFETY: all that is made here is freed, the bitmap after it left its device context.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w / 2, h / 2);
        let before = SelectObject(dc, bitmap.into());
        SetStretchBltMode(dc, HALFTONE);
        let ok = StretchBlt(dc, 0, 0, w / 2, h / 2, Some(screen), r.left, r.top, w, h, SRCCOPY).as_bool();
        SelectObject(dc, before);
        let picture = if ok { read(bitmap) } else { None };
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        let mut p = picture?;
        for c in p.rgba.chunks_exact_mut(4) {
            c.swap(0, 2);
            c[3] = 255;
        }
        Some(p)
    }
}

/// What a window of ours shows, also if other windows cover it.
pub fn of_window(h: HWND) -> Option<Picture> {
    let mut r = RECT::default();
    // SAFETY: all that is made here is freed, the bitmap after it left its device context.
    unsafe {
        GetClientRect(h, &mut r).ok()?;
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, r.right, r.bottom);
        let before = SelectObject(dc, bitmap.into());
        let ok = PrintWindow(h, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
        SelectObject(dc, before);
        let picture = if ok { read(bitmap) } else { None };
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        let mut p = picture?;
        for c in p.rgba.chunks_exact_mut(4) {
            c.swap(0, 2);
            c[3] = 255;
        }
        Some(p)
    }
}

/// Reads a bitmap in BGRA order.
fn read(bitmap: HBITMAP) -> Option<Picture> {
    // SAFETY: the buffer has the size that the header asks for, and the device context is released.
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut b).cast())) == 0 || b.bmWidth <= 0 {
            return None;
        }
        let (width, height) = (b.bmWidth, b.bmHeight.abs());
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // From top to bottom.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, height as u32, Some(rgba.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (lines == height).then_some(Picture { width: width as u32, height: height as u32, rgba })
    }
}

pub fn from_icon(icon: HICON) -> Option<Picture> {
    // SAFETY: `GetIconInfo` makes copies, which are deleted here.
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let color = read(info.hbmColor);
        let mask = read(info.hbmMask);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let mut p = color?;
        // Old icons have no opacity, only a mask that is white where nothing shows.
        let old = p.rgba.chunks_exact(4).all(|c| c[3] == 0);
        for (i, c) in p.rgba.chunks_exact_mut(4).enumerate() {
            c.swap(0, 2);
            if old {
                let hidden = mask.as_ref().and_then(|m| m.rgba.get(i * 4)).is_some_and(|v| *v != 0);
                c[3] = if hidden { 0 } else { 255 };
            }
        }
        Some(p)
    }
}

pub fn from_item(item: &IShellItem, size: i32, flags: SIIGBF) -> Option<Picture> {
    // SAFETY: the bitmap belongs to us and is deleted here.
    unsafe {
        let bitmap = item.cast::<IShellItemImageFactory>().ok()?.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
        let picture = read(bitmap);
        let _ = DeleteObject(bitmap.into());
        let mut p = picture?;
        let opaque = p.rgba.chunks_exact(4).all(|c| c[3] == 0);
        // Most colors come multiplied with the opacity, but not those of every program.
        let multiplied = p.rgba.chunks_exact(4).all(|c| c[..3].iter().all(|v| *v <= c[3]));
        for c in p.rgba.chunks_exact_mut(4) {
            c.swap(0, 2);
            match c[3] {
                _ if opaque => c[3] = 255,
                a if multiplied && a > 0 => c[..3].iter_mut().for_each(|v| *v = (*v as u32 * 255 / a as u32).min(255) as u8),
                _ => {}
            }
        }
        Some(p)
    }
}

/// The icon of a file, or with `SIIGBF_THUMBNAILONLY` a small version of it. COM must be running.
pub fn from_path(path: &std::path::Path, size: i32, flags: SIIGBF) -> Option<Picture> {
    if let Some(p) = path.to_str().and_then(crate::apps::own_icon) {
        return Some(p);
    }
    // SAFETY: the path lives until the call returns.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()? };
    from_item(&item, size, flags)
}

/// How strong each pixel is where `draw` puts letters of this height, for each pixel in rows.
fn gray(width: i32, height: i32, high: i32, face: &str, weight: i32, draw: impl FnOnce(HDC)) -> Option<Vec<u8>> {
    // SAFETY: all that is made here is freed, the bitmap and the font after they left the device context, and the pixels are read before that.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let font = CreateFontW(-high, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, &HSTRING::from(face));
        let mut all = None;
        if let Some(b) = bitmap {
            let old = (SelectObject(dc, b.into()), SelectObject(dc, font.into()));
            SetTextColor(dc, COLORREF(0xFFFFFF));
            SetBkMode(dc, TRANSPARENT);
            draw(dc);
            let _ = GdiFlush();
            all = Some(std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (width * height) as usize).iter().map(|p| p[1]).collect());
            SelectObject(dc, old.0);
            SelectObject(dc, old.1);
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        all
    }
}

/// White letters on nothing, in the middle of a square of `size` pixels.
pub fn letters(text: &str, size: i32) -> Option<Picture> {
    let all: Vec<u16> = text.encode_utf16().collect();
    let high = if all.len() > 1 { size * 9 / 16 } else { size * 3 / 4 };
    // SAFETY: plain calls with a device context that lives.
    let gray = gray(size, size, high, "Segoe UI Semibold", 600, |dc| unsafe {
        SetTextAlign(dc, TA_CENTER);
        let mut box_ = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &all, &mut box_);
        let _ = TextOutW(dc, size / 2, (size - box_.cy) / 2, &all);
    })?;
    Some(Picture { width: size as u32, height: size as u32, rgba: gray.into_iter().flat_map(|a| [255, 255, 255, a]).collect() })
}

/// A sheet of paper with these lines on it.
pub fn paper(text: &str) -> Option<Picture> {
    let (width, height, margin) = (396, 514, 34);
    // SAFETY: as above.
    let gray = gray(width, height, 11, "Segoe UI", 400, |dc| unsafe {
        for (n, line) in text.lines().enumerate().filter(|l| !l.1.is_empty()) {
            let _ = TextOutW(dc, margin, margin + n as i32 * 15, &line.encode_utf16().collect::<Vec<_>>());
        }
    })?;
    let mix = |a: u8, ink: u32| (255 - a as u32 * (255 - ink) / 255) as u8;
    Some(Picture { width: width as u32, height: height as u32, rgba: gray.into_iter().flat_map(|a| [mix(a, 0x33), mix(a, 0x3A), mix(a, 0x44), 255]).collect() })
}

/// Reads a PNG, or any other picture that Windows knows, on any thread.
pub fn from_png(bytes: &[u8]) -> windows::core::Result<Picture> {
    static COM: std::sync::Once = std::sync::Once::new();
    // SAFETY: a plain call. From then on COM also runs on threads that did not start it.
    COM.call_once(|| _ = unsafe { CoIncrementMTAUsage() });
    // SAFETY: the bytes outlive the decoder, and the buffer has the size that `CopyPixels` is told.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let frame = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let pixels = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &frame)?;
        let (mut width, mut height) = (0, 0);
        pixels.GetSize(&mut width, &mut height)?;
        let mut rgba = vec![0; width as usize * height as usize * 4];
        pixels.CopyPixels(std::ptr::null(), width * 4, &mut rgba)?;
        Ok(Picture { width, height, rgba })
    }
}
