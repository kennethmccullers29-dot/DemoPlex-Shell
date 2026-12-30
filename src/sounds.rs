//! How songs sound, so that alike ones can be found: how loud and bright they are, how strong their beat is, and how
//! their tones are spread. It is measured here from the files, and remembered.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::pins;
use crate::shelf::Entry;
use crate::songs::Info;
use crate::spectrum::BARS;

const N: usize = 12;
/// Loudness, brightness, the strength of the beat and how regular it is, then the parts of the tones.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound([f32; N]);

/// When the file changed last, and what was heard, if it could be read.
pub type Sounds = HashMap<PathBuf, (u64, Option<Sound>)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    Upbeat,
    Intense,
    Dreamy,
    Mellow,
}

impl Mood {
    pub const ALL: [Mood; 4] = [Mood::Upbeat, Mood::Intense, Mood::Dreamy, Mood::Mellow];

    pub fn word(self) -> &'static str {
        match self {
            Mood::Upbeat => "upbeat",
            Mood::Intense => "intense",
            Mood::Dreamy => "dreamy",
            Mood::Mellow => "mellow",
        }
    }
}

impl Sound {
    /// From the bars of a part of the song.
    pub fn of(all: &[[u8; BARS]]) -> Option<Sound> {
        if all.len() < 2 {
            return None;
        }
        let long = all.len() as f32;
        let mean: Vec<f32> = (0..BARS).map(|i| all.iter().map(|b| b[i] as f32).sum::<f32>() / long / 255.0).collect();
        let loud = mean.iter().sum::<f32>() / BARS as f32;
        let high = mean.iter().enumerate().map(|(i, v)| i as f32 * v).sum::<f32>() / (loud * (BARS * BARS) as f32).max(1e-6);
        // What gets louder from one moment to the next.
        let jumps: Vec<f32> = all.windows(2).map(|w| (0..BARS).map(|i| w[1][i].saturating_sub(w[0][i]) as f32).sum::<f32>() / (255 * BARS) as f32).collect();
        let beat = jumps.iter().sum::<f32>() / jumps.len() as f32;
        let whole = jumps.iter().map(|j| (j - beat).powi(2)).sum::<f32>().max(1e-9);
        // The same again after a third of a second to a whole one.
        let regular = (10..=30).map(|n| jumps.iter().zip(jumps.iter().skip(n)).map(|(a, b)| (a - beat) * (b - beat)).sum::<f32>() / whole).fold(0.0, f32::max);
        let mut s = [loud, high, beat * 8.0, regular, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        for (n, v) in s[4..].iter_mut().enumerate() {
            let (a, b) = (n * BARS / 8, (n + 1) * BARS / 8);
            *v = mean[a..b].iter().sum::<f32>() / (b - a) as f32 - loud;
        }
        Some(Sound(s))
    }
}

/// The middle of all songs, and how far they are from it on average, for each thing that is measured.
pub struct Scale([(f32, f32); N]);

impl Scale {
    pub fn of<'a>(all: impl Iterator<Item = &'a Sound> + Clone) -> Scale {
        let n = all.clone().count().max(1) as f32;
        Scale(std::array::from_fn(|i| {
            let mean = all.clone().map(|s| s.0[i]).sum::<f32>() / n;
            let far = (all.clone().map(|s| (s.0[i] - mean).powi(2)).sum::<f32>() / n).sqrt();
            (mean, far.max(0.004))
        }))
    }

    fn at(&self, s: &Sound, i: usize) -> f32 {
        ((s.0[i] - self.0[i].0) / self.0[i].1).clamp(-3.0, 3.0)
    }

    /// Compared with the other songs that are here, so each mood has some of them.
    pub fn mood(&self, s: &Sound) -> Mood {
        let lively = self.at(s, 0) + self.at(s, 2) + 0.5 * self.at(s, 3);
        match (lively >= 0.0, self.at(s, 1) >= 0.0) {
            (true, true) => Mood::Upbeat,
            (true, false) => Mood::Intense,
            (false, true) => Mood::Dreamy,
            (false, false) => Mood::Mellow,
        }
    }

