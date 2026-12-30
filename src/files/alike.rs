//! "Soundslike" of my Music, after the original demo: what is chosen stands in the middle, and around it is the music
//! that sounds like it, the nearer the more alike. All of it is a list of a length that the user sets, to play or save.

use super::*;
use crate::sounds::{self, Sound};
use crate::online::{self, Who};
use crate::picture::Picture;
use crate::songs::{self, Info, View};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

pub const TITLE: &str = "Soundslike";
const ONLINE: &str = "Online contents";
/// How large the picture of 2002 is, from the middle of the cover in the middle, and that cover.
const ROOM: Rect = Rect { min: vec2(-385.0, -236.0), max: vec2(385.0, 398.0) };
const MIDDLE: f32 = 187.0;
/// Where the covers are around it, and how large, as in that picture.
const SPOTS: [(f32, f32, f32); 21] = [
    (158.0, -12.0, 96.0), (-158.0, -9.0, 96.0), (0.0, -159.0, 96.0), (0.0, 250.0, 80.0),
    (255.0, -2.0, 75.0), (-256.0, -7.0, 75.0), (-233.0, 84.0, 75.0), (-204.0, -164.0, 66.0), (185.0, 167.0, 59.0),
    (-264.0, 209.0, 48.0), (-303.0, 151.0, 48.0), (273.0, 219.0, 44.0), (254.0, 270.0, 46.0), (276.0, -144.0, 40.0), (248.0, -182.0, 37.0), (212.0, -205.0, 37.0), (366.0, 16.0, 31.0),
    (-265.0, 342.0, 19.0), (-288.0, 326.0, 19.0), (-310.0, 298.0, 17.0), (-325.0, 278.0, 15.0),
];
const PILL: Rect = Rect { min: vec2(-208.0, 351.0), max: vec2(208.0, 388.0) };

#[derive(Clone, Debug)]
pub enum Do {
    /// Opens the page for what is chosen, or else for what plays.
    Open,
    /// Puts these songs in the middle.
    Middle(Vec<PathBuf>),
    From(View),
    /// Asks the web for what is like the artist in the middle.
    Online,
    /// Opens the album in the middle on the web.
    Web,
    /// Whether the length is told in songs.
    Songs(bool),
    Save,
}

/// The window that asks for the name of the list.
pub struct Saving {
    pub name: String,
    error: Option<String>,
}

pub struct Alike {
    pub middle: Vec<PathBuf>,
    from: View,
    pub online: bool,
    /// What was in the middle before albums of the web were.
    home: Vec<PathBuf>,
    /// While online: the songs of the middle, and then what the web knows.
    pool: Vec<(Entry, Info)>,
    /// The artists that were asked for, and what came back.
    pub asked: HashMap<Who, Option<Result<Vec<(Entry, Info)>, String>>>,
    /// Of albums of the web: a large and a small picture. Nothing if there is none, or not yet.
    pub web: HashMap<String, Option<[ImageId; 2]>>,
    songs: bool,
    /// In seconds, and in songs.
    pub long: (f32, f32),
    /// Everything that could be in the list, the nearest first, and how much of it is.
    all: Vec<usize>,
    pub count: usize,
    /// The list, and its covers: the middle, then each album once. A cover has a file it is known by, the files that come
    /// into the middle with it, and its songs in the list.
    list: Vec<usize>,
    covers: Vec<(PathBuf, Vec<PathBuf>, Vec<usize>)>,
    /// Where each cover is on its way, how large, and how much of it is there.
    places: HashMap<PathBuf, (Vec2, f32, f32)>,
    pub saving: Option<Saving>,
    said: String,
    /// The songs that are left to be heard and how many there were, while that goes on.
    pub hears: Option<(usize, usize)>,
    sorted: f64,
}

impl Default for Alike {
    fn default() -> Self {
        Alike { middle: Vec::new(), from: View::Songs, online: false, home: Vec::new(), pool: Vec::new(), asked: HashMap::new(), web: HashMap::new(), songs: false, long: (80.0 * 60.0, 20.0), all: Vec::new(), count: 0, list: Vec::new(), covers: Vec::new(), places: HashMap::new(), saving: None, said: String::new(), hears: None, sorted: 0.0 }
    }
}

impl Alike {
    pub fn forget(&mut self) {
        (self.all, self.list, self.covers, self.count) = Default::default();
    }

    /// Whether the middle is an album of the web.
    pub fn of_web(&self) -> bool {
        self.middle.first().is_some_and(|p| online::place(p).is_some())
    }
}

