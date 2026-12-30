//! The page "my Mail" of the file window, after the mail pages of 2002: folders at the left, the letters, and the one
//! that is chosen beside them.

use super::*;
use crate::post::{self, Account, Ask, Body, Folder, Head, Tell};
use crate::send::{self, How};
use crate::write;

/// The size of the picture with the icons of the original.
pub const ICONS: Vec2 = vec2(240.0, 140.0);
pub const SHEET: &[u8] = include_bytes!("../../assets/mail-page.png");
/// So far back, a letter from the sidebar is looked for.
const FAR_BACK: usize = 1000;
const ROW: f32 = 32.0;
const NEW: Color = Color::hex(0x4B9BF5);
const TEXT: Color = Color::hex(0x2A3340);
/// Where Google makes passwords for single programs.
const PASSWORDS: &str = "https://myaccount.google.com/apppasswords";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sorting {
    Date,
    From,
    Subject,
    Size,
}

#[derive(Clone, Debug)]
pub enum Do {
    Folder(String),
    Sort(Sorting, bool),
    Unread,
    Older,
    Write,
    Answer(How),
    /// Makes the sender a contact.
    Keep,
    /// Whether the chosen letters were read.
    Seen(bool),
    /// Moves the chosen letters to this folder.
    Move(String),
    Web,
    SignIn,
    SignOut,
}

pub struct Mail {
    /// To the thread that talks to Gmail, once there is an account.
    asks: Option<mpsc::Sender<Ask>>,
    /// Gmail has accepted the account.
    signed: bool,
    pub address: String,
    pub password: String,
    pub folders: Vec<Folder>,
    folder: String,
    pub heads: Vec<Head>,
    count: usize,
    pub chosen: BTreeSet<u32>,
    last: Option<u32>,
    pub bodies: HashMap<u32, Body>,
    /// What was read or moved here, for a list that was sent before may not know that yet.
    seen: HashSet<u32>,
    gone: HashSet<u32>,
    unread: bool,
    sort: Sorting,
    newest: bool,
    pub pane: bool,
    scroll: f32,
    follow: bool,
    works: bool,
    pub error: Option<String>,
    /// The letter that was clicked in the sidebar.
    pub goto: Option<u32>,
}

impl Default for Mail {
    fn default() -> Self {
        Mail {
            asks: None,
            signed: false,
            address: String::new(),
            password: String::new(),
            folders: Vec::new(),
            folder: post::INBOX.into(),
            heads: Vec::new(),
            count: 0,
            chosen: BTreeSet::new(),
            last: None,
            bodies: HashMap::new(),
            seen: HashSet::new(),
            gone: HashSet::new(),
            unread: false,
            sort: Sorting::Date,
            newest: true,
            pane: true,
            scroll: 0.0,
            follow: false,
            works: false,
            error: None,
            goto: None,
        }
    }
}

fn day(at: u64) -> String {
    let (d, now) = (shelf::date(at), shelf::date(shelf::now()));
    match () {
        _ if at / shelf::DAY == shelf::now() / shelf::DAY => format!("Today {}", clock(at)),
        _ if d.wYear == now.wYear => format!("{} {}", shelf::month(d.wMonth), d.wDay),
        _ => format!("{} {}, {}", &shelf::month(d.wMonth)[..3], d.wDay, d.wYear),
    }
}

impl Files {
    pub(super) fn mail(&self) -> bool {
        self.place == Place::Mail
    }

    /// Signs in with the account that is kept, if there is one.
    pub(super) fn start_mail(&mut self) {
        match &self.post.asks {
            Some(asks) => _ = asks.send(Ask::Check),
            None => {
                if let Some(a) = post::account() {
                    self.post.address = a.address.clone();
                    self.follow_mail(a, false);
                }
            }
        }
    }

    fn follow_mail(&mut self, a: Account, new: bool) {
        let (to, waker) = (self.news.0.clone(), self.waker.clone());
        self.post.works = true;
        self.post.asks = Some(post::follow(a, new, move |t| {
            let ok = to.send(News::Post(t)).is_ok();
            if let Some(w) = &waker {
                w.wake();
            }
            ok
        }));
    }

