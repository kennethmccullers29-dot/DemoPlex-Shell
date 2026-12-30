//! The page "Search" of the file window, after the one of the original demo, and what a search shows besides files.

use super::*;

/// Where the page and its icons are in `files-search.png`.
const BACK: Rect = Rect { min: Vec2::ZERO, max: vec2(410.0, 277.0) };
const INK: Color = Color::hex(0x0A2A66);
const HEAD: Color = Color::hex(0x1559C0);
/// Most files from the list of Windows that are looked at, and that the page keeps.
const LOOKED: usize = 40;
const KEPT: usize = 8;

pub struct Search {
    pub text: String,
    /// Where Windows remembers what was opened.
    pub folder: Option<PathBuf>,
    pub recent: Vec<Entry>,
}

impl Default for Search {
    fn default() -> Self {
        Search { text: String::new(), folder: shell::known(&FOLDERID_Recent), recent: Vec::new() }
    }
}

/// Files that were opened, the last one first.
pub fn recent(folder: &Path) -> Vec<Entry> {
    let mut links: Vec<Entry> = shelf::read(folder).unwrap_or_default();
    links.retain(|e| e.path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")));
    links.sort_by_key(|e| std::cmp::Reverse(e.changed));
    let mut found: Vec<Entry> = Vec::new();
    for link in links.into_iter().take(LOOKED) {
        let Some(path) = shell::linked(&link.path) else { continue };
        // Asking for a file on a computer that is off would take long.
        if path.to_string_lossy().starts_with("\\\\") || !path.is_file() || found.iter().any(|f| f.path == path) {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        found.push(Entry { kind: Kind::of(&name), path, name, ..link });
        if found.len() == KEPT {
            break;
        }
    }
    found
}

/// The address of a search in the internet.
pub fn web(text: &str) -> String {
    let safe = |b: u8| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") };
    format!("https://www.google.com/search?q={}", text.bytes().map(safe).collect::<String>())
}

impl Files {
    pub(super) fn start_search(&mut self) {
        self.focus = Some("find");
        let (to, waker, folder) = (self.news.0.clone(), self.waker.clone(), self.finds.folder.clone());
        shell::aside(move || {
            let _ = to.send(News::Recent(folder.map_or(Vec::new(), |f| recent(&f))));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    /// The colors behind the page, below everything else in the window.
    pub(super) fn search_back(&self, ui: &mut Ui, f: Rect) {
        let Some(art) = self.art.map(|a| a[10]) else { return };
        let page = Rect { min: f.min + vec2(window::NEAR, TOP - 1.0), max: f.max - Vec2::splat(FAR) };
        let whole = ui.clip;
        ui.clip = whole.intersect(page);
        // Only the lower corners are round, so the picture begins above the page, where it isn't seen.
        let per = BACK.height() / page.height();
        let from = Rect { min: vec2(0.5, -14.0 * per), max: BACK.max - Vec2::splat(0.5) };
        let uv = Rect { min: vec2(from.min.x / favorites::SHEET.x, from.min.y / favorites::SHEET.y), max: vec2(from.max.x / favorites::SHEET.x, from.max.y / favorites::SHEET.y) };
        ui.painter().image(Rect { min: page.min - vec2(0.0, 14.0), ..page }, 11.0, art, uv, Color::WHITE);
        ui.clip = whole;
    }

    fn search_part(&self, ui: &mut Ui, from: Rect, to: Vec2) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[10], favorites::SHEET, from, Rect::from_min_size(to, from.size()));
        }
    }

    pub(super) fn search_page(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        let whole = ui.clip;
        ui.clip = area;
        let (x, top) = (area.min.x + 8.0, area.min.y - self.scroll);
        let wide = area.width() - 16.0;
        let middle = x + wide / 2.0;
        let find = |filter: Filter| Act::Go(Place::Find(None, filter));

        let l = ui.layout_text("Search", &TextStyle::new(29.0));
        look::shaded(&mut ui.painter(), &l, vec2((middle - l.size.x / 2.0).round(), (top + 32.0 - l.size.y / 2.0).round()), Color::hex(0x003C86), &look::ON_LIGHT);
        let l = ui.layout_text("Get started searching or pick up where you left off.", &TextStyle::new(10.8));
        ui.painter().text(vec2((middle - l.size.x / 2.0).round(), (top + 64.0 - l.size.y / 2.0).round()), &l, INK);
        let r = self.field(ui, middle - 186.0, top + 77.0, 372.0);
        let mut text = std::mem::take(&mut self.finds.text);
        let (enter, _) = self.edit(ui, "find", &mut text, "a part of the name of a file", Rect { max: r.max - vec2(32.0, 0.0), ..r }, 10.8, 0);
        let go = rect(r.max.x - 28.0, r.min.y, 28.0, 18.0);
        let res = look::press(ui, Id::new("go"), "Search", go);
        let green = Color::hex(if res.hovered { 0x2FA96B } else { 0x137A46 });
        look::line(ui, "GO", 10.4, Weight::Bold, green, go.min.x + 6.0, go.center().y);
        ui.focus_ring(res.id, go, 3.0);
        if (enter || res.clicked) && !text.trim().is_empty() {
            acts.push(find(Filter { text: text.trim().into(), ..Default::default() }));
        }
        self.finds.text = text;

        // What the original has at the right goes below in a narrow window.
        let two = wide > 660.0;
        let left = if two { wide - 216.0 } else { wide };
        let panel = |ui: &mut Ui, b: Rect, title: &str| {
            let mut p = ui.painter();
            let down = vec2(0.0, 1.0);
            p.gradient(b, 3.0, Color::hex(0x9CC6FA).alpha(0.75), Color::white(0.12), down);
            p.gradient(rect(b.min.x, b.min.y, b.width(), 31.0), 3.0, Color::hex(0x7FB2F2).alpha(0.4), Color::hex(0x7FB2F2).alpha(0.22), down);
            p.stroke(b.shrink(0.5), 3.0, 1.0, Color::hex(0xDDEFFF).alpha(0.75));
            p.fill(rect(b.min.x + 2.0, b.min.y, b.width() - 4.0, 1.0), 0.0, Color::hex(0x5D9EEB));
            drop(p);
            look::line(ui, title, 12.6, Weight::Medium, INK, b.min.x + 11.0, b.min.y + 17.0);
        };

        let b = rect(x, top + 112.0, left, 156.0);
        panel(ui, b, "Your Recent Activities\u{2026}");
        let many = ((b.width() - 10.0) / 108.0).floor().max(1.0) as usize;
        let pitch = (b.width() - 10.0) / many as f32;
        let recent: Vec<Entry> = self.finds.recent.iter().take(many).cloned().collect();
        if recent.is_empty() {
            look::line(ui, "Files that you open are shown here.", 10.8, Weight::Regular, INK, b.min.x + 11.0, b.min.y + 50.0);
        }
        for (n, e) in recent.into_iter().enumerate() {
            let c = rect(b.min.x + 6.0 + pitch * n as f32, b.min.y + 34.0, pitch - 4.0, 117.0);
            let r = look::press(ui, Id::new(("recent", &e.path)), &e.name, c);
            if r.hovered {
                look::glow(&mut ui.painter(), c, 0.8);
            }
            let to = rect(c.min.x + 6.0, c.min.y + 6.0, 52.0, 52.0);
            self.small(ui, &e.path, e.changed, to);
            let name = TextStyle::new(10.6).weight(Weight::Bold).wrap(c.width() - 8.0);
            let l = look::shorten(ui, &e.name, &name, |l| l.size.y < 30.0);
            ui.painter().text(vec2(c.min.x + 4.0, c.min.y + 66.0), &l, HEAD);
            let y = c.min.y + 74.0 + l.size.y;
            let l = look::fit(ui, &shell::type_name(&e.name, false), &TextStyle::new(10.2), c.width() - 8.0);
            ui.painter().text(vec2(c.min.x + 4.0, (y - l.size.y / 2.0).round()), &l, INK);
            ui.focus_ring(r.id, c, 3.0);
            if r.clicked {
                self.open_path(&e.path);
            }
        }

        // Words that light up. Returns how wide they are.
        let link = |ui: &mut Ui, x: f32, y: f32, words: &str, act: &Act, acts: &mut Vec<Act>| {
            // Between stars, the words are bold.
            let l: Vec<_> = words.split('*').enumerate().map(|(n, w)| ui.layout_text(w, &TextStyle::new(10.6).weight(if n % 2 == 1 { Weight::Bold } else { Weight::Regular }))).collect();
            let wide = l.iter().map(|l| l.size.x).sum::<f32>();
            let r = look::press(ui, Id::new(("search link", words)), &words.replace('*', ""), rect(x - 2.0, y - 9.0, wide + 4.0, 18.0));
            let mut at = x;
            for l in l {
                ui.painter().text(vec2(at, (y - l.size.y / 2.0).round()), &l, if r.hovered { HEAD } else { INK });
                at += l.size.x;
            }
            if r.hovered {
                ui.painter().fill(rect(x, y + 7.0, wide, 1.0), 0.0, HEAD.alpha(0.6));
            }
            ui.focus_ring(r.id, r.rect, 3.0);
            if r.clicked {
                acts.push(act.clone());
            }
            wide
        };
        let open = |what: &str| Act::Start(what.into());
        let kind = |k: Kind| find(Filter { kind: Some(k), ..Default::default() });
        let half = (left / 2.0).round();
        let y = top + 288.0;
        let folder = |f: &Files, name: &str| f.known(name).map_or(Act::Go(Place::Stuff), |p| Act::Go(Place::Folder(p.clone())));
        for (n, (tile, links)) in [
            (rect(0.0, 284.0, 86.0, 75.0), [("Check your e-mail", Act::Go(Place::Mail)), ("Write e-mail", Act::Mail(mail::Do::Write)), ("Your contacts", Act::Go(Place::Contacts))]),
            (rect(88.0, 284.0, 87.0, 75.0), [("Search the web", Act::Web("https://www.google.com/".into())), ("What you downloaded", folder(self, "my Downloads")), ("Internet connection", open("ms-settings:network-status"))]),
        ]
        .into_iter()
        .enumerate()
        {
            let x = x + 9.0 + half * n as f32;
            self.search_part(ui, tile, vec2(x, y));
            for (n, (words, act)) in links.iter().enumerate() {
                let y = y + 14.0 + 21.0 * n as f32;
                for i in 0..5 {
                    ui.painter().fill(rect(x + 96.0 + i as f32, y - 4.0 + i as f32, 1.0, 9.0 - 2.0 * i as f32), 0.0, Color::hex(0x4F86C9));
                }
                link(ui, x + 106.0, y, words, act, acts);
            }
        }
        let rows: [(&str, f32, Vec<(&str, Act)>); 6] = [
            ("Your Computer", 0.0, vec![("my Stuff", Act::Go(Place::Stuff)), ("Desktop", folder(self, "my Desktop")), ("Programs", Act::Go(Place::Programs(None)))]),
            ("Photos", 3.0, vec![("my Pictures", Act::Go(Place::Pictures)), ("All pictures", kind(Kind::Picture)), ("Videos", kind(Kind::Video))]),
            ("Documents", 1.0, vec![("my Documents", Act::Go(Place::Documents)), ("Spreadsheets", kind(Kind::Spreadsheet)), ("Slides", kind(Kind::Presentation))]),
            ("Control Panel", 4.0, vec![("All settings", Act::Go(Place::Panel)), ("User accounts", open("ms-settings:yourinfo")), ("Desktop", open("ms-settings:personalization"))]),
            ("Money", 2.0, vec![("Budgets", find(Filter { text: "budget".into(), ..Default::default() })), ("Invoices", find(Filter { text: "invoice".into(), ..Default::default() })), ("Taxes", find(Filter { text: "tax".into(), ..Default::default() }))]),
            ("Help", 5.0, vec![("Get help from Microsoft", open("https://support.microsoft.com/windows"))]),
        ];
        for (n, (title, icon, links)) in rows.into_iter().enumerate() {
            let at = vec2(x + 9.0 + half * (n % 2) as f32, y + 90.0 + 48.0 * (n / 2) as f32);
            self.search_part(ui, rect(180.0 + 40.0 * icon, 284.0, 38.0, 33.0), at);
            look::line(ui, title, 11.6, Weight::Bold, HEAD, at.x + 46.0, at.y + 9.0);
            let mut x = at.x + 46.0;
            for (n, (words, act)) in links.iter().enumerate() {
                if n > 0 {
                    x += look::line(ui, "|", 10.6, Weight::Regular, Color::hex(0x5F87C4), x, at.y + 25.0) + 6.0;
                }
                x += link(ui, x, at.y + 25.0, words, act, acts) + 6.0;
            }
        }

        let year = shelf::date(shelf::now()).wYear;
        let days = |n: u64| find(Filter { when: When::Days(n), ..Default::default() });
        let also = [
            ("Find files *from today*", days(1)),
            ("Find files *from this week*", days(7)),
            ("Find files *from this year*", find(Filter { when: When::Year(year), ..Default::default() })),
            ("Find *music*", kind(Kind::Music)),
        ];
        let things = [
            ("Write an *e-mail* message", Act::Mail(mail::Do::Write)),
            ("Change the *desktop picture*", open("ms-settings:personalization-background")),
            ("Listen to *your music*", Act::Go(Place::Music)),
            ("Look at pictures *by day*", Act::Go(Place::Pictures)),
            ("Scan for *viruses*", open("windowsdefender:")),
            ("*Free up* space", open("ms-settings:storagesense")),
            ("*Internet* settings", open("ms-settings:network")),
            ("Check for *updates*", open("ms-settings:windowsupdate")),
            ("Set up *printers*", open("ms-settings:printers")),
            ("Take *programs* off", open("ms-settings:appsfeatures")),
        ];
        let (a, b) = if two {
            let x = x + left + 14.0;
            (rect(x, top + 112.0, wide - left - 14.0, 124.0), rect(x, top + 256.0, wide - left - 14.0, 246.0))
        } else {
            let y = y + 244.0;
            (rect(x, y, half - 6.0, 124.0), rect(x + half + 6.0, y, half - 6.0, 246.0))
        };
        panel(ui, a, "You might also like to\u{2026}");
        for (n, (words, act)) in also.iter().enumerate() {
            let y = a.min.y + 45.0 + 20.0 * n as f32;
            if let Some(art) = self.art {
                look::part(&mut ui.painter(), art[3], OLD, rect(51.0, 0.0, 41.0, 37.0), rect(a.min.x + 9.0, y - 7.5, 16.6, 15.0));
            }
            link(ui, a.min.x + 31.0, y, words, act, acts);
        }
        panel(ui, b, "Top Things To Do");
        for (n, (words, act)) in things.iter().enumerate() {
            let y = b.min.y + 46.0 + 20.0 * n as f32;
            let l = ui.layout_text(&(n + 1).to_string(), &TextStyle::new(10.6));
            ui.painter().text(vec2(b.min.x + 23.0 - l.size.x, (y - l.size.y / 2.0).round()), &l, HEAD);
            link(ui, b.min.x + 31.0, y, words, act, acts);
        }
        ui.clip = whole;
        let height = b.max.y.max(y + 234.0) - top + 8.0;
        if height > area.height()
            && let Some(a) = self.art
        {
            window::bar(ui, a[4], 0, bar, area, (area.min.y + 4.0, area.max.y - 40.0), height, &mut self.scroll);
        } else {
            self.scroll = 0.0;
        }
    }

    /// Contacts whose name or address fits a search, above the files. Returns how high they are.
    pub(super) fn found_people(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) -> f32 {
        let Place::Find(None, Filter { text, .. }) = self.place.clone() else { return 0.0 };
        if text.trim().is_empty() {
            return 0.0;
        }
        let all = self.people_with(&text);
        if all.is_empty() {
            return 0.0;
        }
        let shown = &all[..all.len().min(2)];
        let b = rect(area.min.x, area.min.y, area.width() - 4.0, 26.0);
        let mut p = ui.painter();
        p.gradient(b, 5.0, Color::white(0.75), Color::white(0.0), vec2(0.0, 1.0));
        p.fill(rect(b.min.x + 5.0, b.min.y, b.width() - 10.0, 1.0), 0.0, LIGHT.alpha(0.5));
        drop(p);
        two(ui, &format!("{} ", all.len()), if all.len() == 1 { "contact" } else { "contacts" }, 15.5, b.min.x + 8.0, b.min.y + 12.0);
        if all.len() > shown.len() {
            let l = ui.layout_text("show all", &TextStyle::new(10.8));
            if link(ui, Id::new("all contacts"), "show ", "all", b.max.x - 12.0 - l.size.x, b.min.y + 12.0, false).0 {
                acts.push(Act::GoWith(Place::Contacts, text.clone()));
            }
        }
        let mut y = b.min.y + 31.0;
        for (n, who) in shown.iter().enumerate() {
            let r = rect(b.min.x + 4.0, y, b.width() - 8.0, 44.0);
            let res = look::press(ui, Id::new(("found", n)), &who.name, r);
            if res.hovered {
                ui.painter().fill(r, 3.0, LIGHT.alpha(0.15));
            }
            self.portrait(ui, who, rect(r.min.x + 6.0, r.min.y + 4.0, 36.0, 36.0));
            let x = r.min.x + 54.0;
            let half = ((r.max.x - x) / 2.0).floor();
            for (n, (words, color)) in [(&who.name, DEEP), (&who.job, GREY), (&who.mail, NAME), (&who.phone, NAME)].into_iter().enumerate() {
                let l = look::fit(ui, words, &TextStyle::new(10.8).weight(if n == 0 { Weight::Bold } else { Weight::Regular }), half - 10.0);
                ui.painter().text(vec2(x + half * (n / 2) as f32, (r.min.y + 13.0 + 18.0 * (n % 2) as f32 - l.size.y / 2.0).round()), &l, color);
            }
            ui.focus_ring(res.id, r, 3.0);
            if res.clicked {
                acts.push(Act::GoWith(Place::Contacts, who.name.clone()));
            }
            y += 46.0;
        }
        y - area.min.y + 6.0
    }
}
