//! Turns photos, repairs their contrast and takes the red out of eyes. The file itself is never changed: what comes out
//! is saved as a new one beside it.

use std::io::Write;
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2, PROPVARIANT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface, Result, w};

use crate::picture::{self, Picture};
use crate::{shelf, shell};

/// What is done to a photo. Turning comes last.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Edits {
    /// Quarters of a turn to the right.
    pub turns: u8,
    pub contrast: bool,
    /// Where the user clicked on red eyes, as parts of the width and height.
    pub eyes: Vec<(f32, f32)>,
}

/// The photo as cameras mean it with this number in the file. 6 is a quarter of a turn to the right.
pub fn upright(p: &Picture, way: u16) -> Picture {
    let (w, h) = (p.width as usize, p.height as usize);
    let (wide, high) = if way >= 5 { (h, w) } else { (w, h) };
    let mut rgba = Vec::with_capacity(p.rgba.len());
    for y in 0..high {
        for x in 0..wide {
            let (a, b) = match way {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            rgba.extend_from_slice(&p.rgba[(b * w + a) * 4..][..4]);
        }
    }
    Picture { width: wide as u32, height: high as u32, rgba }
}

/// The darkest and the brightest that a photo really uses, or `None` if there is nothing to repair.
fn levels(p: &Picture) -> Option<(f32, f32)> {
    let mut count = [0usize; 256];
    for c in p.rgba.chunks_exact(4) {
        count[(c[0] as usize * 54 + c[1] as usize * 183 + c[2] as usize * 19) >> 8] += 1;
    }
    // A few pixels may be darker or brighter.
    let few = p.rgba.len() / 4 / 250;
    let end = |turned: bool| {
        let mut sum = 0;
        (0..256).map(|i| if turned { 255 - i } else { i }).find(|i| {
            sum += count[*i];
            sum > few
        })
    };
    let (lo, hi) = (end(false)? as f32, end(true)? as f32);
    if hi - lo > 243.0 {
        return None;
    }
    // Fog must not become noise.
    let more = (45.0 - (hi - lo) / 2.0).max(0.0);
    Some(((lo - more).max(0.0), (hi + more).min(255.0)))
}

/// Whether the contrast can become better.
pub fn dull(p: &Picture) -> bool {
    levels(p).is_some()
}

/// Takes the red out of the pupil around this place. Returns whether there was any.
fn cure(p: &mut Picture, (u, v): (f32, f32)) -> bool {
    let (w, h) = (p.width as i32, p.height as i32);
    let (cx, cy) = ((u * w as f32) as i32, (v * h as f32) as i32);
    let far = (w.min(h) / 14).max(4);
    let red = |p: &Picture, x: i32, y: i32| {
        let c = &p.rgba[((y * w + x) * 4) as usize..][..3];
        // Skin and lips are not that red.
        c[0] > 70 && c[0] as f32 > 1.9 * c[1].max(c[2]) as f32
    };
    let there = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && (x - cx).pow(2) + (y - cy).pow(2) <= far * far;
    let around = (cy - far..=cy + far).flat_map(|y| (cx - far..=cx + far).map(move |x| (x, y)));
    let nearest = around.filter(|(x, y)| there(*x, *y) && red(p, *x, *y)).min_by_key(|(x, y)| (x - cx).pow(2) + (y - cy).pow(2));
    let Some(first) = nearest else { return false };
    let (mut todo, mut seen) = (vec![first], std::collections::HashSet::from([first]));
    while let Some((x, y)) = todo.pop() {
        for (a, b) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
            if there(a, b) && red(p, a, b) && seen.insert((a, b)) {
                todo.push((a, b));
            }
        }
    }
    // Its edge is a mixture, and gets half of it.
    let edge: Vec<(i32, i32)> = seen.iter().flat_map(|(x, y)| [(x + 1, *y), (x - 1, *y), (*x, y + 1), (*x, y - 1)]).filter(|s| there(s.0, s.1) && !seen.contains(s)).collect();
    for (all, part) in [(seen.into_iter().collect::<Vec<_>>(), 1.0), (edge, 0.5)] {
        for (x, y) in all {
            let c = &mut p.rgba[((y * w + x) * 4) as usize..][..3];
            let plain = (c[1] as f32 + c[2] as f32) / 2.0;
            c[0] = (c[0] as f32 + (plain - c[0] as f32).min(0.0) * part) as u8;
        }
    }
    true
}

