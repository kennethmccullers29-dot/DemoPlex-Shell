//! What the page for music knows: songs with their albums, artists and genres, playlists, and what was played.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::pins;
use crate::shelf::{Entry, natural};

/// What a song says about itself.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The artist of the whole album, if it says so.
    pub whole: String,
    pub genre: String,
    pub track: u32,
    /// In seconds.
    pub length: u32,
    /// When the file came here, in local time.
    pub added: u64,
}

impl Info {
    /// What makes an album one, for others may have the same name. Songs of several artists in one folder belong
    /// together.
    pub fn album_key(&self, path: &Path) -> (String, String) {
        let by = if self.whole.is_empty() { path.parent().unwrap_or(path).to_string_lossy().to_lowercase() } else { self.whole.to_lowercase() };
        if self.album.is_empty() { Default::default() } else { (self.album.to_lowercase(), by) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Albums,
    Artists,
    Genres,
    Songs,
    Playlists,
    Added,
    Played,
    Often,
}

impl View {
    pub const ALL: [View; 8] = [View::Albums, View::Artists, View::Genres, View::Songs, View::Playlists, View::Added, View::Played, View::Often];

    pub fn word(self) -> &'static str {
        match self {
            View::Albums => "All albums",
            View::Artists => "All artists",
            View::Genres => "All genres",
            View::Songs => "All songs",
            View::Playlists => "Playlists",
            View::Added => "most recently added",
            View::Played => "most recently played",
            View::Often => "most frequently played",
        }
    }

    /// The word for `n` of what it shows.
    pub fn count(self, n: usize) -> String {
        let one = match self {
            View::Albums => "album",
            View::Artists => "artist",
            View::Genres => "genre",
            View::Playlists => "playlist",
            _ => "song",
        };
        if n == 1 { one.into() } else { format!("{one}s") }
    }

    /// Whether it shows single songs, and not covers for many.
    pub fn single(self) -> bool {
        matches!(self, View::Songs | View::Added | View::Played | View::Often)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Name,
    Artist,
    Newest,
}

impl Order {
    pub const ALL: [Order; 3] = [Order::Name, Order::Artist, Order::Newest];

    pub fn word(self) -> &'static str {
        match self {
            Order::Name => "by name",
            Order::Artist => "by artist",
            Order::Newest => "by newest",
        }
    }
}

/// Some songs under one cover, or a single one.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Set {
    pub name: String,
    pub artist: String,
    /// Numbers of the songs, in the order in which they are played.
    pub songs: Vec<usize>,
    /// The file of a playlist.
    pub file: Option<PathBuf>,
}

/// How often a song was played, and when last, in local time.
pub type Played = HashMap<PathBuf, (u32, u64)>;

pub struct Library {
    pub songs: Vec<(Entry, Info)>,
    /// The file of each playlist, with what it plays.
    pub lists: Vec<(PathBuf, Vec<PathBuf>)>,
    pub played: Played,
}

impl Library {
    /// The songs that fit: words in the title, artist, album or genre.
    fn fitting(&self, words: &str, genre: Option<&str>) -> Vec<usize> {
        let words = words.to_lowercase();
        let fits = |(_, i): &(Entry, Info)| {
            let text = format!("{} {} {} {} {}", i.title, i.artist, i.album, i.whole, i.genre).to_lowercase();
            genre.is_none_or(|g| i.genre == g) && words.split_whitespace().all(|w| text.contains(w))
        };
        (0..self.songs.len()).filter(|i| fits(&self.songs[*i])).collect()
    }

    pub fn genres(&self) -> Vec<String> {
        let all: std::collections::BTreeSet<&String> = self.songs.iter().map(|s| &s.1.genre).filter(|g| !g.is_empty()).collect();
        all.into_iter().cloned().collect()
    }

    /// Songs as they come on an album.
    fn on_album(&self, songs: &mut [usize]) {
        songs.sort_by(|a, b| {
            let ((ea, a), (eb, b)) = (&self.songs[*a], &self.songs[*b]);
            a.album.cmp(&b.album).then(a.track.cmp(&b.track)).then_with(|| natural(&ea.name, &eb.name))
        });
    }