/// Asks for the music, and then for the covers of its albums.
fn fetch(who: Who, mut have: HashSet<String>, to: mpsc::Sender<News>, waker: Option<Waker>) {
    let tell = |news| to.send(news).is_ok_and(|_| {
        waker.iter().for_each(|w| w.wake());
        true
    });
    let found = online::look(&who);
    // The nearest first.
    let albums: Vec<String> = found.iter().flatten().filter_map(|s| Some(online::place(&s.0.path)?.1)).filter(|a| have.insert(a.clone())).collect();
    tell(News::Online(who, found));
    let next = std::sync::Mutex::new(albums.into_iter());
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                loop {
                    let Some(album) = next.lock().unwrap().next() else { return };
                    let cover = online::cover(&album);
                    if !tell(News::Cover(album, cover)) {
                        return;
                    }
                }
            });
        }
    });
}

/// "1 hr 20 min"
fn hours(seconds: u32) -> String {
    match (seconds.div_ceil(60) / 60, seconds.div_ceil(60) % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} hr"),
        (h, m) => format!("{h} hr {m} min"),
    }
}

fn source(v: View) -> &'static str {
    match v {
        View::Often => "Played often",
        View::Added => "Newly added",
        _ => "My Music",
    }
}

impl Files {
    pub(super) fn alike(&self) -> bool {
        self.place == Place::Soundslike
    }

    /// The songs that the numbers of the page stand for.
    fn pool(&self) -> &[(Entry, Info)] {
        if self.tunes.like.online { &self.tunes.like.pool } else { &self.tunes.lib.songs }
    }

    /// Puts what the web knows around the middle, or asks for it.
    fn arrange_online(&mut self) {
        if !self.tunes.like.of_web() {
            let songs = &self.tunes.lib.songs;
            self.tunes.like.pool = self.middle_in(songs).into_iter().map(|i| songs[i].clone()).collect();
        }
        let like = &mut self.tunes.like;
        like.pool.retain(|s| like.middle.contains(&s.0.path));
        let n = like.pool.len();
        if let Some(who) = like.pool.first().and_then(Who::of) {
            match like.asked.get(&who) {
                Some(Some(Ok(found))) => like.pool.extend(found.iter().filter(|s| !like.middle.contains(&s.0.path)).cloned()),
                Some(_) => {}
                None => {
                    like.asked.insert(who.clone(), None);
                    let (to, waker) = (self.news.0.clone(), self.waker.clone());
                    let have: HashSet<String> = like.web.keys().cloned().collect();
                    // Tests don't ask anybody.
                    if !cfg!(test) {
                        std::thread::spawn(move || fetch(who, have, to, waker));
                    }
                }
            }
        }
        let like = &mut self.tunes.like;
        like.all = (n..like.pool.len()).collect();
        self.cut();
    }

    pub fn take_online(&mut self, who: Who, found: Result<Vec<(Entry, Info)>, String>) {
        self.tunes.like.asked.insert(who, Some(found));
        if self.alike() && self.tunes.like.online {
            self.arrange();
        }
    }

    pub fn take_cover(&mut self, ctx: &mut Context, album: String, cover: Option<Picture>) {
        let images = cover.map(|p| [p.square(384).upload(ctx), p.square(120).upload(ctx)]);
        if let Some(Some(old)) = self.tunes.like.web.insert(album, images) {
            old.into_iter().for_each(|i| ctx.remove_image(i));
        }
    }

    /// What is told about the web above the line.
    fn web_words(&self) -> String {
        let Some(first) = self.tunes.like.pool.first().filter(|_| self.tunes.like.online) else { return String::new() };
        let by = &first.1.artist;
        match Who::of(first).and_then(|w| self.tunes.like.asked.get(&w)) {
            None => "This doesn\u{2019}t say who it is by, so the web can\u{2019}t be asked.".into(),
            Some(None) => format!("Asking ListenBrainz for music like {by}\u{2026}"),
            Some(Some(Err(e))) => format!("Nothing came from the web: {e}"),
            Some(Some(Ok(all))) if all.is_empty() => format!("The web knows nothing like {by}."),
            Some(Some(Ok(_))) => "From ListenBrainz and the Cover Art Archive".into(),
        }
    }