/// Whether there is red at this place.
pub fn red_at(p: &Picture, at: (f32, f32)) -> bool {
    cure(&mut p.clone(), at)
}

/// The photo with the edits.
pub fn apply(p: &Picture, e: &Edits) -> Picture {
    let mut to = p.clone();
    e.eyes.iter().for_each(|at| _ = cure(&mut to, *at));
    if let Some((lo, hi)) = e.contrast.then(|| levels(p)).flatten() {
        let table: Vec<u8> = (0..256).map(|v| ((v as f32 - lo) * 255.0 / (hi - lo)).clamp(0.0, 255.0).round() as u8).collect();
        to.rgba.chunks_exact_mut(4).for_each(|c| (0..3).for_each(|i| c[i] = table[c[i] as usize]));
    }
    (0..e.turns % 4).for_each(|_| to = upright(&to, 6));
    to
}

/// A version that is no wider or higher than `most`, each pixel the average of those it stands for.
pub fn smaller(p: &Picture, most: u32) -> Picture {
    let long = p.width.max(p.height);
    if long <= most {
        return p.clone();
    }
    let (w, h) = ((p.width * most / long).max(1), (p.height * most / long).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let range = |i: u32, n: u32, all: u32| (i as u64 * all as u64 / n as u64) as u32..((i as u64 + 1) * all as u64).div_ceil(n as u64) as u32;
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut n) = ([0u32; 4], 0);
            for b in range(y, h, p.height) {
                for a in range(x, w, p.width) {
                    let c = &p.rgba[(b as usize * p.width as usize + a as usize) * 4..][..4];
                    (0..4).for_each(|i| sum[i] += c[i] as u32);
                    n += 1;
                }
            }
            rgba.extend(sum.map(|s| (s / n) as u8));
        }
    }
    Picture { width: w, height: h, rgba }
}

const WAY: windows::core::PCWSTR = w!("/app1/ifd/{ushort=274}");

/// The first picture in a file, the kind of the file, and which way it is turned.
fn open(bytes: &[u8]) -> Result<(IWICImagingFactory, IWICBitmapFrameDecode, windows::core::GUID, u16)> {
    // SAFETY: plain calls. The caller keeps the bytes for as long as the frame.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let (kind, frame) = (decoder.GetContainerFormat()?, decoder.GetFrame(0)?);
        // The other kinds come upright.
        let mut way = 1;
        if kind == GUID_ContainerFormatJpeg
            && let Ok(all) = frame.GetMetadataQueryReader()
        {
            let mut value = PROPVARIANT::default();
            if all.GetMetadataByName(WAY, &mut value).is_ok() {
                way = u16::try_from(&value).unwrap_or(1);
            }
        }
        Ok((factory, frame, kind, way))
    }
}

/// Reads a photo in its full size, the right way up.
pub fn load(path: &Path) -> std::result::Result<Picture, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let plain = picture::from_png(&bytes).map_err(|e| e.message())?;
    let way = open(&bytes).map_or(1, |o| o.3);
    Ok(if (2..=8).contains(&way) { upright(&plain, way) } else { plain })
}