    pub fn sets(&self, view: View, words: &str, genre: Option<&str>, order: Order) -> Vec<Set> {
        let fit = self.fitting(words, genre);
        let one = |i: usize| Set { name: self.songs[i].1.title.clone(), artist: self.songs[i].1.artist.clone(), songs: vec![i], file: None };
        let last = |i: &usize| self.played.get(&self.songs[*i].0.path);
        let mut sets: Vec<Set> = match view {
            View::Songs => fit.into_iter().map(one).collect(),
            View::Added => {
                let mut all = fit;
                all.sort_by_key(|i| std::cmp::Reverse(self.songs[*i].1.added));
                return all.into_iter().take(100).map(one).collect();
            }
            View::Played | View::Often => {
                let mut all: Vec<usize> = fit.into_iter().filter(|i| last(i).is_some()).collect();
                all.sort_by_key(|i| std::cmp::Reverse(last(i).map(|(n, at)| if view == View::Often { (*n as u64, *at) } else { (*at, 0) })));
                return all.into_iter().take(100).map(one).collect();
            }
            View::Playlists => {
                let at: HashMap<&Path, usize> = fit.iter().map(|i| (self.songs[*i].0.path.as_path(), *i)).collect();
                let all = self.lists.iter().map(|(file, paths)| Set {
                    name: file.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                    artist: String::new(),
                    songs: paths.iter().filter_map(|p| at.get(p.as_path()).copied()).collect(),
                    file: Some(file.clone()),
                });
                // One that is still empty is shown, unless something is looked for.
                all.filter(|s| !s.songs.is_empty() || (words.trim().is_empty() && genre.is_none())).collect()
            }
            View::Albums | View::Artists | View::Genres => {
                let mut found: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
                for i in fit {
                    let (e, s) = &self.songs[i];
                    let artist = if s.whole.is_empty() { &s.artist } else { &s.whole };
                    let key = match view {
                        View::Albums => s.album_key(&e.path),
                        View::Artists => (artist.to_lowercase(), String::new()),
                        _ => (s.genre.to_lowercase(), String::new()),
                    };
                    found.entry(key).or_default().push(i);
                }
                let of = |mut songs: Vec<usize>| {
                    self.on_album(&mut songs);
                    let s = &self.songs[songs[0]].1;
                    let artist = if s.whole.is_empty() { &s.artist } else { &s.whole };
                    let same = songs.iter().all(|i| self.songs[*i].1.artist == s.artist);
                    let by = if s.whole.is_empty() && !same { "Several artists" } else { artist };
                    let (name, artist, none) = match view {
                        View::Albums => (&s.album, by, "Songs without an album"),
                        View::Artists => (artist, "", "Songs without an artist"),
                        _ => (&s.genre, "", "Songs without a genre"),
                    };
                    Set { name: if name.is_empty() { none.into() } else { name.clone() }, artist: artist.into(), songs, file: None }
                };
                found.into_values().map(of).collect()
            }
        };
        let newest = |s: &Set| s.songs.iter().map(|i| self.songs[*i].1.added).max();
        sets.sort_by(|a, b| {
            let by = match order {
                Order::Name => std::cmp::Ordering::Equal,
                Order::Artist => natural(&a.artist, &b.artist),
                Order::Newest => newest(b).cmp(&newest(a)),
            };
            by.then_with(|| natural(&a.name, &b.name))
        });
        sets
    }
}

/// "3:07"
pub fn time(seconds: u32) -> String {
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        h => format!("{h}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

pub fn is_list(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u8") || e.eq_ignore_ascii_case("m3u"))
}

/// The songs of a playlist, whose places may be told from the folder it is in.
pub fn read_list(file: &Path) -> Vec<PathBuf> {
    let text = std::fs::read(file).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let folder = file.parent().unwrap_or(file);
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.map(|l| crate::shelf::plain(&folder.join(l.replace('/', "\\")))).collect()
}

/// Writes a new playlist, never over one that is there.
pub fn write_list(folder: &Path, name: &str, songs: &[(PathBuf, String, u32)]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let mut text = String::from("#EXTM3U\r\n");
    for (path, name, length) in songs {
        let path = path.strip_prefix(folder).unwrap_or(path);
        text += &format!("#EXTINF:{length},{name}\r\n{}\r\n", path.display());
    }
    for n in 1.. {
        let file = folder.join(if n == 1 { format!("{name}.m3u8") } else { format!("{name} ({n}).m3u8") });
        match std::fs::File::create_new(&file) {
            Ok(mut f) => return f.write_all(text.as_bytes()).map(|_| file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn history() -> PathBuf {
    pins::file().with_file_name("played.txt")
}

/// One line for each song: how often, when last, and the file.
pub fn parse_played(text: &str) -> Played {
    let line = |l: &str| {
        let mut parts = l.splitn(3, '\t');
        let (n, at) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        Some((PathBuf::from(parts.next()?), (n, at)))
    };
    text.lines().filter_map(line).collect()
}

pub fn write_played(all: &Played) -> String {
    all.iter().map(|(p, (n, at))| format!("{n}\t{at}\t{}\n", p.display())).collect()
}

pub fn load_played() -> Played {
    parse_played(&std::fs::read_to_string(history()).unwrap_or_default())
}

pub fn count_played(song: &Path, now: u64) -> std::io::Result<()> {
    // What can't be read must not be written over.
    let text = match std::fs::read_to_string(history()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        text => text?,
    };
    let mut all = parse_played(&text);
    let entry = all.entry(song.into()).or_default();
    *entry = (entry.0 + 1, now);
    std::fs::create_dir_all(history().parent().unwrap())?;
    let new = history().with_extension("new");
    std::fs::write(&new, write_played(&all))?;
    std::fs::rename(new, history())
}