    /// Listens to the songs that weren't heard yet, those in the middle first. It only takes what other programs leave.
    pub(super) fn listen(&mut self) {
        let m = &mut self.tunes;
        if m.like.hears.is_some() {
            return;
        }
        if m.sounds.is_empty() {
            m.sounds = sounds::load();
        }
        let mut left: Vec<(PathBuf, u64)> = m.all.iter().filter(|e| !songs::is_list(&e.path) && m.sounds.get(&e.path).is_none_or(|s| s.0 != e.changed)).map(|e| (e.path.clone(), e.changed)).collect();
        if left.is_empty() {
            return;
        }
        left.sort_by_key(|l| !m.like.middle.contains(&l.0));
        m.like.hears = Some((left.len(), left.len()));
        let (to, waker) = (self.news.0.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let next = std::sync::atomic::AtomicUsize::new(0);
            let heard = std::sync::Mutex::new(sounds::Sounds::new());
            let keep = |heard: sounds::Sounds| sounds::keep(heard).unwrap_or_else(|e| eprintln!("can't remember how songs sound: {e}"));
            std::thread::scope(|s| {
                for _ in 0..2 {
                    s.spawn(|| {
                        // SAFETY: plain calls for this thread.
                        unsafe {
                            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                        }
                        while let Some((path, changed)) = left.get(next.fetch_add(1, Ordering::Relaxed)) {
                            // One that is only in the cloud isn't brought here for this.
                            let here = path.metadata().is_ok_and(|m| !crate::photos::away(&m));
                            let sound = if here { crate::spectrum::sample(path).inspect_err(|e| eprintln!("can't listen to a song: {e}")).ok().and_then(|b| Sound::of(&b)) } else { None };
                            let mut all = heard.lock().unwrap();
                            all.insert(path.clone(), (*changed, sound));
                            if all.len() >= 100 {
                                keep(std::mem::take(&mut all));
                            }
                            drop(all);
                            if to.send(News::Heard(path.clone(), *changed, sound)).is_err() {
                                return;
                            }
                            if let Some(w) = &waker {
                                w.wake();
                            }
                        }
                    });
                }
            });
            keep(heard.into_inner().unwrap());
        });
    }

    pub(super) fn take_sound(&mut self, ctx: &Context, path: PathBuf, changed: u64, sound: Option<Sound>) {
        let m = &mut self.tunes;
        m.sounds.insert(path, (changed, sound));
        if let Some(h) = &mut m.like.hears {
            h.0 -= 1;
            let done = h.0 == 0;
            if done {
                m.like.hears = None;
            }
            // The covers don't run around all the time meanwhile.
            if (done || ctx.time > m.like.sorted + 1.0) && (self.alike() || self.place == Place::Music && self.tunes.mood.is_some()) {
                self.tunes.like.sorted = ctx.time;
                self.arrange();
            }
        }
    }

    /// Sorts the music for the page. The library is new.
    pub(super) fn arrange_alike(&mut self) {
        let m = &mut self.tunes;
        let from: Vec<usize> = m.lib.sets(m.like.from, &self.filter.text, m.genre.as_deref(), songs::Order::Name).into_iter().flat_map(|s| s.songs).collect();
        let mut from = from;
        if let Some(mood) = m.mood {
            from.retain(|i| m.moods.get(&m.lib.songs[*i].0.path) == Some(&mood));
        }
        let mut middle = self.middle_in(&self.tunes.lib.songs);
        if middle.is_empty() && !self.tunes.like.of_web() {
            // What is played most, or else the first album that has a name.
            let m = &self.tunes;
            let first = m.lib.sets(View::Often, "", None, songs::Order::Name).into_iter().next().and_then(|s| s.songs.first().copied());
            let first = first.or_else(|| (0..m.lib.songs.len()).find(|i| !m.lib.songs[*i].1.album.is_empty())).or((!m.lib.songs.is_empty()).then_some(0));
            if let Some(i) = first {
                self.tunes.like.middle = self.album_of(i, &self.tunes.lib.songs);
                middle = self.middle_in(&self.tunes.lib.songs);
            }
        }
        if self.tunes.like.online {
            return self.arrange_online();
        }
        let m = &mut self.tunes;
        m.like.all = sounds::alike(&m.lib.songs, &m.sounds, &middle, &from);
        self.cut();
    }

    /// The songs in the middle, as numbers.
    fn middle(&self) -> Vec<usize> {
        self.middle_in(self.pool())
    }

    fn middle_in(&self, songs: &[(Entry, Info)]) -> Vec<usize> {
        let at: HashMap<&PathBuf, usize> = songs.iter().enumerate().map(|(i, s)| (&s.0.path, i)).collect();
        self.tunes.like.middle.iter().filter_map(|p| at.get(p).copied()).collect()
    }

    /// The files of the album of this song.
    fn album_of(&self, i: usize, songs: &[(Entry, Info)]) -> Vec<PathBuf> {
        let key = sounds::album(&songs[i]);
        let mut all: Vec<_> = songs.iter().filter(|s| sounds::album(s) == key).collect();
        all.sort_by_key(|s| s.1.track);
        all.into_iter().map(|s| s.0.path.clone()).collect()
    }

    /// Takes as many of the songs as the user wants.
    fn cut(&mut self) {
        let (middle, pool, like) = (self.middle(), self.pool(), &self.tunes.like);
        let mut time = middle.first().map_or(0, |i| pool[*i].1.length) as f32;
        let count = if like.songs {
            (like.long.1 as usize).saturating_sub(1).min(like.all.len())
        } else {
            like.all.iter().take_while(|i| {
                time += pool[**i].1.length as f32;
                time <= like.long.0 + 30.0
            }).count()
        };
        self.tunes.like.count = count;
        self.tunes.like.said.clear();
        let like = &self.tunes.like;
        let list: Vec<usize> = middle.iter().take(1).chain(&like.all[..like.count]).copied().collect();
        let songs = self.pool();
        let mut covers = Vec::new();
        let mut at: HashMap<sounds::Key, usize> = HashMap::new();
        if let Some(i) = middle.first() {
            let album = self.album_of(*i, songs);
            // The same picture for an album, whichever of its songs is near. A single song isn't its album.
            let key = if album.len() == middle.len() { &album[0] } else { &songs[*i].0.path };
            covers.push((key.clone(), album, middle));
        }
        for &i in list.iter().skip(1) {
            let key = sounds::album(&songs[i]);
            if let Some(n) = at.get(&key) {
                covers[*n].2.push(i);
            } else if covers.len() <= SPOTS.len() {
                at.insert(key, covers.len());
                let album = self.album_of(i, songs);
                covers.push((album[0].clone(), album, vec![i]));
            }
        }
        (self.tunes.like.list, self.tunes.like.covers) = (list, covers);
    }

    /// The whole list: a song of the middle, and those like it. Of the web, only what is in the middle is here.
    pub fn list_alike(&self) -> Vec<usize> {
        if self.tunes.like.online {
            return self.middle_in(&self.tunes.lib.songs);
        }
        self.tunes.like.list.clone()
    }

    pub fn alike_act(&mut self, act: Do) {
        match act {
            Do::Open => {
                let chosen = self.songs_of_chosen();
                let own = self.tunes.player.as_ref().and_then(|p| p.track()).map(|t| t.path);
                let plays = own.and_then(|p| self.tunes.lib.songs.iter().position(|s| s.0.path == p));
                match (&chosen[..], plays) {
                    ([], None) => {}
                    ([], Some(i)) => self.tunes.like.middle = self.album_of(i, &self.tunes.lib.songs),
                    _ => self.tunes.like.middle = chosen.iter().map(|i| self.tunes.lib.songs[*i].0.path.clone()).collect(),
                }
                self.tunes.like.places.clear();
                self.go(Place::Soundslike);
                self.arrange();
            }
            Do::Middle(all) => {
                let like = &mut self.tunes.like;
                let old = std::mem::replace(&mut like.middle, all);
                if old.first().is_some_and(|p| online::place(p).is_none()) {
                    like.home = old;
                }
                self.arrange();
            }
            Do::Online => {
                let like = &mut self.tunes.like;
                like.online = true;
                // What failed is tried again.
                like.asked.retain(|_, found| !matches!(found, Some(Err(_))));
                self.arrange();
            }
            Do::Web => {
                if let Some((_, album)) = self.tunes.like.middle.first().and_then(|p| online::place(p)) {
                    site::new_window(false, Some(&online::page(&album)));
                }
            }
            Do::From(v) => {
                let like = &mut self.tunes.like;
                if like.of_web() {
                    like.middle = std::mem::take(&mut like.home);
                }
                (like.online, like.pool) = (false, Vec::new());
                self.tunes.like.from = v;
                self.arrange();
            }
            Do::Songs(on) => {
                self.tunes.like.songs = on;
                self.cut();
            }
            Do::Save => {
                let list = self.list_alike();
                let Some(first) = list.first().map(|i| &self.tunes.lib.songs[*i].1) else { return };
                let by = if first.artist.is_empty() { &first.title } else { &first.artist };
                let name: String = by.chars().filter(|c| shelf::allowed(&c.to_string()) || *c == ' ' || *c == '.').take(60).collect();
                self.tunes.like.saving = Some(Saving { name: format!("{} {TITLE}", name.trim()).trim().into(), error: None });
                self.focus = Some("list");
            }
        }
    }

    pub(super) fn alike_page(&mut self, ui: &mut Ui, page: Rect, acts: &mut Vec<Act>) {
        let (whole, opacity) = (ui.clip, ui.opacity);
        ui.clip = Rect { min: page.min - vec2(2.0, 0.0), max: page.max + vec2(20.0, 0.0) }.intersect(whole);
        let s = (page.width() / ROOM.width()).min(page.height() / ROOM.height()).clamp(0.3, 1.6);
        let o = vec2(page.center().x, page.min.y + (page.height() - ROOM.height() * s) / 2.0) - vec2(0.0, ROOM.min.y * s);
        let mut p = ui.painter();
        for (r, light) in [(376.0, 0.30), (274.0, 0.26), (180.0, 0.34)] {
            let c = Rect::from_center_size(o + vec2(0.0, 28.0) * s, Vec2::splat(2.0 * r * s));
            p.gradient(c, Corner::Capsule, Color::hex(0xC9DAF0).alpha(light), Color::hex(0x9DBADF).alpha(light), vec2(0.0, 1.0));
            p.stroke(c, Corner::Capsule, 1.0, Color::white(0.55));
        }
        drop(p);
        let list = self.tunes.like.list.clone();
        if list.is_empty() {
            let text = if self.busy { "Looking\u{2026}" } else { "There is no music in my Music yet." };
            look::line(ui, text, 12.0, Weight::Regular, GREY, o.x - 60.0 * s, o.y);
            ui.clip = whole;
            return;
        }

        let covers = std::mem::take(&mut self.tunes.like.covers);
        let still = self.still;
        let dt = ui.ctx.dt.min(0.1);
        let mut places = std::mem::take(&mut self.tunes.like.places);
        let mut there = HashSet::new();
        let mut hint = None;
        let mut moves = false;
        // The nearest one is on top.
        for (n, (key, album, songs)) in covers.iter().enumerate().rev() {
            there.insert(key.clone());
            let (x, y, size) = if n == 0 { (0.0, 0.0, MIDDLE) } else { SPOTS[n - 1] };
            let to = (vec2(x, y), size, 1.0f32);
            let now = places.entry(key.clone()).or_insert((to.0 * 0.35, size * 0.4, 0.0));
            // The outer ones come later.
            let part = if still { 1.0 } else { 1.0 - (-dt * (9.0 - 0.2 * n as f32)).exp() };
            now.0 += (to.0 - now.0) * part;
            now.1 += (to.1 - now.1) * part;
            now.2 += (to.2 - now.2) * part;
            let d = to.0 - now.0;
            if d.x.abs() + d.y.abs() + (to.1 - now.1).abs() < 0.3 && now.2 > 0.99 { *now = to } else { moves = true }
            let (c, size, level) = *now;
            let b = Rect::from_center_size(o + c * s, Vec2::splat(size * s));
            let (e, info) = &self.pool()[songs[0]];
            let name = if info.album.is_empty() { info.title.clone() } else { info.album.clone() };
            let text = if info.artist.is_empty() { name } else { format!("{} \u{2013} {name}", info.artist) };
            let (path, changed) = (e.path.clone(), e.changed);
            ui.opacity = opacity * level;
            let label = if n == 0 { format!("{text}, in the middle") } else { format!("Music like {text}") };
            let r = look::press(ui, Id::new(("alike", &path, n == 0)), &label, b);
            let grown = b.expand(3.0 * self.level(ui.ctx, r.id, r.hovered as u8 as f32) * (n > 0) as u8 as f32);
            let web = online::place(&path).map(|(_, album)| self.tunes.like.web.get(&album).copied().flatten());
            let (shown, image) = match web {
                Some(Some([large, small])) => {
                    let image = if grown.width() * desk::scale() > 120.0 { large } else { small };
                    let mut p = ui.painter();
                    p.shadow(grown.translate(vec2(1.0, 2.0)), 0.0, 5.0, Color::black(0.3));
                    p.fill(grown, 0.0, Color::WHITE);
                    p.image(grown.shrink(1.0), 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                    (grown, Some(large))
                }
                Some(None) => (self.note(ui, grown), None),
                None => (self.cover_at(ui, &path, changed, grown), self.images.get(&path).filter(|s| s.real).and_then(|s| s.image).map(|i| i.0)),
            };
            if let (0, Some(image)) = (n, image) {
                // It stands on something shiny.
                let deep = 24.0 * size / MIDDLE * s;
                let below = rect(shown.min.x, shown.max.y, shown.width(), deep);
                let mut p = ui.painter();
                let soft = p.add_mask(below.translate(vec2(0.0, -deep * 0.2)), 0.0, false, rust_glass::paint::Feather { bottom: deep, ..Default::default() });
                let uv = Rect { min: vec2(0.0, 1.0), max: vec2(1.0, 1.0 - deep / shown.height()) };
                p.with_mask(soft, |p| p.image(below, 0.0, image, uv, Color::white(0.4)));
            }
            ui.focus_ring(r.id, b, 1.0);
            if r.hovered && n > 0 {
                hint = Some((b, text, songs.iter().map(|i| self.pool()[*i].1.title.clone()).collect::<Vec<_>>().join(", ")));
            }
            if r.clicked && n > 0 {
                acts.push(Act::Alike(Do::Middle(album.clone())));
            }
            if r.double_clicked && n == 0 {
                acts.push(if web.is_some() { Act::Alike(Do::Web) } else { Act::Music(music::Do::Play) });
            }
        }
        places.retain(|p, _| there.contains(p));
        self.tunes.like.covers = covers;
        self.tunes.like.places = places;
        ui.opacity = opacity;
        if moves {
            ui.ctx.request_repaint();
        }

        let c = o + vec2(0.0, 126.0) * s;
        let l = ui.layout_text("Get recommendation from:", &TextStyle::new(10.8));
        ui.painter().text(vec2((c.x - l.size.x / 2.0).round(), (c.y - l.size.y / 2.0).round()), &l, DEEP);
        let from = self.tunes.like.from;
        let b = Rect::from_center_size(vec2(c.x, c.y + 20.0), vec2(150.0, 21.0));
        let online = self.tunes.like.online;
        if self.pill(ui, "source", if online { ONLINE } else { source(from) }, b, true) {
            let mut all: Vec<Item> = [View::Songs, View::Often, View::Added].map(|v| Item { on: v == from && !online, ..item(source(v), Act::Alike(Do::From(v))) }).into();
            all.extend([split(), Item { on: online, ..item(ONLINE, Act::Alike(Do::Online)) }]);
            acts.push(Act::Menu(vec2(b.min.x, b.max.y + 1.0), all));
        }

        self.length(ui, Rect { min: o + PILL.min * s, max: o + PILL.max * s }, &list, acts);
        if let Some((b, text, songs)) = hint {
            let (a, c) = (look::fit(ui, &text, &TextStyle::new(11.0).weight(Weight::Semibold), 240.0), look::fit(ui, &songs, &TextStyle::new(10.5), 240.0));
            let size = vec2(a.size.x.max(c.size.x) + 16.0, 36.0);
            let x = (b.center().x - size.x / 2.0).clamp(page.min.x, (page.max.x - size.x).max(page.min.x));
            let y = if b.max.y + 44.0 > page.max.y { b.min.y - 42.0 } else { b.max.y + 6.0 };
            let h = rect(x.round(), y.round(), size.x, size.y);
            let mut p = ui.painter();
            p.shadow(h.translate(vec2(1.0, 2.0)), 4.0, 6.0, Color::black(0.3));
            p.fill(h, 4.0, Color::hex(0xF7FAFF));
            p.stroke(h.shrink(0.5), 4.0, 1.0, Color::hex(0x7FA9DC));
            p.text(h.min + vec2(8.0, 4.0), &a, DEEP);
            p.text(h.min + vec2(8.0, 19.0), &c, GREY);
        }
        ui.clip = whole;
    }

    /// A white button with round ends, with an arrow if it opens a menu.
    fn pill(&self, ui: &mut Ui, id: &str, text: &str, b: Rect, note: bool) -> bool {
        let r = look::press(ui, Id::new(("pill", id)), text, b);
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(0.0, 1.0)), Corner::Capsule, 3.0, Color::hex(0x2A5C9E).alpha(0.35));
        p.gradient(b, Corner::Capsule, Color::WHITE, Color::hex(if r.hovered { 0xC4DCF9 } else { 0xDCE8F8 }), vec2(0.0, 1.0));
        let a = vec2(b.max.x - 14.0, b.center().y - 1.0);
        for n in 0..4 {
            p.fill(rect(a.x - 3.5 + n as f32, a.y + n as f32, 7.0 - 2.0 * n as f32, 1.0), 0.0, DEEP);
        }
        drop(p);
        if note && let Some(a) = self.art {
            look::part(&mut ui.painter(), a[7], music::SHEET, rect(12.0, 210.0, 164.0, 164.0), rect(b.min.x + 10.0, b.center().y - 8.0, 16.0, 16.0));
        }
        look::line(ui, text, 11.2, Weight::Medium, DEEP, b.min.x + if note { 32.0 } else { 12.0 }, b.center().y);
        ui.focus_ring(r.id, b, Corner::Capsule);
        r.clicked
    }

    /// How long the list is: the line at the bottom.
    fn length(&mut self, ui: &mut Ui, b: Rect, list: &[usize], acts: &mut Vec<Act>) {
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(0.0, 1.0)), 7.0, 4.0, Color::hex(0x2A5C9E).alpha(0.25));
        p.gradient(b, 7.0, Color::white(0.95), Color::hex(0xDFE9F7), vec2(0.0, 1.0));
        drop(p);
        let y = b.center().y;
        let songs = self.tunes.like.songs;
        let unit = rect(b.min.x + 6.0, y - 9.0, 64.0, 18.0);
        let r = look::press(ui, Id::new("alike unit"), "Tell the length in", unit);
        let x = look::line(ui, if songs { "Songs" } else { "Hours" }, 10.8, Weight::Regular, if r.hovered { DEEP } else { GREY }, unit.min.x + 6.0, y) + unit.min.x + 12.0;
        for n in 0..4 {
            ui.painter().fill(rect(x + n as f32, y - 1.5 + n as f32, 7.0 - 2.0 * n as f32, 1.0), 0.0, GREY);
        }
        ui.focus_ring(r.id, unit, 3.0);
        if r.clicked {
            let one = |name: &str, on: bool| Item { on: on == songs, ..item(name, Act::Alike(Do::Songs(on))) };
            acts.push(Act::Menu(vec2(unit.min.x, b.max.y - 60.0), vec![one("Hours", false), one("Songs", true)]));
        }
        let time: u32 = list.iter().map(|i| self.pool()[*i].1.length).sum();
        let text = if songs { format!("{} {}", list.len(), Kind::Music.word(list.len())) } else { hours(time) };
        let l = ui.layout_text(&text, &TextStyle::new(10.8).weight(Weight::Medium));
        let line = Rect { min: vec2(unit.max.x + 8.0, y - 1.5), max: vec2(b.max.x - 88.0, y + 1.5) };
        ui.painter().text(vec2(line.max.x + 12.0, (y - l.size.y / 2.0).round()), &l, DEEP);

        // At most four hours, or a hundred songs, for a longer line would be too coarse.
        let m = &self.tunes;
        let whole = m.like.all.iter().chain(&list[..1]).map(|i| self.pool()[*i].1.length).sum::<u32>();
        let most = if songs { (m.like.all.len() as f32 + 1.0).clamp(2.0, 100.0) } else { (whole as f32).clamp(60.0, 4.0 * 3600.0) };
        let least = if songs { 1.0 } else { (most / 10.0).min(600.0) };
        let id = Id::new("alike length");
        let area = line.expand2(vec2(6.0, 8.0));
        let r = ui.interact(id, area, Sense::Drag);
        ui.ctx.focusable(id);
        if let Some(n) = ui.access(id, Role::Slider, area) {
            n.label(format!("Length of the list, {text}"));
        }
        let long = if songs { &mut self.tunes.like.long.1 } else { &mut self.tunes.like.long.0 };
        let was = *long;
        if let Some(p) = r.pointer.filter(|_| r.held) {
            *long = least + ((p.x - line.min.x) / line.width()).clamp(0.0, 1.0) * (most - least);
        }
        let step = (most - least) / 20.0;
        let keys = if ui.ctx.has_focus(id) { ui.ctx.input.keys.iter().map(|k| (k.0 == Key::Right) as i32 - (k.0 == Key::Left) as i32).sum::<i32>() } else { 0 };
        let wheel = ui.scroll_wheel(id, area, false, true).y / 60.0;
        if keys != 0 || wheel != 0.0 {
            *long = (long.min(most) + step * (keys as f32 + wheel)).clamp(least, most);
        }
        let part = ((*long - least) / (most - least).max(1.0)).clamp(0.0, 1.0);
        let changed = was != *long;
        let k = vec2(line.min.x + part * line.width(), y);
        let mut p = ui.painter();
        p.fill(line, Corner::Capsule, Color::hex(0xB6CBE6));
        p.gradient(Rect { max: vec2(k.x, line.max.y), ..line }, Corner::Capsule, Color::hex(0x2B4F8E), Color::hex(0x35B4E4), vec2(1.0, 0.0));
        let knob = Rect::from_center_size(k, Vec2::splat(if r.hovered || r.held { 11.0 } else { 9.0 }));
        p.shadow(knob.translate(vec2(0.0, 1.0)), Corner::Capsule, 3.0, Color::black(0.4));
        p.gradient(knob, Corner::Capsule, Color::WHITE, Color::hex(0x9CC6F2), vec2(0.0, 1.0));
        drop(p);
        ui.focus_ring(id, area, 4.0);
        if changed {
            self.cut();
            ui.ctx.request_repaint();
        }
        let said = if self.tunes.like.said.is_empty() { self.web_words() } else { self.tunes.like.said.clone() };
        if !said.is_empty() {
            let l = look::fit(ui, &said, &TextStyle::new(10.8).weight(Weight::Medium), b.width());
            ui.painter().text(vec2((b.center().x - l.size.x / 2.0).round(), (b.min.y - 16.0).round()), &l, DEEP);
        }
    }

    /// "Do you want to save this list?"
    pub(super) fn list_window(&mut self, ctx: &mut Context, f: Rect) {
        let Some(mut e) = self.tunes.like.saving.take() else { return };
        let id = Id::new("save this list");
        let layer = ctx.layer(id, Order::Popup);
        let mut ui = Ui::new(ctx, layer, id, f);
        let inner = Rect { min: f.min + Vec2::splat(window::NEAR), max: f.max - Vec2::splat(FAR) };
        let _ = ui.interact(id.with("behind"), inner, Sense::Click);
        let b = Rect::from_center_size(inner.center(), vec2(400.0, 186.0));
        let b = b.translate(vec2(b.min.x.round() - b.min.x, b.min.y.round() - b.min.y));
        let down = vec2(0.0, 1.0);
        let mut p = ui.painter();
        p.fill(inner, 11.0, Color::hex(0x0B2A5E).alpha(0.18));
        p.shadow(b.translate(vec2(3.0, 4.0)), 9.0, 14.0, Color::black(0.5));
        p.gradient(b, 9.0, Color::hex(0x5C9CEC), Color::hex(0x4E72C0), down);
        p.gradient(Rect { min: b.min + vec2(1.0, 25.0), max: vec2(b.max.x - 1.0, b.max.y - 42.0) }, 0.0, Color::WHITE, Color::hex(0xD5E1F1), down);
        drop(p);
        let l = ui.layout_text(TITLE, &TextStyle::new(12.0).weight(Weight::Medium));
        look::shaded(&mut ui.painter(), &l, vec2((b.center().x - l.size.x / 2.0).round(), (b.min.y + 13.0 - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
        look::line(&mut ui, "Do you want to save this list?", 11.2, Weight::Regular, DEEP, b.min.x + 28.0, b.min.y + 51.0);
        let y = b.min.y + 82.0;
        look::line(&mut ui, "Name this list:", 11.2, Weight::Medium, DEEP, b.min.x + 48.0, y);
        let r = self.field(&mut ui, b.min.x + 140.0, y - 9.0, 230.0);
        let len = e.name.len();
        let (enter, _) = self.edit(&mut ui, "list", &mut e.name, "", r, 10.8, len);
        if let Some(why) = &e.error {
            look::line(&mut ui, why, 10.8, Weight::Medium, Color::hex(0xB03A2E), b.min.x + 48.0, b.min.y + 112.0);
        }
        let save = look::button(&mut ui, "save list", "Save this list", rect(b.max.x - 226.0, b.max.y - 33.0, 108.0, 24.0)) || enter;
        let cancel = look::button(&mut ui, "cancel list", "Cancel", rect(b.max.x - 110.0, b.max.y - 33.0, 96.0, 24.0)) || ui.ctx.input.take_key(Key::Escape);
        if save && !cancel {
            let name = e.name.trim().to_string();
            e.error = if !shelf::allowed(&name) {
                Some("A name can't be empty or have \\ / : * ? \" < > |".into())
            } else {
                match self.write_list(&name, self.list_alike()) {
                    Some(Ok(file)) => {
                        self.tunes.like.said = format!("Saved as \u{201c}{}\u{201d} in your playlists", file.file_stem().unwrap_or_default().to_string_lossy());
                        None
                    }
                    Some(Err(why)) => Some(format!("It could not be saved: {why}")),
                    None => Some("There is no folder my Music.".into()),
                }
            };
        }
        if cancel || save && e.error.is_none() {
            ctx.set_focus(None);
        } else {
            self.tunes.like.saving = Some(e);
        }
        if cancel || save {
            ctx.request_repaint();
        }
    }
}