/// The file for a photo, with what the original says about its camera and time.
fn encode(original: &[u8], p: &Picture, png: bool) -> Result<Vec<u8>> {
    let (factory, from, kind, _) = open(original)?;
    let to = if png { GUID_ContainerFormatPng } else { GUID_ContainerFormatJpeg };
    // SAFETY: everything that is passed lives until the calls return, and the buffers have the size that is told.
    unsafe {
        let stream: IStream = SHCreateMemStream(None).ok_or_else(windows::core::Error::from_thread)?;
        let encoder = factory.CreateEncoder(&to, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options): (Option<IWICBitmapFrameEncode>, Option<IPropertyBag2>) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        if let Some(o) = options.as_ref().filter(|_| !png) {
            let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let what = PROPBAG2 { pstrName: windows::core::PWSTR(name.as_mut_ptr()), ..Default::default() };
            o.Write(1, &what, &VARIANT::from(0.95f32))?;
        }
        frame.Initialize(options.as_ref())?;
        frame.SetSize(p.width, p.height)?;
        let mut format = if png { GUID_WICPixelFormat32bppBGRA } else { GUID_WICPixelFormat24bppBGR };
        let wanted = format;
        frame.SetPixelFormat(&mut format)?;
        if format != wanted {
            return Err(windows::Win32::Foundation::E_NOTIMPL.into());
        }
        // The colors are those of the original, so its profile goes with them. Those of printers are another matter.
        if from.GetPixelFormat()? != GUID_WICPixelFormat32bppCMYK {
            let mut n = 0;
            let _ = from.GetColorContexts(&mut [], &mut n);
            let made: Vec<Option<IWICColorContext>> = (0..n.min(8)).map(|_| factory.CreateColorContext().ok()).collect();
            let mut all = made;
            if !all.is_empty() && all.iter().all(Option::is_some) && from.GetColorContexts(&mut all, &mut n).is_ok() {
                let _ = frame.SetColorContexts(&all);
            }
        }
        if kind == to
            && let (Ok(read), Ok(write)) = (from.cast::<IWICMetadataBlockReader>(), frame.cast::<IWICMetadataBlockWriter>())
            && write.InitializeFromBlockReader(&read).is_ok()
            && !png
            && let Ok(all) = frame.GetMetadataQueryWriter()
        {
            // It is upright now, and the small version in the file would show how it was before.
            let _ = all.SetMetadataByName(WAY, &PROPVARIANT::from(1u16));
            let _ = all.RemoveMetadataByName(w!("/app1/thumb"));
        }
        let deep = if png { 4 } else { 3 };
        let pixels: Vec<u8> = p.rgba.chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], c[3]].into_iter().take(deep)).collect();
        frame.WritePixels(p.height, p.width * deep as u32, &pixels)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut size = 0u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let (mut bytes, mut read) = (vec![0u8; size as usize], 0u32);
        stream.Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read)).ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}

/// Saves the photo with these edits as a new file beside it, whose path it returns.
pub fn save(path: &Path, edits: &Edits) -> std::result::Result<PathBuf, String> {
    let photo = apply(&load(path)?, edits);
    let original = std::fs::read(path).map_err(|e| e.to_string())?;
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let png = ending == "png";
    let bytes = encode(&original, &photo, png).map_err(|e| e.message())?;
    let folder = path.parent().unwrap_or(path);
    let name = format!("{} edited", path.file_stem().unwrap_or_default().to_string_lossy());
    let to = folder.join(shelf::free_name(folder, &name, if png { ".png" } else { ".jpg" }));
    let _whole = shell::WRITES.lock();
    // Never over another file, even if it came just now.
    let mut file = std::fs::File::create_new(&to).map_err(|e| e.to_string())?;
    if let Err(e) = file.write_all(&bytes) {
        drop(file);
        let _ = std::fs::remove_file(&to);
        return Err(e.to_string());
    }
    // One that doesn't say when it was taken stays beside the original with the time of the file.
    if shell::taken(&to).is_none()
        && let Ok(time) = path.metadata().and_then(|m| m.modified())
    {
        let _ = file.set_modified(time);
    }
    Ok(to)
}