    pub(super) fn take_post(&mut self, t: Tell) {
        let m = &mut self.post;
        // The user has signed out.
        if m.asks.is_none() {
            return;
        }
        match t {
            Tell::In(folders) => {
                (m.folders, m.signed) = (folders, true);
                m.password.clear();
                m.error = None;
            }
            Tell::Heads(folder, mut heads, count) if folder == m.folder => {
                heads.retain(|h| !m.gone.contains(&h.uid));
                for h in &mut heads {
                    h.new &= !m.seen.contains(&h.uid);
                }
                m.chosen.retain(|u| heads.iter().any(|h| h.uid == *u));
                (m.heads, m.count) = (heads, count);
                m.error = None;
                if let Some(uid) = m.goto.take_if(|u| m.heads.iter().any(|h| h.uid == *u)) {
                    m.follow = true;
                    self.choose_letter(uid, false, false);
                } else if m.goto.is_some() {
                    if m.heads.len() < m.count.min(FAR_BACK) {
                        self.tell_post(Ask::Older);
                    } else {
                        m.goto = None;
                        m.error = Some("That letter is not in the inbox any more, or it is an old one. Gmail has it.".into());
                    }
                }
            }
            Tell::Body(folder, uid, body) if folder == m.folder => _ = m.bodies.insert(uid, body),
            Tell::Done => m.works = false,
            Tell::Failed(why) => {
                // What was to be moved may still be there.
                m.gone.clear();
                m.error = Some(why);
            }
            Tell::Refused => {
                (m.asks, m.signed, m.works) = (None, false, false);
                m.error = Some("Gmail doesn\u{2019}t accept this address with this password. It has to be an app password, not the one you sign in to Google with.".into());
            }
            _ => {}
        }
    }

    fn tell_post(&mut self, ask: Ask) {
        if let Some(asks) = &self.post.asks {
            self.post.works = true;
            let _ = asks.send(ask);
        }
    }

    /// Numbers of the letters that the page shows, in their order.
    pub fn letters_shown(&self) -> Vec<usize> {
        let m = &self.post;
        let words: Vec<String> = self.filter.text.split_whitespace().map(str::to_lowercase).collect();
        let fits = |h: &Head| {
            let all = format!("{} {} {}", h.from, h.address, h.subject).to_lowercase();
            // One that is being read stays.
            (!m.unread || h.new || m.chosen.contains(&h.uid)) && words.iter().all(|w| all.contains(w))
        };
        let mut shown: Vec<usize> = (0..m.heads.len()).filter(|i| fits(&m.heads[*i])).collect();
        shown.sort_by(|a, b| {
            let (a, b) = (&m.heads[*a], &m.heads[*b]);
            // Dates and sizes begin with the largest, and words with A.
            let order = match m.sort {
                Sorting::Date => b.at.cmp(&a.at),
                Sorting::Size => b.size.cmp(&a.size),
                Sorting::From => shelf::natural(&a.from, &b.from),
                Sorting::Subject => shelf::natural(&a.subject, &b.subject),
            };
            if m.newest { order } else { order.reverse() }
        });
        shown
    }

    pub fn choose_letter(&mut self, uid: u32, shift: bool, add: bool) {
        if shift && let Some(last) = self.post.last {
            let shown: Vec<u32> = self.letters_shown().into_iter().map(|i| self.post.heads[i].uid).collect();
            let at = |u: u32| shown.iter().position(|s| *s == u);
            if let (Some(a), Some(b)) = (at(last), at(uid)) {
                self.post.chosen = shown[a.min(b)..=a.max(b)].iter().copied().collect();
            }
            return;
        }
        let m = &mut self.post;
        m.last = Some(uid);
        if add {
            if !m.chosen.remove(&uid) {
                m.chosen.insert(uid);
            }
            return;
        }
        m.chosen = [uid].into();
        if m.pane {
            self.open_letter(uid);
        }
    }

    fn open_letter(&mut self, uid: u32) {
        let folder = self.post.folder.clone();
        self.scroll = 0.0;
        if !self.post.bodies.contains_key(&uid) {
            self.tell_post(Ask::Read(folder, uid));
        }
        self.mark(vec![uid], true);
    }

    fn mark(&mut self, uids: Vec<u32>, seen: bool) {
        let m = &mut self.post;
        let mut changed = Vec::new();
        for h in m.heads.iter_mut().filter(|h| uids.contains(&h.uid) && h.new == seen) {
            h.new = !seen;
            changed.push(h.uid);
            if seen { m.seen.insert(h.uid) } else { m.seen.remove(&h.uid) };
        }
        if !changed.is_empty() {
            let folder = m.folder.clone();
            self.tell_post(Ask::Seen(folder, changed, seen));
        }
    }