    /// 0 for the same, and about 1 for two that have nothing in common.
    fn far(&self, a: &Sound, b: &Sound) -> f32 {
        let weight = |i: usize| if i < 4 { 1.0 } else { 0.3 };
        let sum: f32 = (0..N).map(|i| weight(i) * (self.at(a, i) - self.at(b, i)).powi(2)).sum();
        (sum / (0..N).map(weight).sum::<f32>()).sqrt() / 1.5
    }
}

/// The songs of `from` that are most like those of `center`, the nearest first. An album comes again only when its next
/// song is near enough, so that there are many of them.
pub fn alike(songs: &[(Entry, Info)], sounds: &Sounds, center: &[usize], from: &[usize]) -> Vec<usize> {
    let sound = |i: usize| sounds.get(&songs[i].0.path).and_then(|s| s.1.as_ref());
    let scale = Scale::of(sounds.values().filter_map(|s| s.1.as_ref()));
    let heard: Vec<&Sound> = center.iter().filter_map(|i| sound(*i)).collect();
    let middle = Sound(std::array::from_fn(|n| heard.iter().map(|s| s.0[n]).sum::<f32>() / heard.len().max(1) as f32));
    let same = |i: usize, what: fn(&Info) -> &String| !what(&songs[i].1).is_empty() && center.iter().any(|c| what(&songs[*c].1).eq_ignore_ascii_case(what(&songs[i].1)));
    let mut all: Vec<(f32, usize)> = from
        .iter()
        .filter(|i| !center.contains(i))
        .map(|&i| {
            // What wasn't heard yet is judged by its words.
            let far = sound(i).filter(|_| !heard.is_empty()).map_or(1.0, |s| scale.far(&middle, s));
            (far - 0.35 * same(i, |s| &s.genre) as u8 as f32 - 0.25 * same(i, |s| &s.artist) as u8 as f32, i)
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut times: HashMap<Key, u32> = HashMap::new();
    for (far, i) in &mut all {
        let n = times.entry(album(&songs[*i])).or_default();
        *far += 0.3 * *n as f32;
        *n += 1;
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    all.into_iter().map(|a| a.1).collect()
}

pub type Key = (String, String);

/// What the cover of a song stands for: its album, or only the song if it has none.
pub fn album((e, i): &(Entry, Info)) -> Key {
    if i.album.is_empty() { (e.path.to_string_lossy().into_owned(), String::new()) } else { i.album_key(&e.path) }
}

fn file() -> PathBuf {
    pins::file().with_file_name("sounds.txt")
}

pub fn parse(text: &str) -> Sounds {
    let line = |l: &str| {
        let mut parts = l.splitn(3, '\t');
        let changed = parts.next()?.parse().ok()?;
        let s: Vec<f32> = parts.next()?.split(' ').map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        Some((PathBuf::from(parts.next()?), (changed, Some(Sound(s.try_into().ok()?)))))
    };
    text.lines().filter_map(line).collect()
}

pub fn write(all: &Sounds) -> String {
    let one = |(p, (changed, s)): (&PathBuf, &(u64, Option<Sound>))| {
        let s = s.as_ref()?.0.map(|v| format!("{v:.4}")).join(" ");
        Some(format!("{changed}\t{s}\t{}\n", p.display()))
    };
    all.iter().filter_map(one).collect()
}

pub fn load() -> Sounds {
    parse(&std::fs::read_to_string(file()).unwrap_or_default())
}

/// Adds these to what is remembered. It can be measured again, so nothing is lost if this fails.
pub fn keep(new: Sounds) -> std::io::Result<()> {
    let mut all = load();
    all.extend(new);
    let to = file();
    std::fs::create_dir_all(to.parent().unwrap_or(Path::new("")))?;
    let next = to.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&next, write(&all))?;
    std::fs::rename(next, to)
}
