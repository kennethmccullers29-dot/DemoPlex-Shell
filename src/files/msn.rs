//! MSN Explorer, as the visuals of 2002 showed it: a window for the web with a bar of its own, that opens with a page
//! about today. Behind the bar it is the file window, which here shows only pages of the web.

use encodify::base64::STANDARD;

use super::*;

/// What the program is told for it.
pub const MSN: &str = "msn";
const HTML: &str = "text/html; charset=utf-8";
/// No server has such a name: `src/browse.rs` answers with the files below.
pub const HOME: &str = "https://msn.longdays.invalid/";
const PAGE: &[u8] = include_bytes!("msn-page.html");
pub const FILES: [(&str, &str, &[u8]); 9] = [
    ("", HTML, include_bytes!("msn.html")),
    ("entertainment", HTML, PAGE),
    ("music", HTML, PAGE),
    ("money", HTML, PAGE),
    ("shopping", HTML, PAGE),
    ("learn", HTML, PAGE),
    ("calendar", HTML, include_bytes!("msn-calendar.html")),
    ("logo.png", "image/png", include_bytes!("../../assets/msn-logo.png")),
    ("font.ttf", "font/ttf", include_bytes!("../../assets/LibreFranklin.ttf")),
];
pub const ICON: &[u8] = include_bytes!("../../assets/msn-icon.png");
pub const STRIP_ART: &[u8] = include_bytes!("../../assets/msn-strip.png");
/// Drawn anew after the visuals, in `docs/mockups/msn-bar.html`: the bar, and below it what stands on it.
const STRIP: Vec2 = vec2(828.0, 190.0);
const BAR: f32 = 110.0;
/// Where the page starts.
pub const BELOW: f32 = window::NEAR + BAR;
pub const SIZE: Vec2 = vec2(864.0, 733.0);
const FEEDS: [(&str, &str); 8] = [
    ("news", "https://feeds.bbci.co.uk/news/rss.xml"),
    ("sport", "https://feeds.bbci.co.uk/sport/rss.xml"),
    ("money", "https://feeds.bbci.co.uk/news/business/rss.xml"),
    ("fun", "https://feeds.bbci.co.uk/news/entertainment_and_arts/rss.xml"),
    ("science", "https://feeds.bbci.co.uk/news/science_and_environment/rss.xml"),
    ("tech", "https://feeds.bbci.co.uk/news/technology/rss.xml"),
    ("education", "https://feeds.bbci.co.uk/news/education/rss.xml"),
    ("music", "https://www.theguardian.com/music/rss"),
];

/// Opens MSN Explorer, at this page or at its own.
pub fn show(url: Option<&str>) {
    super::start(&[MSN, url.unwrap_or(HOME)].map(Into::into));
}

pub fn bing(text: &str) -> String {
    search::web(text).replacen("www.google.com", "www.bing.com", 1)
}

