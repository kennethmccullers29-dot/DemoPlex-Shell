//! What a song sounds like at each moment, for the bars of the player: Windows decodes the file, and each part of it is
//! taken apart into its tones. This runs ahead of the music, so the bars need not listen to the speakers.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToUInt64};
use windows::core::{GUID, HSTRING, Result};

pub const BARS: usize = 54;
/// So many times in a second.
pub const RATE: usize = 30;
/// How many samples are looked at together.
const PART: usize = 2048;

/// How loud each tone is in these samples, up to 1, from deep to high.
pub fn bars(samples: &[f32], rate: f32) -> [u8; BARS] {
    let n = PART;
    let mut re: Vec<f32> = (0..n).map(|i| samples.get(i).copied().unwrap_or(0.0) * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())).collect();
    let mut im = vec![0.0; n];
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - n.trailing_zeros());
        if i < j {
            re.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        for k in 0..half {
            let (sin, cos) = (-std::f32::consts::PI * k as f32 / half as f32).sin_cos();
            for i in (k..n).step_by(2 * half) {
                let j = i + half;
                let (r, m) = (re[j] * cos - im[j] * sin, re[j] * sin + im[j] * cos);
                (re[j], im[j]) = (re[i] - r, im[i] - m);
                (re[i], im[i]) = (re[i] + r, im[i] + m);
            }
        }
        half *= 2;
    }
    let bin = |bar: usize| 50.0 * 280f32.powf(bar as f32 / BARS as f32) * n as f32 / rate;
    std::array::from_fn(|b| {
        let (from, to) = (bin(b), bin(b + 1));
        // A file with a low rate has none of the highest tones, and the deepest bars are closer than the tones here.
        let low = (from as usize).min(n / 2 - 1);
        let bins = low..(to.ceil() as usize).min(n / 2).max(low + 1);
        let most = bins.map(|i| re[i].hypot(im[i])).fold(0.0, f32::max) * 4.0 / n as f32;
        // High tones are weaker in all music.
        let level = 20.0 * most.max(1e-6).log10() + 12.0 * b as f32 / BARS as f32;
        ((level + 58.0) / 52.0 * 255.0).clamp(0.0, 255.0) as u8
    })
}

/// Reads the whole song and adds its bars to `to`, until `stop`.
pub fn read(path: &Path, stop: &AtomicBool, to: &Mutex<Vec<[u8; BARS]>>) -> Result<()> {
    decode(path, false, |new| {
        to.lock().unwrap().extend(new);
        !stop.load(Ordering::Relaxed)
    })
}

/// The bars of about 25 seconds, from where the song has begun for good.
pub fn sample(path: &Path) -> Result<Vec<[u8; BARS]>> {
    let mut all = Vec::new();
    decode(path, true, |new| {
        all.extend(new);
        all.len() < 25 * RATE
    })?;
    Ok(all)
}

/// Tells the bars of a song as they are read, as long as `tell` wants more. With `inside`, the first third is left out.
fn decode(path: &Path, inside: bool, mut tell: impl FnMut(Vec<[u8; BARS]>) -> bool) -> Result<()> {
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: plain calls. The samples are only read between `Lock` and `Unlock`, as many as Windows says.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let file = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &HSTRING::from(path))?;
        let reader = MFCreateSourceReaderFromByteStream(&file, None)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(AUDIO, true)?;
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(AUDIO, None, &kind)?;
        if inside {
            // Without a length, or if this can't jump, it begins at the start.
            let length = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).and_then(|v| PropVariantToUInt64(&v)).unwrap_or(0);
            if length > 40 * 10_000_000 {
                let _ = reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(length as i64 / 3));
            }
        }
        let kind = reader.GetCurrentMediaType(AUDIO)?;
        let (rate, channels) = (kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? as usize, kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize);
        // `heard` begins at the sample with the number `gone`.
        let (mut heard, mut gone, mut count) = (Vec::<f32>::new(), 0, 0);
        loop {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                return Ok(());
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut size) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut size))?;
            let all = std::slice::from_raw_parts(data, size as usize);
            heard.extend(all.chunks_exact(4 * channels).map(|f| f.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).sum::<f32>() / channels as f32));
            buffer.Unlock()?;
            let mut new = Vec::new();
            while count * rate / RATE + PART <= gone + heard.len() {
                new.push(bars(&heard[count * rate / RATE - gone..], rate as f32));
                count += 1;
            }
            let done = (count * rate / RATE - gone).min(heard.len());
            heard.drain(..done);
            gone += done;
            if !tell(new) {
                return Ok(());
            }
        }
    }
}