    /// The one letter that is chosen.
    fn letter(&self) -> Option<&Head> {
        let m = &self.post;
        m.heads.iter().find(|h| m.chosen.len() == 1 && m.chosen.contains(&h.uid))
    }

    fn folder_of(&self, rank: usize) -> Option<&Folder> {
        self.post.folders.iter().find(|f| f.is(rank))
    }

    /// Where letters go when they are deleted, unless they are there already.
    fn trash(&self) -> Option<String> {
        self.folder_of(Folder::TRASH).map(|f| f.name.clone()).filter(|t| *t != self.post.folder)
    }

    pub(super) fn can_delete(&self) -> bool {
        self.mail() && !self.post.chosen.is_empty() && self.trash().is_some()
    }

    /// The keys and menus of the window, where they mean letters.
    pub(super) fn mail_verb(&mut self, act: &Act) {
        match act {
            Act::Verb("delete") => {
                if let Some(to) = self.trash() {
                    self.mail_act(Do::Move(to));
                }
            }
            Act::All => self.post.chosen = self.letters_shown().into_iter().map(|i| self.post.heads[i].uid).collect(),
            Act::Open => {
                if let Some(uid) = self.letter().map(|h| h.uid) {
                    // A draft is there to go on with.
                    if self.folder_of(Folder::DRAFTS).is_some_and(|f| f.name == self.post.folder) {
                        return write::about(How::Edit, uid, &self.post.folder);
                    }
                    self.post.pane = true;
                    self.open_letter(uid);
                }
            }
            _ => {}
        }
    }

    pub fn mail_act(&mut self, act: Do) {
        match act {
            Do::Folder(f) => {
                let old = std::mem::take(&mut self.post);
                self.post = Mail { folder: f.clone(), heads: Vec::new(), count: 0, chosen: BTreeSet::new(), bodies: HashMap::new(), seen: HashSet::new(), gone: HashSet::new(), last: None, scroll: 0.0, error: None, goto: None, ..old };
                self.scroll = 0.0;
                self.tell_post(Ask::Open(f));
            }
            Do::Sort(by, newest) => (self.post.sort, self.post.newest, self.post.follow) = (by, newest, true),
            Do::Unread => (self.post.unread, self.post.scroll) = (!self.post.unread, 0.0),
            Do::Older => self.tell_post(Ask::Older),
            Do::Write => write::to(""),
            Do::Answer(how) => {
                if let Some(uid) = self.letter().map(|h| h.uid) {
                    write::about(how, uid, &self.post.folder);
                }
            }
            Do::Keep => {
                if let Some((name, mail)) = self.letter().map(|h| (h.from.clone(), h.address.clone())) {
                    self.add_person(&name, &mail);
                }
            }
            Do::Seen(seen) => self.mark(self.post.chosen.iter().copied().collect(), seen),
            Do::Move(to) => {
                let uids: Vec<u32> = std::mem::take(&mut self.post.chosen).into_iter().collect();
                if uids.is_empty() {
                    return;
                }
                self.post.heads.retain(|h| !uids.contains(&h.uid));
                self.post.count = self.post.count.saturating_sub(uids.len());
                self.post.gone.extend(&uids);
                self.tell_post(Ask::Move(self.post.folder.clone(), uids, to));
            }
            Do::Web => {
                // shortcut: opens the first account in the browser, ask for the number if someone has more.
                apps::open(&self.letter().filter(|h| h.thread != 0).map_or("https://mail.google.com/mail/".into(), |h| format!("https://mail.google.com/mail/#all/{:x}", h.thread)));
            }
            Do::SignIn => {
                let m = &mut self.post;
                m.address = m.address.trim().into();
                if !m.address.is_empty() && !m.address.contains('@') {
                    m.address += "@gmail.com";
                }
                m.error = None;
                if m.address.is_empty() || m.password.trim().is_empty() {
                    m.error = Some("Type your address and the app password first.".into());
                } else if !m.address.is_ascii() || !m.password.trim().is_ascii() {
                    m.error = Some("An address and an app password only have plain letters.".into());
                } else {
                    let a = Account { address: m.address.clone(), password: m.password.clone() };
                    self.follow_mail(a, true);
                }
            }
            Do::SignOut => {
                post::forget();
                self.post = Mail::default();
            }
        }
    }

