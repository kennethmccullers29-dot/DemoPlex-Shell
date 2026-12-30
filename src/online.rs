//! Music like that of an artist, from the open database ListenBrainz, which knows what people listen to one after the
//! other, with covers of the Cover Art Archive. It only gets the name of the artist, and only when the user has chosen
//! "Online contents".

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::shelf::{Entry, Kind};
use crate::songs::Info;
use crate::web;

/// A song of the web looks like one of my Music, but its path is this, the artist, the album and a number.
const HERE: &str = "web:";
const ARTISTS: usize = 22;

/// Whom to look for: the number of the artist, or else the name.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Who {
    Id(String),
    Name(String),
}

impl Who {
    pub fn of((e, info): &(Entry, Info)) -> Option<Who> {
        if let Some((artist, _)) = place(&e.path) {
            return Some(Who::Id(artist));
        }
        // A guest would not be found together with the artist.
        let name = info.artist.split(';').next().unwrap_or_default();
        let name = [" feat. ", " ft. ", " featuring "].iter().fold(name, |n, word| n.split(word).next().unwrap_or(n)).trim();
        (!name.is_empty()).then(|| Who::Name(name.to_lowercase()))
    }
}

/// The artist and album of a song of the web, or nothing for a file.
pub fn place(path: &Path) -> Option<(String, String)> {
    let mut parts = path.to_str()?.strip_prefix(HERE)?.split('\\');
    Some((parts.next()?.into(), parts.next()?.into()))
}

fn plain(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// They want to be asked at most once in a second, by all threads together.
fn ask(url: &str) -> Result<Value, String> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut wait = Duration::from_millis(1100);
    for _ in 0..6 {
        let answer = {
            let mut last = LAST.lock().unwrap();
            if let Some(t) = *last {
                std::thread::sleep(wait.saturating_sub(t.elapsed()));
            }
            let answer = web::ask("GET", url, "", &[], 16 << 20);
            *last = Some(Instant::now());
            answer?
        };
        match answer.status {
            200 => return serde_json::from_slice(&answer.body).map_err(|e| e.to_string()),
            // Too much to do just now.
            429 | 503 => wait = Duration::from_secs(answer.wait.unwrap_or(2).clamp(2, 10) as u64),
            n => return Err(format!("the server answered {n}")),
        }
    }
    Err("the server is too busy".into())
}

fn encoded(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// What is known about these songs.
fn songs(ids: &[&str]) -> Result<Value, String> {
    ask(&format!("https://api.listenbrainz.org/1/metadata/recording/?recording_mbids={}&inc=artist%20release", ids.join(",")))
}

/// The number of a song by this artist, however the name is written.
pub fn by(name: &str, found: &Value) -> Option<String> {
    let same = |a: &str| a.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let name = same(name);
    let one = found.as_array()?.iter().find(|r| r["artist_credit_name"].as_str().is_some_and(|a| same(a) == name))?;
    one["recording_mbid"].as_str().filter(|id| plain(id)).map(str::to_string)
}

/// Songs like those of the artist: the best known one of each similar artist, the most similar first, then their next
/// ones. Takes some seconds.
pub fn look(who: &Who) -> Result<Vec<(Entry, Info)>, String> {
    let id = match who {
        Who::Id(id) => id.clone(),
        Who::Name(name) => {
            // It finds songs, and one of them tells who its artist is.
            let all = ask(&format!("https://labs.api.listenbrainz.org/recording-search/json?query={}", encoded(name)))?;
            let Some(song) = by(name, &all) else { return Ok(Vec::new()) };
            match songs(&[&song])?[&song]["artist"]["artists"][0]["artist_mbid"].as_str() {
                Some(id) => id.to_string(),
                None => return Ok(Vec::new()),
            }
        }
    };
    if !plain(&id) {
        return Err("the artist has no number".into());
    }
    let near = ask(&format!("https://labs.api.listenbrainz.org/similar-artists/json?artist_mbids={id}&algorithm=session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30"))?;
    let known = ask(&format!("https://api.listenbrainz.org/1/lb-radio/artist/{id}?mode=easy&max_similar_artists=30&max_recordings_per_artist=2&pop_begin=80&pop_end=100"))?;
    let wanted = choose(&id, &near, &known);
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = wanted.iter().map(|w| w.1.as_str()).collect();
    let found = songs(&ids)?;
    Ok(albums(&wanted, &found))
}

/// The numbers of the artists and of their songs, in the order of the list.
pub fn choose(own: &str, near: &Value, known: &Value) -> Vec<(String, String)> {
    let near = near.as_array().into_iter().flatten().filter_map(|a| a["artist_mbid"].as_str());
    let rank: HashMap<&str, usize> = near.enumerate().map(|(n, id)| (id, n)).collect();
    let mut artists: Vec<(&String, &Value)> = known.as_object().into_iter().flatten().filter(|a| a.0 != own && plain(a.0)).collect();
    artists.sort_by_key(|a| rank.get(a.0.as_str()).copied().unwrap_or(usize::MAX));
    artists.truncate(ARTISTS);
    let song = |(id, songs): &(&String, &Value), n: usize| songs[n]["recording_mbid"].as_str().filter(|s| plain(s)).map(|s| (id.to_string(), s.to_string()));
    (0..2).flat_map(|n| artists.iter().filter_map(move |a| song(a, n))).collect()
}

/// The songs with the album they are on.
pub fn albums(wanted: &[(String, String)], found: &Value) -> Vec<(Entry, Info)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let one = |(n, (artist, id)): (usize, &(String, String))| {
        let r = &found[id];
        let album = r["release"]["release_group_mbid"].as_str().filter(|g| plain(g))?;
        let path = PathBuf::from(format!("{HERE}{artist}\\{album}\\{n}"));
        let title = text(&r["recording"]["name"]);
        let length = (r["recording"]["length"].as_u64().unwrap_or(0) / 1000).min(36_000) as u32;
        let info = Info { title: title.clone(), artist: text(&r["artist"]["name"]), album: text(&r["release"]["name"]), length, ..Default::default() };
        Some((Entry { path, name: title, kind: Kind::Music, size: 0, changed: 0, taken: 0 }, info))
    };
    wanted.iter().enumerate().filter_map(one).collect()
}

/// The cover of an album, if there is one.
pub fn cover(album: &str) -> Option<crate::picture::Picture> {
    let mut url = format!("https://coverartarchive.org/release-group/{album}/front-500");
    for _ in 0..6 {
        let a = web::ask("GET", &url, "", &[], 4 << 20).ok()?;
        match a.status {
            200 => return crate::picture::from_png(&a.body).ok(),
            301..=308 => url = archive(&a.other?)?,
            _ => return None,
        }
    }
    None
}

/// The covers are in the Internet Archive, on one of its many computers. Nobody else is asked, and only in secret.
pub fn archive(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split('/').next()?;
    ["archive.org", "coverartarchive.org"].iter().any(|h| host == *h || host.strip_suffix(h).is_some_and(|sub| sub.ends_with('.'))).then(|| format!("https://{rest}"))
}

/// Where the album can be listened to.
pub fn page(album: &str) -> String {
    format!("https://listenbrainz.org/album/{album}/")
}
