//! The page "my Music" of the file window, after the user's design: covers of albums, artists, genres and playlists, or
//! single songs, below a banner that shows an album or what is playing, here or in another app.

use super::*;
use crate::cube::Cube;
use crate::live::{self, Now};
use crate::media;
use crate::picture::Picture;
use crate::player::{Player, Track};
use crate::sounds::{self, Mood, Sounds};
use crate::songs::{self, Info, Library, Order as Sorting, Set, View};

/// The size of the picture with the parts of the design: the banner, the large note below it, and three icons.
pub(super) const SHEET: Vec2 = vec2(646.0, 420.0);
const BANNER: f32 = 205.0;

#[derive(Clone, Debug)]
pub enum Do {
    Show(View),
    Sort(Sorting),
    /// By the first letter, by the artist, or not at all.
    Group(Option<Sorting>),
    Genre(Option<String>),
    Mood(Option<Mood>),
    /// What is chosen, or else everything on the page.
    Play,
    /// An album from this song on.
    From(Vec<usize>, usize),
    /// Lets the small player go on with what is playing here, or play what `Play` would.
    Small,
    /// Plays what is chosen after all others.
    Queue,
    NewList,
    Add,
    Program(String),
}

pub struct Music {
    pub view: View,
    pub sort: Sorting,
    pub group: Option<Sorting>,
    pub genre: Option<String>,
    pub mood: Option<Mood>,
    pub sounds: Sounds,
    /// Of the songs that were heard.
    pub moods: HashMap<PathBuf, Mood>,
    pub like: alike::Alike,
    /// Whether covers are shown as a list, and single songs.
    pub lists: [bool; 2],
    pub banner: bool,
    /// Songs and playlists in the folder.
    pub all: Vec<Entry>,
    pub infos: Arc<std::sync::Mutex<HashMap<PathBuf, (u64, Info)>>>,
    pub lib: Library,
    /// What the page shows. Each has the same number as its entry.
    pub sets: Vec<Set>,
    /// The album that the banner shows, and what was chosen for it.
    open: Option<(PathBuf, Option<Set>)>,
    picked: Option<usize>,
    scroll: f32,
    pub player: Option<Player>,
    counted: u32,
    pub other: Option<Now>,
    orders: Option<mpsc::Sender<live::Order>>,
    pub cube: Cube,
    /// What the banner is about, when that changed, and whether it was the title of the page before.
    about: (String, f64, bool),
    /// Players for other music, with what starts them.
    pub programs: Vec<(String, String)>,
}

impl Default for Music {
    fn default() -> Self {
        Music {
            view: View::Albums,
            sort: Sorting::Name,
            group: None,
            genre: None,
            mood: None,
            sounds: Sounds::new(),
            moods: HashMap::new(),
            like: Default::default(),
            lists: [false, true],
            banner: true,
            all: Vec::new(),
            infos: Default::default(),
            lib: Library { songs: Vec::new(), lists: Vec::new(), played: HashMap::new() },
            sets: Vec::new(),
            open: None,
            picked: None,
            scroll: 0.0,
            player: None,
            counted: 0,
            other: None,
            orders: None,
            cube: Cube::default(),
            about: Default::default(),
            programs: Vec::new(),
        }
    }
}

/// What the banner shows as playing.
struct Playing {
    title: String,
    artist: String,
    album: String,
    plays: bool,
    own: bool,
}

impl Files {
    pub(super) fn music(&self) -> bool {
        matches!(self.place, Place::Music | Place::Soundslike)
    }

    /// Follows what other apps play, and looks for the known players.
    pub(super) fn start_music(&mut self) {
        if self.tunes.orders.is_some() {
            return;
        }
        self.tunes.cube.still = shell::still();
        let (to, waker) = (self.news.0.clone(), self.waker.clone());
        self.tunes.orders = Some(live::follow(move |now| {
            let ok = to.send(News::Playing(now)).is_ok();
            if let Some(w) = &waker {
                w.wake();
            }
            ok
        }));
        let to = self.news.0.clone();
        std::thread::spawn(move || {
            let known = ["Spotify", "Apple Music", "iTunes", "Media Player", "TIDAL", "Amazon Music", "YouTube Music", "foobar2000", "Winamp", "VLC media player"];
            let _ = to.send(News::Programs(apps::ids(&known.map(String::from))));
        });
    }