    pub(super) fn icon(&self, ui: &mut Ui, from: Rect, to: Vec2, level: f32) {
        if let Some(a) = self.art {
            let uv = Rect { min: vec2(from.min.x / ICONS.x, from.min.y / ICONS.y), max: vec2(from.max.x / ICONS.x, from.max.y / ICONS.y) };
            ui.painter().image(Rect::from_min_size(to, from.size()), 0.0, a[8], uv, Color::white(level));
        }
    }

    /// The buttons of the original, right of the one for the tasks.
    pub(super) fn mail_tools(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Act>) {
        let (some, one, trash) = (!self.post.chosen.is_empty(), self.letter().is_some(), self.trash());
        self.icon_tools(ui, f, acts, vec![
            ("Write New Mail", rect(0.0, 0.0, 19.0, 22.0), true, Act::Mail(Do::Write)),
            ("Delete", rect(36.0, 0.0, 21.0, 22.0), some && trash.is_some(), Act::Verb("delete")),
            ("Reply", rect(72.0, 0.0, 20.0, 22.0), one, Act::Mail(Do::Answer(How::Reply))),
            ("Forward", rect(108.0, 0.0, 19.0, 22.0), one, Act::Mail(Do::Answer(How::Forward))),
            ("Send and Receive", rect(144.0, 0.0, 33.0, 22.0), self.post.signed, Act::Refresh),
            ("Change View", rect(180.0, 0.0, 27.0, 22.0), true, Act::Preview),
        ]);
    }

    /// Buttons with these icons, right of the one for the tasks.
    pub(super) fn icon_tools(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Act>, tools: Vec<(&str, Rect, bool, Act)>) {
        let mut x = f.min.x + 146.0;
        for (n, (label, from, can, act)) in tools.into_iter().enumerate() {
            let wide = from.width();
            let l = ui.layout_text(label, &TextStyle::new(10.4).weight(Weight::Medium));
            let b = rect(x, f.min.y + 118.0, wide + l.size.x + 17.0, 24.0);
            if b.max.x > f.max.x - FAR - 6.0 {
                break;
            }
            if can {
                let r = look::press(ui, Id::new(("mail tool", n)), label, b);
                if r.hovered {
                    self.glow(ui, b, 1.0);
                }
                ui.focus_ring(r.id, b, 3.0);
                if r.clicked {
                    acts.push(act);
                }
            }
            self.icon(ui, from, vec2(x + 6.0, (b.center().y - from.height() / 2.0).round()), if can { 1.0 } else { 0.4 });
            look::shaded(&mut ui.painter(), &l, vec2(x + wide + 10.0, (b.center().y - l.size.y / 2.0).round()), Color::white(if can { 1.0 } else { 0.5 }), &ON_WINDOW);
            x = b.max.x + 8.0;
        }
    }