/// What a page of ours asked for, in words.
pub(super) fn answer(asked: &str, to: &mpsc::Sender<News>, waker: &Option<Waker>) {
    if let Some(change) = asked.strip_prefix("calendar") {
        let _ = to.send(News::Stories(crate::agenda::answer(change)));
        return waker.iter().for_each(|w| w.wake());
    }
    let asked: Vec<&str> = asked.split(' ').collect();
    for (word, place) in [("mail", MAIL), ("contacts", CONTACTS)] {
        if asked.contains(&word) {
            super::show(Some(Path::new(place)));
        }
    }
    if asked.contains(&"library") {
        super::show(shell::known(&FOLDERID_Music).as_deref());
    }
    if asked.contains(&"albums") {
        let (to, waker) = (to.clone(), waker.clone());
        shell::aside(move || {
            let all = shell::known(&FOLDERID_Music).map(newest_albums).unwrap_or_default();
            let _ = to.send(News::Stories(serde_json::json!({ "of": "albums", "albums": all }).to_string()));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }
    // Each kind of stories on a thread of its own.
    for (of, feed) in FEEDS.into_iter().filter(|f| asked.contains(&f.0)) {
        let (to, waker) = (to.clone(), waker.clone());
        std::thread::spawn(move || {
            let stories = live::stories(feed).unwrap_or_else(|e| {
                eprintln!("no news: {e}");
                Vec::new()
            });
            let all: Vec<_> = stories.iter().map(|s| serde_json::json!({ "title": s.title, "link": s.link, "text": s.text, "image": s.image })).collect();
            let _ = to.send(News::Stories(serde_json::json!({ "of": of, "stories": all }).to_string()));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }
}

/// A color of the rim, at a part of the height of the page and some pixels.
pub type Stop = (f32, f32, Color);

/// Reads the colors that a page of ours sends for the rim. Without any, the rim is that of the window.
pub fn rim(text: &str) -> Vec<Vec<Stop>> {
    let sides: Vec<Vec<(f32, f32, String)>> = serde_json::from_str(text).unwrap_or_default();
    let color = |c: &str| u32::from_str_radix(c.trim_start_matches('#'), 16).map_or(Color::WHITE, Color::hex);
    sides.into_iter().map(|s| s.into_iter().map(|(part, more, c)| (part, more, color(&c))).collect()).collect()
}

/// The window goes on a little around the page. There it gets the colors that the page has at its edges.
pub(super) fn paint_rim(ui: &mut Ui, page: Rect, left: &[Stop], right: &[Stop]) {
    // The line at the very edge of the window stays.
    let out = Rect { min: vec2(page.min.x - 1.0, page.min.y), max: page.max + vec2(3.0, 3.0) };
    let middle = page.center().x;
    let whole = ui.clip;
    for (side, x, to) in [(left, out.min.x, middle), (right, middle, out.max.x)] {
        let at = |s: &Stop| page.min.y + s.0 * page.height() + s.1;
        for s in side.windows(2).filter(|s| at(&s[1]) > at(&s[0])) {
            ui.painter().gradient(rect(x, at(&s[0]), to - x, at(&s[1]) - at(&s[0])), 0.0, s[0].2, s[1].2, vec2(0.0, 1.0));
        }
        // The last color goes on around the round corners.
        if let Some(s) = side.last() {
            ui.clip = Rect { min: vec2(x, at(s)), max: vec2(to, out.max.y) }.intersect(whole);
            ui.painter().fill(Rect { min: vec2(out.min.x, at(s) - 20.0), max: out.max }, 9.0, s.2);
            ui.clip = whole;
        }
    }
}

/// The albums whose songs came last, with their covers.
pub fn newest_albums(folder: PathBuf) -> Vec<serde_json::Value> {
    let mut songs = Vec::new();
    shelf::search(vec![folder], |e| e.kind == Kind::Music && !songs::is_list(&e.path), 50_000, |more| {
        songs.extend(more);
        true
    });
    songs.sort_by_key(|e| std::cmp::Reverse(e.changed));
    let (mut seen, mut all) = (HashSet::new(), Vec::new());
    // shortcut: only the newest 400 songs are read, keep what is known in a file if albums are missing.
    for e in songs.iter().take(400) {
        let song = shell::song(&e.path);
        if song.album.is_empty() || !seen.insert(song.album_key(&e.path)) {
            continue;
        }
        let cover = picture::from_path(&e.path, 116, SIIGBF_THUMBNAILONLY).filter(|c| c.width.min(c.height) > 0).map(|c| data_url(&c));
        let artist = if song.whole.is_empty() { song.artist } else { song.whole };
        all.push(serde_json::json!({ "name": song.album, "artist": artist, "cover": cover }));
        if all.len() == 16 {
            break;
        }
    }
    all
}

/// A picture as an address: a bitmap file is just a short head before the pixels.
fn data_url(p: &picture::Picture) -> String {
    let mut b = b"BM".to_vec();
    let size = p.rgba.len() as u32;
    // A height below zero means that the top row is first.
    for n in [54 + size, 0, 54, 40, p.width, (p.height as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, size, 0, 0, 0, 0] {
        b.extend(n.to_le_bytes());
    }
    b.extend(p.rgba.chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], 255]));
    format!("data:image/bmp;base64,{}", STANDARD.encode(b))
}

impl Files {
    pub(super) fn msn_bars(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Act>) {
        let o = f.min + vec2(window::NEAR, window::NEAR);
        let wide = f.max.x - FAR - o.x;
        let Some(strip) = self.msn_art else { return };
        let put = |ui: &mut Ui, from: Rect, to: Rect| look::part(&mut ui.painter(), strip, STRIP, from, to);
        // The waves get longer with the window, the corners don't.
        for (from, part, to, wide) in [(12.0, 804.0, 12.0, wide - 24.0), (0.0, 12.0, 0.0, 12.0), (816.0, 12.0, wide - 12.0, 12.0)] {
            put(ui, rect(from, 0.0, part, BAR), rect(o.x + to, o.y, wide, BAR));
        }
        // Places for the round buttons.
        put(ui, rect(560.0, 120.0, 70.0, 48.0), rect(f.min.x + 15.0, f.min.y + 28.0, 70.0, 48.0));
        put(ui, rect(640.0, 127.0, 26.0, 26.0), rect(o.x + wide - 70.0, o.y + 79.0, 26.0, 26.0));
        put(ui, rect(670.0, 127.0, 26.0, 26.0), rect(o.x + wide - 43.0, o.y + 79.0, 26.0, 26.0));

        self.back_and_forward(ui, f.min, acts);
        let own = |page: &str| Some(Act::Web(format!("{HOME}{page}")));
        let loads = self.page_of_web().is_some_and(|p| p.loads());
        let round = |x: f32, y: f32, r: f32| Rect::from_center_size(o + vec2(x, y), Vec2::splat(2.0 * r));
        for (label, b, can, act) in [
            ("Go", round(wide - 57.0, 92.0, 10.0), true, Act::Go(self.place.clone())),
            ("Stop", round(wide - 30.0, 92.0, 10.0), loads, Act::Stop),
        ] {
            if !can {
                ui.painter().fill(b, Corner::Capsule, Color::hex(0x4584D6).alpha(0.55));
                continue;
            }
            let r = look::press(ui, Id::new(("msn", label)), label, b);
            ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.15) } else { Color::white(0.25 * r.hovered as u8 as f32) });
            ui.focus_ring(r.id, b, Corner::Capsule);
            if r.clicked {
                match (label, self.address.clone()) {
                    ("Go", Some(text)) => self.enter(&text, acts),
                    ("Go", None) => acts.push(Act::Address),
                    _ => acts.push(act),
                }
            }
        }
        let buttons = [
            ("Home", 114.0, 27.0, own("")),
            ("Email", 182.0, 27.0, None),
            ("Search", 247.0, 28.0, Some(Act::Address)),
            ("Entertainment", 341.0, 44.0, own("entertainment")),
            ("Money", 426.0, 28.0, own("money")),
            ("Shopping", 503.0, 32.0, own("shopping")),
            ("Learn", 584.0, 28.0, own("learn")),
            ("People & Chat", 671.0, 44.0, None),
            ("Favorites", 759.0, 29.0, Some(Act::Fav(favorites::Do::List))),
        ];
        for (n, (label, x, half, act)) in buttons.into_iter().enumerate() {
            let b = rect(o.x + x - half, o.y + 9.0, 2.0 * half, 62.0);
            let r = look::press(ui, Id::new(("msn", label)), label, b);
            let level = self.level(ui.ctx, r.id, if r.held { 0.6 } else { r.hovered as u8 as f32 });
            look::glow(&mut ui.painter(), b, level);
            put(ui, rect(60.0 * n as f32, 120.0, 60.0, 50.0), rect(o.x + x - 30.0, o.y + 8.0, 60.0, 50.0));
            let l = look::fit(ui, label, &TextStyle::new(10.8).weight(Weight::Semibold), 120.0);
            look::shaded(&mut ui.painter(), &l, vec2((o.x + x - l.size.x / 2.0).round(), (o.y + 62.0 - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
            ui.focus_ring(r.id, b, 3.0);
            if label == "Favorites" {
                self.favs.button = b;
            }
            if r.clicked {
                match act {
                    Some(a) => acts.push(a),
                    // These have their pages in the file window.
                    None => super::show(Some(Path::new(if label == "Email" { MAIL } else { CONTACTS }))),
                }
            }
        }

        for (label, x, half) in [("File", 27.0, 15.0), ("Edit", 67.0, 15.0), ("View", 109.0, 17.0), ("Tools", 151.0, 19.0)] {
            let b = rect(o.x + x - half, o.y + 82.0, 2.0 * half, 20.0);
            let r = look::press(ui, Id::new(("menu", label)), label, b);
            ui.painter().fill(b, 3.0, Color::white(0.18 * r.hovered as u8 as f32));
            let l = look::fit(ui, label, &TextStyle::new(10.8), 60.0);
            ui.painter().text(vec2((b.center().x - l.size.x / 2.0).round(), (b.center().y - l.size.y / 2.0).round()), &l, Color::hex(0xBFDCFF));
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(Act::Menu(vec2(b.min.x, b.max.y + 1.0), self.web_menu(label)));
            }
        }

        let b = rect(o.x + 185.0, o.y + 82.0, wide - 80.0 - 185.0, 19.0);
        ui.painter().fill(b.translate(vec2(0.0, 1.0)), Corner::Capsule, Color::hex(0x9FD0FF).alpha(0.8));
        ui.painter().fill(b, Corner::Capsule, Color::hex(0x2B5795));
        let inside = Rect { min: b.min + vec2(1.0, 1.2), max: b.max - vec2(1.0, 0.0) };
        ui.painter().gradient(inside, Corner::Capsule, Color::hex(0x4D97E4), Color::hex(0x68BEF8), vec2(0.0, 1.0));
        let field = rect(b.min.x + 11.0, b.min.y + 2.0, b.width() - 24.0, 15.0);
        self.running_light(ui, field);
        if let Some(mut text) = self.address.take() {
            let len = text.len();
            let (enter, r) = self.edit(ui, "address", &mut text, "", field, 11.6, len);
            if enter {
                self.enter(&text, acts);
            } else if self.focus == Some("address") || ui.ctx.has_focus(r.id) {
                self.address = Some(text);
            }
            return;
        }
        let r = ui.interact(Id::new("free"), b, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Text;
        }
        if r.clicked {
            acts.push(Act::Address);
        }
        let shown = self.url().map_or("Search For:".into(), |u| site::host(&u));
        let l = look::fit(ui, &shown, &TextStyle::new(10.8).weight(Weight::Semibold), field.width());
        look::shaded(&mut ui.painter(), &l, vec2(field.min.x, (b.center().y - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
    }

    /// The menus of a page of the web, also in the file window.
    pub(super) fn web_menu(&self, label: &str) -> Vec<Item> {
        let url = self.url();
        match label {
            "File" => vec![item("New Window", Act::NewWindow), item("Print\u{2026}", Act::Print), split(), item("Close", Act::Close)],
            "Edit" => vec![item("Find on this Page\u{2026}", Act::Search)],
            "View" => vec![item("Back", Act::Back), item("Forward", Act::Forward), split(), item("Stop", Act::Stop), item("Refresh", Act::Refresh)],
            _ => vec![
                maybe("Add to Favorites\u{2026}", url.is_some(), Act::Favorite),
                maybe("Open in your usual browser", url.is_some(), Act::Start(url.unwrap_or_default())),
            ],
        }
    }
}