    /// Makes the covers or songs of the page, one entry for each.
    pub(super) fn arrange_music(&mut self) {
        let alike = self.alike();
        if alike || self.tunes.mood.is_some() {
            self.listen();
        }
        let m = &mut self.tunes;
        let infos = m.infos.lock().unwrap();
        let name = |e: &Entry| Info { title: e.path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), ..Default::default() };
        let (lists, all): (Vec<&Entry>, Vec<&Entry>) = m.all.iter().partition(|e| songs::is_list(&e.path));
        let mut all: Vec<_> = all.into_iter().map(|e| (e.clone(), infos.get(&e.path).map_or_else(|| name(e), |i| i.1.clone()))).collect();
        let lists = lists.into_iter().map(|e| (e.path.clone(), songs::read_list(&e.path))).collect();
        drop(infos);
        if let Some(mood) = m.mood {
            let heard = || m.all.iter().filter_map(|e| Some((&e.path, m.sounds.get(&e.path)?.1.as_ref()?)));
            let scale = sounds::Scale::of(heard().map(|h| h.1));
            m.moods = heard().map(|(p, s)| (p.clone(), scale.mood(s))).collect();
            if !alike {
                all.retain(|s| m.moods.get(&s.0.path) == Some(&mood));
            }
        }
        m.lib = Library { songs: all, lists, played: songs::load_played() };
        if alike {
            (m.sets, self.entries, self.groups) = Default::default();
            return self.arrange_alike();
        }
        // Its numbers are of the library before this.
        m.like.forget();
        m.sets = m.lib.sets(m.view, &self.filter.text, m.genre.as_deref(), m.sort);
        (m.open, m.picked) = (None, None);
        let entry = |s: &Set| {
            let first = s.songs.first().map(|i| &m.lib.songs[*i].0);
            Entry {
                path: s.file.clone().or(first.map(|e| e.path.clone())).unwrap_or_default(),
                name: s.name.clone(),
                kind: Kind::Music,
                size: s.songs.len() as u64,
                changed: first.map_or(0, |e| e.changed),
                taken: 0,
            }
        };
        self.entries = m.sets.iter().map(entry).collect();
        let mut groups: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
        for (i, s) in m.sets.iter().enumerate() {
            let what = match m.group {
                None => String::new(),
                Some(Sorting::Artist) if s.artist.is_empty() => "without an artist".into(),
                Some(Sorting::Artist) => format!("by {}", s.artist),
                Some(_) => match s.name.chars().next().and_then(|c| c.to_uppercase().next()) {
                    Some(c) if c.is_alphabetic() => format!("with {c}"),
                    _ => "with a number or sign".into(),
                },
            };
            groups.entry(what).or_default().push(i);
        }
        self.groups = groups
            .into_iter()
            .map(|(what, files)| Group { what: if what.is_empty() { what } else { format!("{} {what}", m.view.count(files.len())) }, files })
            .collect();
    }

    /// Draws the cover of an entry, or the note of the design if it has none. Returns where.
    pub(super) fn small_cover(&mut self, ui: &mut Ui, i: usize, to: Rect) -> Rect {
        if let Some(song) = self.tunes.sets[i].songs.first() {
            let e = self.tunes.lib.songs[*song].0.clone();
            return self.cover_at(ui, &e.path, e.changed, to);
        }
        self.note(ui, to)
    }

    /// The same for a song.
    pub(super) fn cover_at(&mut self, ui: &mut Ui, path: &Path, changed: u64, to: Rect) -> Rect {
        let shown = self.images.get(path);
        // What isn't real is the icon of the program that plays it.
        if shown.is_none_or(|s| s.real || s.image.is_none()) {
            return self.small(ui, path, changed, to).unwrap_or(to);
        }
        self.images.get_mut(path).unwrap().seen = self.frame;
        self.note(ui, to)
    }

    pub(super) fn note(&self, ui: &mut Ui, to: Rect) -> Rect {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[7], SHEET, rect(12.0, 210.0, 164.0, 164.0), to);
        }
        to
    }

    /// Why the page is empty.
    pub(super) fn no_music(&self) -> &'static str {
        match self.tunes.view {
            _ if self.tunes.mood.is_some() && self.tunes.like.hears.is_some() => "Listening to your music to find its moods\u{2026}",
            _ if self.tunes.mood.is_some() => "Nothing here has this mood.",
            _ if self.tunes.genre.is_some() => "Nothing here has this genre.",
            _ if self.tunes.all.is_empty() => "There is no music in my Music yet. Click \u{201c}Add music\u{201d} to choose some songs.",
            View::Playlists => "There are no playlists yet. Choose some music and click \u{201c}Create a playlist\u{201d}.",
            View::Played | View::Often => "Songs that you play on this page are shown here.",
            _ => "Nothing is here.",
        }
    }

    /// The files of what is chosen: all songs under a cover, but of a playlist only its own file.
    pub(super) fn chosen_songs(&self) -> Vec<PathBuf> {
        let on = |i: &usize| self.chosen.contains(&self.entries[*i].path);
        let files = |i: usize| match &self.tunes.sets[i] {
            Set { file: Some(f), .. } => vec![f.clone()],
            s => s.songs.iter().map(|n| self.tunes.lib.songs[*n].0.path.clone()).collect(),
        };
        (0..self.entries.len()).filter(on).flat_map(files).collect()
    }

    /// The songs of what is chosen, in the order of the page.
    pub(super) fn songs_of_chosen(&self) -> Vec<usize> {
        self.order().into_iter().filter(|i| self.chosen.contains(&self.entries[*i].path)).flat_map(|i| self.tunes.sets[i].songs.clone()).collect()
    }

    fn tracks(&self, songs: &[usize]) -> Vec<Track> {
        let one = |i: &usize| {
            let (e, s) = &self.tunes.lib.songs[*i];
            Track { path: e.path.clone(), title: s.title.clone(), artist: s.artist.clone(), album: s.album.clone() }
        };
        songs.iter().map(one).collect()
    }

    fn player(&mut self) -> Option<&Player> {
        if self.tunes.player.is_none() {
            let waker = self.waker.clone();
            let made = Player::new(move || {
                if let Some(w) = &waker {
                    w.wake();
                }
            });
            match made {
                Ok(p) => self.tunes.player = Some(p),
                Err(e) => self.error = Some(format!("Windows can\u{2019}t play music: {e}")),
            }
        }
        self.tunes.player.as_ref()
    }

    /// The songs that are chosen or else all of the page, and which comes first.
    fn wanted(&self) -> (Vec<usize>, usize) {
        if self.alike() {
            return (self.list_alike(), 0);
        }
        let all: Vec<usize> = self.order().into_iter().flat_map(|i| self.tunes.sets[i].songs.clone()).collect();
        let chosen = self.songs_of_chosen();
        match chosen[..] {
            [] => (all, 0),
            // One song goes on with those below it.
            [one] if self.tunes.view.single() => {
                let at = all.iter().position(|i| *i == one).unwrap_or(0);
                (all, at)
            }
            _ => (chosen, 0),
        }
    }

    pub fn music_act(&mut self, act: Do) {
        match act {
            Do::Show(v) => {
                self.tunes.view = v;
                if self.alike() {
                    self.go(Place::Music);
                }
                self.chosen.clear();
                self.scroll = 0.0;
                self.closed.clear();
                self.arrange();
            }
            Do::Sort(s) => {
                self.tunes.sort = s;
                self.arrange();
            }
            Do::Group(g) => {
                self.tunes.group = g;
                self.closed.clear();
                self.arrange();
            }
            Do::Genre(g) => {
                self.tunes.genre = g;
                self.chosen.clear();
                self.scroll = 0.0;
                self.arrange();
            }
            Do::Mood(g) => {
                self.tunes.mood = g;
                self.chosen.clear();
                self.scroll = 0.0;
                self.arrange();
            }
            Do::Play => {
                let (songs, at) = self.wanted();
                self.music_act(Do::From(songs, at));
            }
            Do::Small => {
                let now = self.tunes.player.as_ref().filter(|p| p.track().is_some());
                if let Some(p) = now.filter(|_| self.chosen.is_empty()) {
                    let (tracks, at) = p.queue();
                    media::show(&tracks, at, p.time().0);
                    p.stop();
                } else {
                    let (songs, at) = self.wanted();
                    media::show(&self.tracks(&songs), at, 0.0);
                }
            }
            Do::From(songs, at) => {
                let tracks = self.tracks(&songs);
                if let (false, Some(p)) = (tracks.is_empty(), self.player()) {
                    p.play(tracks, at);
                }
            }
            Do::Queue => {
                let tracks = self.tracks(&if self.alike() { self.list_alike() } else { self.songs_of_chosen() });
                if let (false, Some(p)) = (tracks.is_empty(), self.player()) {
                    p.add(tracks);
                }
            }
            Do::NewList => {
                match self.write_list("New Playlist", self.songs_of_chosen()) {
                    None => return,
                    Some(written) => match written {
                    Ok(file) => {
                        self.made = Some(file);
                        self.filter.text.clear();
                        (self.tunes.genre, self.tunes.mood) = (None, None);
                        self.music_act(Do::Show(View::Playlists));
                    }
                    Err(e) => self.error = Some(format!("The playlist could not be saved: {e}")),
                    },
                }
            }
            Do::Add => {
                let Some(folder) = self.known("my Music").cloned() else { return };
                let (h, past) = (self.hwnd, self.past.clone());
                shell::aside(move || {
                    let songs = shell::pick_songs(h);
                    if songs.is_empty() {
                        return;
                    }
                    if let Err(e) = shell::work(h, &Job::Copy(songs, folder), &past) {
                        eprintln!("can't add music: {e}");
                    }
                });
            }
            Do::Program(id) => apps::open(&format!("shell:AppsFolder\\{id}")),
        }
    }

    /// Writes a playlist into my Music, if there is such a folder.
    pub(super) fn write_list(&self, name: &str, songs: Vec<usize>) -> Option<std::io::Result<PathBuf>> {
        let one = |i: usize| {
            let (e, s) = &self.tunes.lib.songs[i];
            (e.path.clone(), if s.artist.is_empty() { s.title.clone() } else { format!("{} - {}", s.artist, s.title) }, s.length)
        };
        Some(songs::write_list(self.known("my Music")?, name, &songs.into_iter().map(one).collect::<Vec<_>>()))
    }

    /// What plays here, or else in another app. The one that can be heard comes first.
    fn playing(&self) -> Option<Playing> {
        let own = self.tunes.player.as_ref().and_then(|p| Some((p.track()?, p.plays())));
        let own = own.map(|(t, plays)| Playing { title: t.title, artist: t.artist, album: t.album, plays, own: true });
        let other = self.tunes.other.as_ref().map(|n| Playing { title: n.title.clone(), artist: n.artist.clone(), album: n.album.clone(), plays: n.plays, own: false });
        match (own, other) {
            // Windows also tells about our own player.
            (Some(a), Some(b)) if !a.plays && b.plays && a.title != b.title => Some(b),
            (Some(a), _) => Some(a),
            (_, b) => b,
        }
    }

    pub(super) fn plays_now(&self, path: &Path) -> bool {
        self.tunes.player.as_ref().and_then(|p| p.track()).is_some_and(|t| t.path == path)
    }

    /// The left column of this page. Returns where it ends.
    pub(super) fn left_of_music(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        let alike = self.alike();
        if let Some(f) = self.unfold(ui, "enjoy ", if alike { "soundslike" } else { "music" }, if alike { 15.0 } else { 16.5 }, x, &mut y) {
            y += 23.0;
            let some = !self.chosen.is_empty();
            let mut tasks = vec![("Play", 0.0, Act::Music(Do::Play)), ("Add music", 1.0, Act::Music(Do::Add))];
            // The web tells which music there is, but doesn't have it to play.
            let web = alike && self.tunes.like.of_web();
            if web {
                tasks[0] = ("Listen on the web", 0.0, Act::Alike(alike::Do::Web));
            }
            tasks.push(("Open Media Player", -1.0, Act::Music(Do::Small)));
            if some || alike && !web {
                tasks.push(("Add to currently playing", 2.0, Act::Music(Do::Queue)));
            }
            if alike && self.tunes.like.online {
                // A playlist of files.
            } else if alike {
                tasks.push(("Save this list", -1.0, Act::Alike(alike::Do::Save)));
            } else {
                tasks.push(("Create a playlist", -1.0, Act::Music(Do::NewList)));
                tasks.push(("Find songs like this one", -1.0, Act::Alike(alike::Do::Open)));
            }
            tasks.extend(self.known("my Music").map(|p| ("View as folder", -1.0, Act::Go(Place::Folder(p.clone())))));
            if self.can_undo() {
                tasks.push(("Undo", -1.0, Act::Undo));
            }
            for (n, (name, icon, act)) in tasks.into_iter().enumerate() {
                if let (true, Some(a)) = (icon >= 0.0, self.art) {
                    look::part(&mut ui.painter(), a[7], SHEET, rect(205.0 + 24.0 * icon, 221.0 + 21.0 * icon, 16.0, 16.0), rect(x, y - 8.0, 16.0, 16.0));
                }
                if self.words(ui, Id::new(("music", n)), name, "", x + 22.0, y, false) {
                    acts.push(act);
                }
                y += 21.0;
            }
            self.folded(ui, f, &mut y);
        }
        y += 6.0;
        let grey = |ui: &mut Ui, text: &str, y: f32| look::line(ui, text, 10.8, Weight::Regular, GREY, x + 4.0, y);
        grey(ui, "Search my music for:", y);
        let r = self.field(ui, x, y + 8.0, 130.0);
        let mut text = self.filter.text.clone();
        self.edit(ui, "filter", &mut text, "", r, 10.8, 0);
        if text != self.filter.text {
            acts.push(Act::Filter(Filter { text, ..self.filter.clone() }));
        }
        y += 49.0;
        grey(ui, "Show music by:", y);
        y += 19.0;
        for v in View::ALL {
            let on = v == self.tunes.view && !alike;
            // The first of these words is grey as well, and bold when it is on.
            let (light, deep) = if on { ("", v.word()) } else { (v.word(), "") };
            if self.words(ui, Id::new(("view", v.word())), light, deep, x + 7.0, y, on) {
                acts.push(Act::Music(Do::Show(v)));
            }
            y += 19.0;
        }
        y += 6.0;
        grey(ui, "Find music by:", y);
        let mood = self.tunes.mood;
        if let Some(at) = self.dropdown(ui, "Mood", mood.map_or("any mood", Mood::word), x, y + 10.0) {
            let one = |m: Option<Mood>| Item { on: m == mood, ..item(m.map_or("any mood", Mood::word), Act::Music(Do::Mood(m))) };
            acts.push(Act::Menu(at, [vec![one(None), split()], Mood::ALL.map(|m| one(Some(m))).into()].concat()));
        }
        y += 27.0;
        let genre = self.tunes.genre.clone();
        if let Some(at) = self.dropdown(ui, "Genre", genre.as_deref().unwrap_or("any genre"), x, y + 10.0) {
            let one = |name: &str, g: Option<String>| Item { on: g == genre, ..item(name, Act::Music(Do::Genre(g))) };
            let mut items = vec![one("any genre", None), split()];
            items.extend(self.tunes.lib.genres().into_iter().map(|g| one(&g.clone(), Some(g))));
            acts.push(Act::Menu(at, items));
        }
        if let Some((left, all)) = self.tunes.like.hears {
            grey(ui, &format!("Listening: {} of {all}\u{2026}", all - left), y + 43.0);
            y += 18.0;
        }
        y += 52.0;
        if !self.tunes.programs.is_empty() {
            if let Some(f) = self.unfold(ui, "music ", "programs", 16.5, x, &mut y) {
                y += 22.0;
                for (name, id) in self.tunes.programs.clone() {
                    if self.words(ui, Id::new(("program", &id)), &name, "", x + 22.0, y, false) {
                        acts.push(Act::Music(Do::Program(id)));
                    }
                    y += 19.0;
                }
                self.folded(ui, f, &mut y);
            }
        }
        y
    }

    /// The album that belongs to what was chosen last.
    fn open_set(&mut self) -> Option<Set> {
        let last = self.last.as_ref().filter(|p| self.chosen.contains(*p)).or(self.chosen.first())?.clone();
        if self.tunes.open.as_ref().is_none_or(|o| o.0 != last) {
            let i = self.entries.iter().position(|e| e.path == last)?;
            let m = &mut self.tunes;
            let set = if m.view.single() {
                let song = m.sets[i].songs[0];
                m.picked = Some(song);
                m.lib.sets(View::Albums, "", None, Sorting::Name).into_iter().find(|s| s.songs.contains(&song))
            } else {
                m.picked = None;
                Some(m.sets[i].clone())
            };
            m.scroll = 0.0;
            m.open = Some((last, set));
        }
        self.tunes.open.as_ref()?.1.clone()
    }

    /// The slab of glass with the cover, or with the note if there is none.
    fn cover(&mut self, ui: &mut Ui, key: String, from: Option<PathBuf>, given: Vec<u8>, at: Vec2) {
        if self.tunes.about.0 != key {
            self.tunes.about = (key.clone(), ui.ctx.time, self.tunes.about.0.is_empty());
            if from.is_none() && given.is_empty() {
                self.tunes.cube.show(ui.ctx, None);
            } else {
                let (to, waker) = (self.news.0.clone(), self.waker.clone());
                shell::aside(move || {
                    let cover = from.map_or_else(|| picture::from_png(&given).ok(), |p| picture::from_path(&p, 512, SIIGBF_THUMBNAILONLY));
                    let _ = to.send(News::Tile(key, cover.filter(|c| c.width.min(c.height) > 0).map(|c| c.square(256))));
                    if let Some(w) = waker {
                        w.wake();
                    }
                });
            }
        }
        let opacity = std::mem::replace(&mut ui.opacity, 1.0);
        self.tunes.cube.draw(ui, at);
        ui.opacity = opacity;
    }

    pub(super) fn take_tile(&mut self, ctx: &Context, key: String, cover: Option<Picture>) {
        if key == self.tunes.about.0 {
            self.tunes.cube.show(ctx, cover.as_ref());
        }
    }

    /// The songs that were counted since are in the history now.
    pub(super) fn follow_player(&mut self) {
        let counts = self.tunes.player.as_ref().map_or(0, |p| p.counts());
        if counts != self.tunes.counted {
            self.tunes.counted = counts;
            if self.music() && matches!(self.tunes.view, View::Played | View::Often) {
                self.arrange();
            }
        }
    }

    /// The banner of the design. Returns how high it is.
    pub(super) fn banner(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) -> f32 {
        let Some(a) = self.art else { return 0.0 };
        let o = area.min;
        let whole = ui.clip;
        ui.clip = Rect { min: o, max: vec2(area.max.x + 20.0, area.max.y) }.intersect(whole);
        let playing = self.playing();
        let set = self.open_set();
        // The parts come one after another, as in the video of 2002: the swoosh is wiped in from the left.
        let time = ui.ctx.time;
        let opacity = ui.opacity;
        let age = (time - self.tunes.about.1).min(self.tunes.cube.age(time) as f64) as f32;
        let part = |from: f32, long: f32| ((age - from) / long).clamp(0.0, 1.0);
        let home = set.is_none() && playing.is_none();
        let swoosh = if home { part(0.05, 0.25) } else if self.tunes.about.2 { 1.0 - part(0.0, 0.35) } else { 0.0 };
        if swoosh > 0.0 {
            let mut p = ui.painter();
            let wide = if home { 900.0 * part(0.05, 0.9) } else { 900.0 };
            let wipe = Rect { min: o - vec2(40.0, 40.0), max: vec2(o.x + wide, o.y + 260.0) };
            let mask = p.add_mask(wipe, 0.0, false, rust_glass::paint::Feather { right: 240.0, ..Default::default() });
            p.opacity = opacity * swoosh;
            p.with_mask(mask, |p| look::part(p, a[7], SHEET, rect(0.0, 0.0, 646.0, 206.0), rect(o.x, o.y, 646.0, 206.0)));
        }
        let come = part(0.4, 0.35);
        let at = o;
        let x = o.x + 226.0 - 14.0 * (1.0 - come) * (1.0 - come);
        let room = (area.max.x - x - 6.0).max(60.0);
        let strip = playing.is_some();
        let line = |ui: &mut Ui, text: &str, size: f32, w: Weight, color: Color, y: f32| {
            let l = look::fit(ui, text, &TextStyle::new(size).weight(w), room);
            ui.painter().text(vec2(x, (o.y + y - l.size.y / 2.0).round()), &l, color);
        };
        let title = if home { come } else if self.tunes.about.2 { 1.0 - part(0.0, 0.25) } else { 0.0 };
        if title > 0.0 {
            ui.opacity = opacity * title;
            look::line(ui, "Windows", 12.0, Weight::Regular, Color::hex(0x126AD6), x - 9.0, o.y + 39.0);
            let w = look::line(ui, "my ", 31.0, Weight::Regular, Color::hex(0x5C9EEA), x, o.y + 60.0);
            look::line(ui, "Music", 31.0, Weight::Regular, Color::hex(0x2466BD), x + w, o.y + 60.0);
        }
        ui.opacity = opacity * come;
        if let Some(set) = set {
            let cover = set.songs.first().map(|i| self.tunes.lib.songs[*i].0.path.clone());
            self.cover(ui, cover.as_ref().map_or("none".into(), |c| c.to_string_lossy().into_owned()), cover, Vec::new(), at);
            line(ui, &set.name, 16.5, Weight::Medium, DEEP, 20.0);
            let length: u32 = set.songs.iter().map(|i| self.tunes.lib.songs[*i].1.length).sum();
            let count = format!("{} {}, {}", set.songs.len(), Kind::Music.word(set.songs.len()), songs::time(length));
            line(ui, &if set.artist.is_empty() { count } else { format!("{}  \u{2013}  {count}", set.artist) }, 10.8, Weight::Regular, LIGHT, 39.0);
            self.numbered(ui, &set, Rect { min: vec2(x - 6.0, o.y + 50.0), max: vec2(x + room, o.y + if strip { 158.0 } else { 198.0 }) }, acts);
        } else if let Some(p) = &playing {
            let path = self.tunes.player.as_ref().and_then(|p| p.track()).filter(|_| p.own).map(|t| t.path);
            let given = self.tunes.other.as_ref().filter(|_| !p.own).map_or(Vec::new(), |o| o.cover.clone());
            let key = path.as_ref().map_or_else(|| format!("{} {} {}", p.title, p.artist, given.len()), |p| p.to_string_lossy().into_owned());
            self.cover(ui, key, path, given, at);
            line(ui, if p.plays { "now playing" } else { "paused" }, 10.8, Weight::Regular, LIGHT, 48.0);
            line(ui, &p.title, 22.0, Weight::Medium, DEEP, 73.0);
            line(ui, &p.artist, 13.0, Weight::Regular, NAME, 99.0);
            line(ui, &p.album, 10.8, Weight::Regular, GREY, 118.0);
        } else {
            self.cover(ui, String::new(), None, Vec::new(), at);
            for (word, dx, from, act, late) in [("Play", 2.0, 404.0, Do::Play, 1.0), ("Add", 106.0, 612.0, Do::Add, 1.15)] {
                let up = part(late, 0.25);
                ui.opacity = opacity * up;
                let b = rect(x + dx, o.y + 85.0 - 9.0 * (1.0 - up) * (1.0 - up), 58.0, 66.0);
                let r = look::press(ui, Id::new(("big", word, "music")), &format!("{word} music"), b);
                self.list_part(ui, rect(from, 229.0, 48.0, 48.0), rect(b.min.x, b.min.y, 48.0, 48.0));
                let color = if r.hovered { LIGHT } else { Color::hex(0x185CAF) };
                let w = look::line(ui, word, 10.8, Weight::Bold, color, b.min.x - 4.0, b.min.y + 55.0);
                look::line(ui, " music", 10.8, Weight::Regular, color, b.min.x - 4.0 + w, b.min.y + 55.0);
                ui.focus_ring(r.id, b, 3.0);
                if r.clicked {
                    acts.push(Act::Music(act));
                }
            }
        }
        ui.opacity = opacity;
        if let Some(p) = playing {
            self.strip(ui, vec2(o.x + 218.0, o.y + 165.0), area.max.x - 8.0, &p, self.chosen.is_empty());
        }
        ui.clip = whole;
        BANNER
    }

    /// The songs of an album with their numbers, as in 2002.
    fn numbered(&mut self, ui: &mut Ui, set: &Set, b: Rect, acts: &mut Vec<Act>) {
        let whole = ui.clip;
        ui.clip = b.intersect(whole);
        let tall = set.songs.len() as f32 * 16.0;
        let wheel = ui.scroll_wheel(Id::new("songs"), b, false, true).y;
        self.tunes.scroll = (self.tunes.scroll - wheel).clamp(0.0, (tall - b.height()).max(0.0));
        for (n, i) in set.songs.iter().enumerate() {
            let row = rect(b.min.x, b.min.y + n as f32 * 16.0 - self.tunes.scroll, b.width(), 16.0);
            if !row.intersects(&b) {
                continue;
            }
            let (e, s) = self.tunes.lib.songs[*i].clone();
            let now = self.plays_now(&e.path);
            let r = look::press(ui, Id::new(("numbered", n)), &format!("{} \u{2013} double-click to play", s.title), row);
            if r.hovered || self.tunes.picked == Some(*i) {
                ui.painter().fill(row, 3.0, LIGHT.alpha(if r.hovered { 0.16 } else { 0.24 }));
            }
            let color = if now { DEEP } else { GREY };
            let weight = if now { Weight::Bold } else { Weight::Medium };
            let c = row.center().y;
            let l = ui.layout_text(&(n + 1).to_string(), &TextStyle::new(10.5).weight(weight));
            ui.painter().text(vec2(row.min.x + 20.0 - l.size.x, (c - l.size.y / 2.0).round()), &l, color);
            let l = look::fit(ui, &s.title, &TextStyle::new(10.5).weight(weight), row.width() - 82.0);
            ui.painter().text(vec2(row.min.x + 30.0, (c - l.size.y / 2.0).round()), &l, color);
            let l = ui.layout_text(&songs::time(s.length), &TextStyle::new(10.5));
            ui.painter().text(vec2(row.max.x - 10.0 - l.size.x, (c - l.size.y / 2.0).round()), &l, LIGHT);
            ui.focus_ring(r.id, row, 3.0);
            if r.clicked {
                self.tunes.picked = Some(*i);
            }
            if r.double_clicked {
                acts.push(Act::Music(Do::From(set.songs.clone(), n)));
            }
        }
        ui.clip = whole;
    }

    /// The buttons of the player in the sidebar, with the song, unless it is `titled`, and how far it is.
    fn strip(&mut self, ui: &mut Ui, at: Vec2, end: f32, p: &Playing, titled: bool) {
        self.player_part(ui, rect(0.0, 548.0, 107.0, 34.0), rect(at.x, at.y, 107.0, 34.0));
        if p.plays && let Some(a) = self.art {
            ui.painter().image(rect(at.x + 2.0, at.y, 36.0, 36.0), 0.0, a[6], rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            for x in [16.5, 23.5] {
                ui.painter().fill(Rect::from_center_size(at + vec2(x, 17.5), vec2(4.0, 11.0)), 0.5, Color::hex(0xF0F0F0));
            }
        }
        for (label, x, size, order) in [
            (if p.plays { "Pause" } else { "Play" }, 20.0, 24.0, live::Order::PlayOrPause),
            ("Stop", 46.5, 15.0, live::Order::Stop),
            ("Previous", 68.5, 15.0, live::Order::Back),
            ("Next", 88.5, 15.0, live::Order::Forward),
        ] {
            let b = Rect::from_center_size(at + vec2(x, 17.5), Vec2::splat(size));
            let r = look::press(ui, Id::new(("strip", x as u32)), label, b);
            ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.2) } else { Color::white(0.25 * r.hovered as u8 as f32) });
            ui.focus_ring(r.id, b, Corner::Capsule);
            if !r.clicked {
                continue;
            }
            match (&self.tunes.player, &self.tunes.orders) {
                (Some(own), _) if p.own => match order {
                    live::Order::PlayOrPause => own.toggle(),
                    live::Order::Stop => own.stop(),
                    live::Order::Back => own.previous(),
                    live::Order::Forward => own.step(1),
                },
                (_, Some(to)) => _ = to.send(order),
                _ => {}
            }
            ui.ctx.request_repaint();
        }
        let x = at.x + 116.0;
        let room = (end - x).min(270.0);
        if room < 60.0 {
            return;
        }
        let own = self.tunes.player.as_ref().filter(|_| p.own);
        let note = match own {
            Some(o) => o.error().unwrap_or_else(|| match o.left() {
                0 => String::new(),
                n => format!("{n} more"),
            }),
            None => "in another app".into(),
        };
        // The banner may already tell the title.
        let words = if titled || own.is_some_and(|o| o.error().is_some()) {
            note
        } else if note.is_empty() {
            p.title.clone()
        } else {
            format!("{}  \u{2013}  {note}", p.title)
        };
        let l = look::fit(ui, &words, &TextStyle::new(10.5).weight(Weight::Medium), room);
        let y = at.y + if own.is_some() { 9.0 } else { 17.5 };
        ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, NAME);
        let Some(own) = own else { return };
        let (now, length) = own.time();
        let bar = rect(x, at.y + 22.0, room - 78.0, 5.0);
        let r = ui.interact(Id::new("where"), bar.expand2(vec2(0.0, 5.0)), Sense::Click);
        if let Some(n) = ui.access(r.id, Role::Slider, bar) {
            n.label("Position in the song");
        }
        let part = if length > 0.0 { (now / length).clamp(0.0, 1.0) } else { 0.0 };
        let mut painter = ui.painter();
        painter.fill(bar, Corner::Capsule, Color::white(0.8));
        painter.stroke(bar, Corner::Capsule, 1.0, LIGHT.alpha(0.6));
        painter.gradient(rect(bar.min.x, bar.min.y, (bar.width() * part).max(5.0), 5.0), Corner::Capsule, Color::hex(0x7DB6F7), Color::hex(0x2F74C8), vec2(0.0, 1.0));
        if let (true, true, Some(p)) = (r.clicked, length > 0.0, ui.ctx.input.pointer) {
            own.seek((p.x - bar.min.x) / bar.width() * length);
            ui.ctx.request_repaint();
        }
        let time = format!("{} / {}", songs::time(now as u32), songs::time(length as u32));
        look::line(ui, &time, 10.0, Weight::Regular, GREY, bar.max.x + 8.0, bar.center().y);
        if p.plays {
            ui.ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    /// How many songs are under a cover, on the glass strip of the design.
    pub(super) fn plate(&self, ui: &mut Ui, cover: Rect, songs: usize) {
        if songs < 2 || cover.width() < 40.0 {
            return;
        }
        let high = (cover.height() * 0.29).clamp(13.0, 20.0);
        let b = Rect { min: vec2(cover.min.x + 1.0, cover.max.y - high - 1.0), max: cover.max - vec2(1.0, 1.0) };
        let l = ui.layout_text(&format!("{songs} songs"), &TextStyle::new(high * 0.66).weight(Weight::Bold));
        let mut p = ui.painter();
        p.gradient(b, 1.5, Color::hex(0x86B3EA).alpha(0.72), Color::hex(0x4C78C0).alpha(0.72), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 1.5, 1.0, Color::hex(0x2C5594).alpha(0.8));
        look::shaded(&mut p, &l, vec2((b.center().x - l.size.x / 2.0).round(), (b.center().y - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
    }

    /// Artist, album and length of an entry, for the list.
    pub(super) fn columns(&self, i: usize) -> [String; 3] {
        let (m, set) = (&self.tunes, &self.tunes.sets[i]);
        let length = songs::time(set.songs.iter().map(|n| m.lib.songs[*n].1.length).sum());
        let second = match set.songs[..] {
            [one] if m.view.single() => m.lib.songs[one].1.album.clone(),
            _ => format!("{} {}", set.songs.len(), Kind::Music.word(set.songs.len())),
        };
        [set.artist.clone(), second, length]
    }
}