    /// The left column of this page. Returns where it ends.
    pub(super) fn left_of_mail(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        if !self.post.signed {
            return y;
        }
        if let Some(f) = self.unfold(ui, "email ", "tasks", 16.5, x, &mut y) {
            y += 23.0;
            let mut tasks = vec![(if self.post.unread { "Show all" } else { "Show unread" }, 0, Act::Mail(Do::Unread)), ("Find a message", 1, Act::Search)];
            if !self.post.chosen.is_empty() {
                let new = self.post.heads.iter().any(|h| h.new && self.post.chosen.contains(&h.uid));
                tasks.push((if new { "Mark as read" } else { "Mark as unread" }, 0, Act::Mail(Do::Seen(new))));
                let away = [Folder::TRASH, Folder::JUNK].iter().any(|r| self.folder_of(*r).is_some_and(|f| f.name == self.post.folder));
                if away {
                    tasks.push(("Move to the inbox", 2, Act::Mail(Do::Move(post::INBOX.into()))));
                }
            }
            if let Some(h) = self.letter() {
                tasks.push(("Reply to all", 0, Act::Mail(Do::Answer(How::ReplyAll))));
                if send::is_address(&h.address) && !self.people.all.iter().any(|p| p.mail.eq_ignore_ascii_case(&h.address)) && !h.address.eq_ignore_ascii_case(&self.post.address) {
                    tasks.push(("Add to contacts", 3, Act::Mail(Do::Keep)));
                }
            }
            tasks.push(("Open Gmail", 0, Act::Mail(Do::Web)));
            tasks.push(("Sign out", 3, Act::Mail(Do::SignOut)));
            for (n, (name, icon, act)) in tasks.into_iter().enumerate() {
                self.icon(ui, rect(36.0 * icon as f32, 28.0, 19.0, 19.0), vec2(x, y - 9.0), 1.0);
                if self.words(ui, Id::new(("mail", n)), name, "", x + 22.0, y, false) {
                    acts.push(act);
                }
                y += 21.0;
            }
            self.folded(ui, f, &mut y);
        }
        y += 14.0;
        if let Some(f) = self.unfold(ui, "mail ", "folders", 16.5, x, &mut y) {
            y += 23.0;
            for f in self.post.folders.clone() {
                let on = f.name == self.post.folder;
                self.icon(ui, rect(72.0, 28.0, 19.0, 17.0), vec2(x, y - 8.0), 1.0);
                let title = if f.title.chars().count() > 20 { f.title.chars().take(19).chain(['\u{2026}']).collect() } else { f.title.clone() };
                if self.words(ui, Id::new(("mail folder", &f.name)), if on { "" } else { &title }, if on { &title } else { "" }, x + 22.0, y, on) && !on {
                    acts.push(Act::Mail(Do::Folder(f.name)));
                }
                y += 20.0;
            }
            self.folded(ui, f, &mut y);
        }
        y += 14.0;
        if let Some(f) = self.unfold(ui, "filter ", "email", 16.5, x, &mut y) {
            y += 22.0;
            look::line(ui, "Containing:", 10.8, Weight::Regular, GREY, x + 4.0, y);
            let r = self.field(ui, x, y + 9.0, 130.0);
            let mut text = self.filter.text.clone();
            self.edit(ui, "filter", &mut text, "type here", r, 10.8, 0);
            if text != self.filter.text {
                self.post.scroll = 0.0;
                acts.push(Act::Filter(Filter { text, ..self.filter.clone() }));
            }
            y += 44.0;
            self.folded(ui, f, &mut y);
        }
        y
    }

    pub(super) fn mail_page(&mut self, ui: &mut Ui, page: Rect, bar: f32, acts: &mut Vec<Act>) {
        if !self.post.signed {
            return self.sign_in(ui, page, acts);
        }
        let pane = self.post.pane && page.width() > 470.0;
        // The end of the list, where its bar is.
        let end = if pane { page.min.x + (page.width() * 0.4).clamp(230.0, 340.0) } else { bar };
        let title = self.post.folders.iter().find(|f| f.name == self.post.folder).map_or("", |f| &f.title).to_string();
        let w = look::line(ui, "mail: ", 26.0, Weight::Medium, Color::hex(0xA9B2BF), page.min.x + 10.0, page.min.y + 24.0);
        let l = look::fit(ui, &title, &TextStyle::new(26.0), end - page.min.x - w - 12.0);
        ui.painter().text(vec2(page.min.x + 10.0 + w, (page.min.y + 24.0 - l.size.y / 2.0).round()), &l, Color::hex(0xB4BCC8));

        let (sort, newest) = (self.post.sort, self.post.newest);
        let name = |s: Sorting| match s {
            Sorting::Date => "Date",
            Sorting::From => "Sender",
            Sorting::Subject => "Subject",
            Sorting::Size => "Size",
        };
        let y = page.min.y + 49.0;
        if let Some(at) = self.choice(ui, page.min.x + 10.0, y, "Arranged by:", name(sort)) {
            let all = [Sorting::Date, Sorting::From, Sorting::Subject, Sorting::Size];
            acts.push(Act::Menu(at, all.map(|s| Item { on: s == sort, ..item(name(s), Act::Mail(Do::Sort(s, true))) }).into()));
        }
        let ends = match sort {
            Sorting::Date => ["Newest", "Oldest"],
            Sorting::Size => ["Largest", "Smallest"],
            _ => ["A", "Z"],
        };
        if let Some(at) = self.choice(ui, page.min.x + 126.0, y, ends[!newest as usize], "on Top") {
            acts.push(Act::Menu(at, [true, false].map(|n| Item { on: n == newest, ..item(&format!("{} on Top", ends[!n as usize]), Act::Mail(Do::Sort(sort, n))) }).into()));
        }
        // What is going on, at the bottom as in 2002.
        let status = match &self.post.error {
            Some(e) => e.clone(),
            None if self.post.works => "receiving\u{2026}".into(),
            None => format!("{} of {} letters", self.post.heads.len(), self.post.count),
        };
        let l = look::fit(ui, &status, &TextStyle::new(10.4), page.width() - 40.0);
        ui.painter().text(vec2(page.min.x + 10.0, page.max.y - 16.0), &l, if self.post.error.is_some() { Color::hex(0xB03A2E) } else { LIGHT });

        let list = Rect { min: vec2(page.min.x, page.min.y + 64.0), max: vec2(end - 2.0, page.max.y - 22.0) };
        self.letter_list(ui, list, end, !pane, acts);
        if pane {
            let b = Rect { min: vec2(end + 26.0, page.min.y + 14.0), max: vec2(page.max.x + 16.0, page.max.y - 22.0) };
            self.reading_pane(ui, b, acts);
        }
    }

    fn letter_list(&mut self, ui: &mut Ui, area: Rect, bar: f32, wide: bool, acts: &mut Vec<Act>) {
        let shown = self.letters_shown();
        let older = self.post.heads.len() < self.post.count;
        let tall = shown.len() as f32 * ROW + if older { 30.0 } else { 0.0 } + 4.0;
        self.letter_keys(ui, &shown);
        if std::mem::take(&mut self.post.follow)
            && let Some(n) = shown.iter().position(|i| Some(self.post.heads[*i].uid) == self.post.last)
        {
            let y = n as f32 * ROW;
            self.post.scroll = self.post.scroll.min(y).max(y + ROW - area.height());
        }
        let whole = ui.clip;
        ui.clip = area;
        if shown.is_empty() && !self.post.works {
            let why = if self.post.heads.is_empty() { "There is nothing in this folder." } else { "No letter here fits." };
            look::line(ui, why, 10.8, Weight::Regular, GREY, area.min.x + 12.0, area.min.y + 14.0);
        }
        let top = area.min.y - self.post.scroll;
        let room = area.width() - 8.0;
        let first = (self.post.scroll / ROW) as usize;
        for (n, i) in shown.iter().enumerate().skip(first).take((area.height() / ROW) as usize + 2) {
            let h = self.post.heads[*i].clone();
            let b = rect(area.min.x + 2.0, top + n as f32 * ROW, room, ROW);
            let r = look::press(ui, Id::new(("letter", h.uid)), &format!("{}{} from {}", if h.new { "New: " } else { "" }, h.subject, h.from), b);
            if self.post.chosen.contains(&h.uid) {
                let mut p = ui.painter();
                p.gradient(b.shrink(1.0), 3.0, Color::WHITE, Color::hex(0xF7F3E4), vec2(0.0, 1.0));
                p.stroke(b.shrink(1.0), 3.0, 1.0, Color::hex(0x6E9BD0));
            } else if r.hovered {
                ui.painter().fill(b, 3.0, LIGHT.alpha(0.12));
            }
            self.icon(ui, rect(if h.new { 0.0 } else { 36.0 }, 56.0, 23.0, if h.new { 30.0 } else { 32.0 }), vec2(b.min.x + 3.0, b.min.y + 1.0), 1.0);
            let (dark, light) = if h.new { (DEEP, NEW) } else { (TEXT, GREY) };
            let (x, right) = (b.min.x + 32.0, b.max.x - 6.0);
            let date = ui.layout_text(&day(h.at), &TextStyle::new(10.2));
            let side = if wide { 210.0 } else { date.size.x + 8.0 };
            let line = |ui: &mut Ui, text: &str, weight: Weight, color: Color, y: f32, room: f32| {
                let l = look::fit(ui, text, &TextStyle::new(10.8).weight(weight), room);
                ui.painter().text(vec2(x, (b.min.y + y - l.size.y / 2.0).round()), &l, color);
            };
            line(ui, &h.from, if h.new { Weight::Bold } else { Weight::Medium }, dark, 10.0, right - x - if wide { side } else { 0.0 });
            line(ui, &h.subject, Weight::Regular, light, 23.0, right - x - side);
            let at = if wide { right - 200.0 } else { right - date.size.x };
            ui.painter().text(vec2(at, (b.min.y + 23.0 - date.size.y / 2.0).round()), &date, light);
            if wide {
                look::line(ui, &shelf::size(h.size), 10.2, Weight::Regular, light, right - 62.0, b.min.y + 23.0);
            }
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                let m = ui.ctx.input.modifiers;
                self.choose_letter(h.uid, m.shift, m.command);
            }
            if r.double_clicked {
                acts.push(Act::Open);
            }
        }
        if older && link(ui, Id::new("older"), "show ", "older letters", area.min.x + 34.0, top + shown.len() as f32 * ROW + 14.0, false).0 {
            acts.push(Act::Mail(Do::Older));
        }
        ui.clip = whole;
        self.bar_at(ui, 0, bar, area, tall);
    }

    /// A scroll bar for the list, or for the letter beside it.
    fn bar_at(&mut self, ui: &mut Ui, n: usize, x: f32, area: Rect, tall: f32) {
        let scroll = if n == 0 { &mut self.post.scroll } else { &mut self.scroll };
        if tall > area.height()
            && let Some(a) = self.art
        {
            window::bar(ui, a[4], n, x, area, (area.min.y + 10.0, area.max.y - 10.0), tall, scroll);
        } else {
            *scroll = 0.0;
        }
    }

    fn letter_keys(&mut self, ui: &mut Ui, shown: &[usize]) {
        if self.typing || self.menu.is_some() || shown.is_empty() {
            return;
        }
        let at = shown.iter().position(|i| Some(self.post.heads[*i].uid) == self.post.last);
        let (keys, m) = (ui.ctx.input.keys.clone(), ui.ctx.input.modifiers);
        for (key, _) in keys.iter().filter(|_| !m.alt) {
            let step = |by: isize| at.map_or(0, |i| i.saturating_add_signed(by).min(shown.len() - 1));
            let to = match key {
                Key::Up => step(-1),
                Key::Down => step(1),
                Key::PageUp => step(-10),
                Key::PageDown => step(10),
                Key::Home => 0,
                Key::End => shown.len() - 1,
                _ => continue,
            };
            self.post.follow = true;
            let uid = self.post.heads[shown[to]].uid;
            self.choose_letter(uid, m.shift, false);
            if m.shift {
                self.post.follow = false;
            }
            ui.ctx.request_repaint();
        }
    }

    fn reading_pane(&mut self, ui: &mut Ui, b: Rect, acts: &mut Vec<Act>) {
        let mut p = ui.painter();
        p.fill(b, 8.0, Color::white(0.8));
        p.gradient(Rect { max: vec2(b.max.x, b.min.y + 52.0), ..b }, 8.0, Color::hex(0xA9CEFA), Color::hex(0xA9CEFA).alpha(0.0), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 8.0, 1.0, Color::hex(0x5F9BE3));
        let Some(h) = self.letter().cloned() else {
            let words = if self.post.chosen.is_empty() { "Choose a letter to read it here.".into() } else { format!("{} letters are chosen.", self.post.chosen.len()) };
            look::line(ui, &words, 11.0, Weight::Regular, NAME, b.min.x + 18.0, b.min.y + 24.0);
            return;
        };
        ui.opacity *= self.fresh(ui.ctx, Id::new("letter"), h.uid);
        let x = b.min.x + 18.0;
        let room = b.width() - 50.0;
        let mut y = b.min.y + 16.0;
        let mut line = |ui: &mut Ui, text: &str, size: f32, weight: Weight, color: Color| {
            let l = look::shorten(ui, text, &TextStyle::new(size).weight(weight).wrap(room), |l| l.size.y < size * 3.2);
            ui.painter().text(vec2(x, y.round()), &l, color);
            y += l.size.y + 3.0;
        };
        line(ui, &h.subject, 13.0, Weight::Bold, Color::hex(0x1F7F8C));
        // Anyone can choose their name, so the address is always there too.
        line(ui, &if h.from == h.address { format!("From: {}", h.from) } else { format!("From: {} <{}>", h.from, h.address) }, 10.8, Weight::Regular, DEEP);
        if !h.to.is_empty() {
            line(ui, &format!("To: {}", h.to), 10.8, Weight::Regular, DEEP);
        }
        line(ui, &when(h.at), 10.8, Weight::Regular, NAME);
        let body = self.post.bodies.get(&h.uid).cloned();
        if let Some(files) = body.as_ref().map(|b| b.files.join(", ")).filter(|f| !f.is_empty()) {
            self.icon(ui, rect(144.0, 28.0, 18.0, 19.0), vec2(x - 3.0, y - 2.0), 1.0);
            let l = look::fit(ui, &files, &TextStyle::new(10.8), room - 18.0);
            ui.painter().text(vec2(x + 18.0, y.round()), &l, GREY);
            y += l.size.y + 4.0;
        }
        y += 8.0;
        if link(ui, Id::new("in gmail"), "open in ", "Gmail", x, y, false).0 {
            acts.push(Act::Mail(Do::Web));
        }
        look::line(ui, "with pictures, links and attachments", 10.8, Weight::Regular, GREY, x + 78.0, y);
        y += 14.0;
        let area = Rect { min: vec2(b.min.x + 4.0, y), max: b.max - vec2(4.0, 6.0) };
        let Some(body) = body else {
            let words = if self.post.works { "Getting the letter\u{2026}" } else { "The letter could not be read. Click it to try again." };
            look::line(ui, words, 11.0, Weight::Regular, GREY, x, y + 14.0);
            return;
        };
        let whole = ui.clip;
        ui.clip = area;
        let style = TextStyle::new(11.6).wrap(room);
        let mut at = area.min.y + 6.0 - self.scroll;
        let from = at;
        if body.text.is_empty() {
            look::line(ui, "This letter has no text. Open it in Gmail to see it.", 11.0, Weight::Regular, GREY, x, at + 8.0);
        }
        for text in body.text.lines() {
            let l = ui.layout_text(if text.is_empty() { " " } else { text }, &style);
            if at + l.size.y > area.min.y && at < area.max.y {
                ui.painter().text(vec2(x, at.round()), &l, TEXT);
            }
            at += l.size.y;
        }
        ui.clip = whole;
        self.bar_at(ui, 1, b.max.x - 26.0, area, at - from + 16.0);
    }

    /// Where the user signs in.
    fn sign_in(&mut self, ui: &mut Ui, page: Rect, acts: &mut Vec<Act>) {
        let x = page.min.x + 30.0;
        let mut y = page.min.y + 40.0;
        let w = look::line(ui, "my ", 31.0, Weight::Regular, Color::hex(0x5C9EEA), x, y);
        look::line(ui, "Mail", 31.0, Weight::Regular, Color::hex(0x2466BD), x + w, y);
        self.icon(ui, rect(72.0, 56.0, 43.0, 37.0), vec2(x + w + 72.0, y - 18.0), 1.0);
        y += 44.0;
        // An account that is kept signs in by itself.
        if self.post.asks.is_some() && self.post.password.is_empty() {
            let words = self.post.error.clone().unwrap_or_else(|| "Getting your mail\u{2026}".into());
            look::line(ui, &words, 11.6, Weight::Regular, GREY, x, y);
            return;
        }
        two(ui, "sign in to ", "Gmail", 16.5, x, y);
        y += 26.0;
        let room = (page.max.x - x - 10.0).min(430.0);
        let text = |ui: &mut Ui, words: &str, color: Color, y: &mut f32| {
            let l = ui.layout_text(words, &TextStyle::new(11.2).wrap(room));
            ui.painter().text(vec2(x, *y), &l, color);
            *y += l.size.y + 8.0;
        };
        text(ui, "This page needs an app password: 16 letters that Google makes for one program. Your own password stays with you, and you can take the app password back at any time. Google only makes one if 2-Step Verification is on.", GREY, &mut y);
        y += 6.0;
        if link(ui, Id::new("make password"), "1.  make an ", "app password", x, y, false).0 {
            apps::open(PASSWORDS);
        }
        y += 24.0;
        look::line(ui, "2.  type both here:", 10.8, Weight::Regular, LIGHT, x, y);
        y += 24.0;
        let (mut enter, mut fields) = (false, [std::mem::take(&mut self.post.address), std::mem::take(&mut self.post.password)]);
        for (n, (label, name, hint)) in [("Gmail address", "account", "name@gmail.com"), ("App password", "password", "16 letters")].into_iter().enumerate() {
            look::line(ui, label, 10.8, Weight::Regular, GREY, x + 4.0, y + 9.0);
            let r = self.field(ui, x + 96.0, y, 220.0);
            enter |= self.edit(ui, name, &mut fields[n], hint, r, 10.8, 0).0;
            y += 28.0;
        }
        [self.post.address, self.post.password] = fields;
        y += 8.0;
        let works = self.post.works && self.post.asks.is_some();
        let clicked = look::button(ui, "sign in", if works { "Signing in\u{2026}" } else { "Sign in" }, rect(x + 96.0, y, 96.0, 24.0));
        if (clicked || enter) && !works {
            acts.push(Act::Mail(Do::SignIn));
        }
        y += 38.0;
        if let Some(e) = self.post.error.clone() {
            text(ui, &e, Color::hex(0xB03A2E), &mut y);
        }
        text(ui, "Windows keeps the password in its Credential Manager, and it is only sent to Gmail.", GREY, &mut y);
    }
}
