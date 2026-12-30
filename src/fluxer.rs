//! "my Fluxer": a client for fluxer.com that looks as a messenger could have in 2002, after `docs/mockups/discord.html`. It is not made by
//! Fluxer, which allows other clients. The user signs in with a code, and everything that is read stays in memory.

pub mod link;
#[cfg(test)]
pub mod pretend;
pub mod ring;
pub mod state;
pub mod words;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::OnceLock;
use std::time::Duration;

use rust_glass::{Painter, Waker, WindowIcon};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::text_edit::TextEdit;
use rust_glass::winit::event::WindowEvent;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::cube::{self, Cube};
use crate::files::mail::{ICONS, SHEET};
use crate::files::{self, DESIGN, LIST, OLD, two};
use crate::look::ON_WINDOW;
use crate::picture::{self, Picture};
use crate::window::{self, FAR, LIGHT, NEAR};
use crate::{apps, look, piece, shelf, shell, web};

use link::{Ask, Begin, Draft, Link, News};
use words::{Kind, Look};
use state::{ASKED, ASKS, BLOCKED, Board, Channel, Extra, FRIEND, Guild, Load, Message, Mood, Row, Snow, State, Talk};

/// The window with its shadow.
pub const SIZE: Vec2 = vec2(1160.0 + NEAR + FAR, 790.0 + NEAR + FAR);
const DEEP: Color = Color::hex(0x13529D);
const GREY: Color = Color::hex(0x666666);
const INK: Color = Color::hex(0x23364D);
const PALE: Color = Color::hex(0x7B8BA1);
const WHOLE: Rect = Rect { min: vec2(0.0, 0.0), max: vec2(1.0, 1.0) };
const DOWN: Vec2 = vec2(0.0, 1.0);
/// The size of the sheet with the pictures.
const PICS: Vec2 = vec2(604.0, 310.0);
/// What is in the glass slabs, one below the other: friends, and backs for communities without a picture.
pub const SLABS: &[u8] = include_bytes!("../assets/fluxer-slabs.png");
/// Colors for people, as they have them in the messengers of that time: the picture from top to bottom, and the name.
const COLORS: [[u32; 3]; 7] = [
    [0x9BE3E6, 0x23878F, 0x1B7780],
    [0x7FB7FF, 0x2A66C4, 0x1B63BD],
    [0xFFC07A, 0xD3661C, 0xB4530F],
    [0xB9E08A, 0x4D9A2B, 0x3A7D1D],
    [0xC9B0F7, 0x6B48BF, 0x5C3BB0],
    [0xFFA9BD, 0xCC3F6B, 0xB2325B],
    [0xD8DEE9, 0x7C8BA4, 0x5D6D88],
];
/// The size of their pictures in the row of servers, with shadow and reflection, and where the middle of the slab is in it.
const SLAB: f32 = 96.0;
const MIDDLE: Vec2 = vec2(52.0, 34.0);
pub const TITLE: &str = "my Fluxer";
/// So many files go with one message, and none may be larger.
/// shortcut: those who pay for Fluxer may send larger ones. Its address book of limits tells how large.
const FILES: usize = 10;
const LARGEST: u64 = 25 << 20;
/// The page of Fluxer for questions.
const HELP: &str = "https://fluxer.com/help";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At {
    Home,
    /// A community, or 0, and one of its channels.
    In(Snow, Snow),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Stage {
    /// Not signed in, and why.
    Out(String),
    /// A code is on its way.
    Asked,
    /// The code, the page to enter it, and until when it is valid.
    Code(String, String, f64),
    /// Signed in, but nothing came yet.
    Comes,
    In,
}

#[derive(Clone)]
enum Do {
    Go(At),
    Guild(Snow),
    Person(Snow),
    Back,
    Forward,
    Say(&'static str),
    Open(String),
    Members,
    Find,
    New,
    Reply(Option<(Snow, Snow)>),
    Read,
    Smile,
    Send,
    /// The message and the emoji.
    Mark(Snow, state::Mark),
    /// Shows the threads of a channel, or its messages again.
    Threads,
    /// More of them.
    Posts,
    /// Shows only posts with this label, or gives it to the new one.
    Label(Snow),
    /// Begins a thread, about a message or without one.
    Begin(Option<Snow>),
    /// Joins this thread, or leaves it.
    Follow(bool),
    /// Changes this message, or the last own one.
    Change(Option<Snow>),
    Delete(Snow),
    /// Neither answers nor changes a message any more.
    Leave,
    /// Shows what is hidden in a message.
    Uncover(Snow),
    /// Completes a name after an @.
    Name(String),
    Attach,
    Files(Vec<PathBuf>),
    Unfile(usize),
    /// Goes to where communities are joined and friends are asked.
    Add,
    Look,
    Join(String),
    NoJoin,
    Befriend(Snow, bool),
    SignIn,
    Cancel,
    Copy(String),
    SignOut,
    Older(Snow, Snow),
    Again(Snow),
}

/// The sheets with the pictures.
#[derive(Clone, Copy)]
enum Art {
    Parts = 1,
    List,
    Old,
    Mail,
    Pictures,
}

pub struct Fluxer {
    pub state: State,
    pub stage: Stage,
    link: Option<Link>,
    /// Pictures by their address. Those that have not come yet, or don't exist, are empty.
    pics: RefCell<HashMap<String, Option<ImageId>>>,
    /// The slabs of the communities, and the address of the picture inside.
    slabs: HashMap<Snow, (Cube, Option<String>)>,
    /// The slab of the friends, and the large one on the first page.
    friends: Cube,
    hero: Cube,
    pub at: At,
    back: Vec<At>,
    forward: Vec<At>,
    members: bool,
    /// What is typed: the message, the name of a friend, and what to search for.
    pub text: String,
    find: String,
    search: String,
    focus: Option<&'static str>,
    /// The field that had the keyboard in the last frame.
    had: Option<Id>,
    /// The field for messages, and what goes into it with the next frame.
    field: Option<Id>,
    put: Option<String>,
    /// The threads of the open channel are shown, and not its messages.
    list: bool,
    /// A new thread is written, with the message it is about, its name and its labels, and whether it is on its way.
    begin: Option<Option<Snow>>,
    pub title: String,
    labels: Vec<Snow>,
    pub begins: bool,
    /// Only posts with this label are shown.
    label: Option<Snow>,
    /// The message that is answered, and who wrote it.
    reply: Option<(Snow, Snow)>,
    /// The own message that is changed.
    change: Option<Snow>,
    /// The own message that is deleted with a second click, and until when.
    gone: (Snow, f64),
    /// The messages of which the hidden parts are shown.
    open: HashSet<Snow>,
    /// What goes with the next message, how many are on their way, and what the user picks in the window of Windows.
    pub files: Vec<PathBuf>,
    sending: usize,
    picked: (Sender<Vec<PathBuf>>, Receiver<Vec<PathBuf>>),
    /// The invite or the name of someone, and the invite that was looked up.
    add: String,
    invite: Option<(String, String, String)>,
    /// A community to go to once it is there.
    joins: Snow,
    /// When Fluxer was told last that the user writes, and what was read.
    wrote: f64,
    read: f64,
    /// Until when a second click signs out.
    sure: f64,
    /// Why there is no connection.
    lost: Option<String>,
    note: Option<(String, f64)>,
    /// How far the messages, the friends, the channels and the communities are scrolled.
    scroll: [f32; 4],
    /// Shows the newest message, and goes on doing so while the user doesn't scroll up.
    newest: bool,
    low: bool,
    /// How high all messages were, and the same when older ones came above them.
    tall: f32,
    hold: Option<f32>,
    /// Since when this place is shown.
    came: f64,
    /// Another window is in use.
    away: bool,
    art: Option<[ImageId; 7]>,
    hwnd: isize,
}

impl Default for Fluxer {
    fn default() -> Self {
        Fluxer {
            state: State::default(),
            stage: Stage::Out(String::new()),
            link: None,
            pics: RefCell::default(),
            slabs: HashMap::new(),
            friends: Cube::default(),
            hero: Cube::default(),
            at: At::Home,
            back: Vec::new(),
            forward: Vec::new(),
            members: true,
            text: String::new(),
            find: String::new(),
            search: String::new(),
            focus: None,
            had: None,
            field: None,
            put: None,
            list: false,
            begin: None,
            title: String::new(),
            labels: Vec::new(),
            begins: false,
            label: None,
            reply: None,
            change: None,
            gone: (0, 0.0),
            open: HashSet::new(),
            files: Vec::new(),
            sending: 0,
            picked: channel(),
            add: String::new(),
            invite: None,
            joins: 0,
            wrote: f64::MIN,
            read: f64::MIN,
            sure: f64::MIN,
            lost: None,
            note: None,
            scroll: [0.0; 4],
            newest: true,
            low: false,
            tall: 0.0,
            hold: None,
            came: f64::MIN,
            away: false,
            art: None,
            hwnd: 0,
        }
    }
}

/// The slab with the person and the balloon.
pub fn icon() -> Option<Picture> {
    picture::from_png(include_bytes!("../assets/fluxer-icon.png")).ok()
}

/// The channel that a balloon wants to show in this window.
static GOAL: AtomicU64 = AtomicU64::new(0);
static WAKER: OnceLock<Waker> = OnceLock::new();

/// The message with which another process brings a channel.
fn goal_message() -> u32 {
    static NUMBER: OnceLock<u32> = OnceLock::new();
    // SAFETY: the name is static.
    *NUMBER.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LongDays Fluxer")) })
}

unsafe extern "system" fn goal_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if m == goal_message() {
        GOAL.store(l.0 as u64, Ordering::SeqCst);
        if let Some(w) = WAKER.get() {
            w.wake();
        }
        return LRESULT(0);
    }
    // SAFETY: Windows calls this with the arguments that belong to the message.
    unsafe { DefSubclassProc(h, m, w, l) }
}

/// Opens the window, as a process of its own, or brings the open one to the front. It shows this channel, or with 0, what it showed.
pub fn show(channel: Snow) {
    // SAFETY: plain calls. A message shares no memory, and other windows don't know it.
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), &HSTRING::from(TITLE)) {
            if channel != 0 {
                let _ = PostMessageW(Some(h), goal_message(), WPARAM(0), LPARAM(channel as isize));
            }
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return;
        }
    }
    let mut start = std::process::Command::new(std::env::current_exe().unwrap_or_default());
    start.arg("fluxer");
    if channel != 0 {
        start.arg(channel.to_string());
    }
    if let Err(e) = start.spawn() {
        eprintln!("can't open my Fluxer: {e}");
    }
}

pub fn run(channel: Snow) -> Result<(), String> {
    GOAL.store(channel, Ordering::SeqCst);
    let icon = icon().map(|p| WindowIcon { width: p.width, height: p.height, rgba: p.rgba });
    let options = Options { title: TITLE.into(), size: (SIZE.x, SIZE.y), min_size: (720.0, 480.0), icon, ..piece::options("") };
    rust_glass::run(options, Fluxer::default())
}

/// What the user entered to join or ask: the name and the number of a person, or the code of an invite.
pub fn wanted(text: &str) -> Option<(String, Option<String>)> {
    let text = text.trim();
    if let Some((name, n)) = text.rsplit_once('#')
        && !name.is_empty()
        && !name.contains('/')
        && (1..=4).contains(&n.len())
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        return Some((name.trim_start_matches('@').into(), Some(n.into())));
    }
    let code = text.split(['?', '#']).next()?.trim_end_matches('/').rsplit('/').next()?;
    let good = !code.is_empty() && code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    good.then(|| (code.into(), None))
}

fn colors(who: Snow) -> [Color; 3] {
    // The lowest digits are often the same.
    COLORS[(who >> 22) as usize % COLORS.len()].map(Color::hex)
}

/// The first signs of up to two words, for a community without a picture.
fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(2).flat_map(char::to_uppercase).collect()
}

/// The day of a message, in words if it is a recent one.
fn day(at: u64, today: u64) -> String {
    let (day, now) = (at / shelf::DAY, today / shelf::DAY);
    match now.checked_sub(day) {
        Some(0) => "Today".into(),
        Some(1) => "Yesterday".into(),
        _ => files::when(at).trim_end_matches(&files::clock(at)).trim().into(),
    }
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn bytes(n: u64) -> String {
    if n < 1 << 20 { format!("{} KB", n.div_ceil(1024)) } else { format!("{:.1} MB", n as f64 / (1 << 20) as f64) }
}

/// Someone in a small square, as in the messengers of that time.
fn face(p: &mut Painter, who: Snow, picture: Option<ImageId>, r: Rect) {
    let (s, [top, bottom, _]) = (r.width(), colors(who));
    let corner = s * 0.14;
    p.shadow(r.translate(vec2(0.0, 1.0)), corner, 3.0, Color::hex(0x17386A).alpha(0.5));
    p.fill(r.expand(1.5), corner + 1.5, Color::WHITE);
    if let Some(i) = picture {
        return p.image(r, corner, i, WHOLE, Color::WHITE);
    }
    p.gradient(r, corner, top, bottom, DOWN);
    p.gradient(r, corner, Color::white(0.45), Color::white(0.0), vec2(0.5, 0.6));
    let light = Color::white(0.85);
    let clip = p.clip;
    p.clip = clip.intersect(r);
    let c = vec2(r.center().x, r.min.y);
    p.fill(Rect::from_center_size(c + vec2(0.0, s * 0.46), Vec2::splat(s * 0.37)), Corner::Capsule, light);
    p.fill(Rect::from_center_size(c + vec2(0.0, s * 1.02), vec2(s * 0.74, s * 0.68)), s * 0.32, light);
    p.clip = clip;
}

fn dot(p: &mut Painter, mood: Mood, c: Vec2) {
    let (light, deep) = match mood {
        Mood::On => (0x9BE57F, 0x3C9A22),
        Mood::Busy => (0xFF9C85, 0xBF331A),
        Mood::Away => (0xFFD98A, 0xD28C16),
        Mood::Off => (0xE3E8EF, 0x8F9AAC),
    };
    let b = Rect::from_center_size(c, Vec2::splat(9.0));
    p.shadow(b.translate(vec2(0.0, 1.0)), Corner::Capsule, 2.0, Color::black(0.35));
    p.fill(b.expand(1.0), Corner::Capsule, Color::WHITE);
    p.gradient(b, Corner::Capsule, Color::hex(light), Color::hex(deep), DOWN);
}

/// The yellow of what is chosen, with its blue edge.
fn chosen(p: &mut Painter, b: Rect, level: f32) {
    p.gradient(b, 5.0, Color::hex(0xFFFEF9).alpha(level), Color::hex(0xFBF1D6).alpha(level), DOWN);
    p.stroke(b.shrink(0.5), 4.5, 1.0, Color::hex(0x7FB0EE).alpha(level));
}

/// A button with a word, red for what ends something.
fn pill(ui: &mut Ui, id: &str, word: &str, b: Rect, red: bool) -> bool {
    let r = look::press(ui, Id::new(("pill", id)), word, b);
    let mut p = ui.painter();
    let [top, middle, bottom, edge, ink] = if red { [0xFDEEE6, 0xF5B9A3, 0xFBD8C9, 0xDD8A6E, 0xA4301A] } else { [0xE8F3FF, 0xAED2FB, 0xCFE5FE, 0x6DA4E8, 0x13529D] }.map(Color::hex);
    p.fill(b, 5.0, middle);
    let half = b.height() * 0.55;
    p.gradient(rect(b.min.x, b.min.y, b.width(), half), 5.0, top, middle, DOWN);
    p.gradient(Rect { min: b.min + vec2(0.0, half), max: b.max }, 5.0, middle, bottom, DOWN);
    p.fill(b, 5.0, if r.held { Color::black(0.1) } else { Color::white(0.35 * r.hovered as u8 as f32) });
    p.stroke(b.shrink(0.5), 4.5, 1.0, edge);
    let l = ui.layout_text(word, &TextStyle::new(11.2).weight(Weight::Medium));
    ui.painter().text(vec2((b.center().x - l.size.x / 2.0).round(), (b.center().y - l.size.y / 2.0).round()), &l, ink);
    ui.focus_ring(r.id, b, 5.0);
    r.clicked
}

impl Fluxer {
    /// Draws a part of a sheet at `to`, larger or smaller by `scale`.
    fn cut(&self, ui: &mut Ui, art: Art, from: Rect, to: Vec2, scale: f32) {
        let Some(a) = self.art else { return };
        let whole = match art {
            Art::Parts => DESIGN,
            Art::List => LIST,
            Art::Old => OLD,
            Art::Mail => ICONS,
            Art::Pictures => PICS,
        };
        look::part(&mut ui.painter(), a[art as usize], whole, from, Rect::from_min_size(to, from.size() * scale));
    }

    /// A picture from the web, once it is here.
    fn pic(&self, url: &str) -> Option<ImageId> {
        let mut all = self.pics.borrow_mut();
        if let Some(p) = all.get(url) {
            return *p;
        }
        if let Some(l) = &self.link {
            let _ = l.pictures.send(url.into());
            all.insert(url.into(), None);
        }
        None
    }

    fn face(&self, ui: &mut Ui, who: Snow, r: Rect) {
        let p = self.state.face(who).and_then(|f| self.pic(&f));
        face(&mut ui.painter(), who, p, r);
    }

    /// How someone is, and what they say about that.
    fn mood(&self, who: Snow) -> (Mood, &str) {
        let (mood, words) = self.state.moods.get(&who).map_or((Mood::Off, ""), |m| (m.0, &m.1));
        let plain = match mood {
            Mood::On => "Online",
            Mood::Busy => "Do not disturb",
            Mood::Away => "Away",
            Mood::Off => "Offline",
        };
        (mood, if words.is_empty() { plain } else { words })
    }

    /// The community, the friend, or the page itself.
    fn place(&self) -> String {
        match self.at {
            At::Home => "my Fluxer".into(),
            At::In(0, c) => self.state.channel(c).map_or(String::new(), |c| self.state.title(c)),
            At::In(g, _) => self.state.guild(g).map_or(String::new(), |g| g.name.clone()),
        }
    }

    fn ask(&self, a: Ask) {
        if let Some(l) = &self.link {
            let _ = l.asks.send(a);
        }
    }

    fn connect(&mut self, ctx: &Context) {
        self.stage = if link::has_key() { Stage::Comes } else { Stage::Asked };
        self.link = Some(link::start(ctx.waker(), true));
    }

    /// Takes in what came from Fluxer.
    fn hear(&mut self, ctx: &mut Context) {
        let all: Vec<News> = self.link.as_ref().map(|l| l.news.try_iter().collect()).unwrap_or_default();
        for n in all {
            match n {
                News::Code(code, page, left) => {
                    self.stage = Stage::Code(code, page, ctx.time + left);
                }
                News::In(media) => {
                    self.state.media = media;
                    self.stage = Stage::Comes;
                }
                News::Out(why) => {
                    self.pics.take().into_values().flatten().for_each(|p| ctx.remove_image(p));
                    let old = std::mem::take(self);
                    *self = Fluxer { stage: Stage::Out(why), friends: old.friends, hero: old.hero, art: old.art, hwnd: old.hwnd, away: old.away, ..Fluxer::default() };
                }
                News::Event(kind, d) => {
                    self.state.take(&kind, &d, ctx.time);
                    match &kind[..] {
                        "READY" => {
                            self.stage = Stage::In;
                            // What was missed is asked for again.
                            self.load(ctx);
                        }
                        "RESUMED" => self.load(ctx),
                        _ => {}
                    }
                    if kind == "READY" || kind.starts_with("GUILD_") {
                        self.cut_slabs(ctx);
                    }
                    self.arrive(ctx);
                    if matches!(self.at, At::In(_, c) if self.state.channel(c).is_none()) {
                        self.enter(ctx, At::Home);
                    }
                }
                News::Trouble(why) => self.lost = why,
                News::Page(c, before, got) => {
                    if before.is_some() && self.at_channel() == Some(c) {
                        self.hold = Some(self.tall);
                    }
                    self.state.page(c, before, got);
                }
                News::Picture(url, p) => {
                    let Some(p) = p else { continue };
                    if let Some((slab, _)) = self.slabs.values_mut().find(|s| s.1.as_ref() == Some(&url)) {
                        slab.show(ctx, Some(&on_glass(p)));
                    } else {
                        self.pics.borrow_mut().insert(url, Some(p.upload(ctx)));
                    }
                }
                News::Opened(d) => {
                    self.state.take("CHANNEL_CREATE", &d, ctx.time);
                    self.act(ctx, Do::Go(At::In(0, state::id(&d["id"]))));
                }
                News::Failed(why) => self.say(ctx.time, why),
                News::Posts(c, label, from, got) => {
                    // Another label may have been chosen in the meantime.
                    if self.at_channel() != Some(c) || self.label == label {
                        self.state.board(c, from, got);
                    }
                    // Who looks at a forum has seen that there are new posts.
                    if self.at_channel() == Some(c)
                        && self.state.channel(c).is_some_and(Channel::is_forum)
                        && let Some(last) = self.state.seen(c)
                    {
                        self.ask(Ask::ReadAll(vec![(c, last)]));
                    }
                }
                News::Began(d) => {
                    let (guild, thread) = (state::id(&d["guild_id"]), state::id(&d["id"]));
                    self.state.take("THREAD_CREATE", &d, ctx.time);
                    let guild = self.state.channel(thread).map_or(guild, |c| c.guild);
                    // The user may be somewhere else by now.
                    if std::mem::take(&mut self.begins) && self.begin.is_some() {
                        self.act(ctx, Do::Go(At::In(guild, thread)));
                    }
                }
                News::NotBegun(why) => {
                    self.begins = false;
                    self.say(ctx.time, why);
                }
                News::Sent => self.sending = self.sending.saturating_sub(1),
                News::Invite(code, v) => {
                    let count = |n: &str| v[n].as_u64().filter(|n| *n > 0);
                    let name = ["guild", "channel"].iter().find_map(|k| v[*k]["name"].as_str()).unwrap_or("a group");
                    let about = [count("member_count").map(|n| plural(n as usize, "member")), count("presence_count").map(|n| format!("{n} online"))];
                    self.invite = Some((code, crate::post::one_line(name), about.into_iter().flatten().collect::<Vec<_>>().join(", ")));
                }
                News::Joined(guild) => {
                    (self.joins, self.invite) = (guild, None);
                    self.add.clear();
                    self.arrive(ctx);
                }
                News::Unsent(d, why) => {
                    self.say(ctx.time, format!("Not sent: {why}"));
                    if self.at_channel() == Some(d.channel) && self.text.is_empty() && self.files.is_empty() {
                        (self.put, self.files, self.change) = (Some(d.text), d.files, d.change);
                    }
                }
            }
            ctx.request_repaint();
        }
    }

    /// Opens the community that was joined, once Fluxer has told of it.
    fn arrive(&mut self, ctx: &mut Context) {
        if self.joins != 0 && self.state.guild(self.joins).is_some() {
            let guild = std::mem::take(&mut self.joins);
            self.act(ctx, Do::Guild(guild));
        }
    }

    /// Makes the slabs of new communities, and puts in new pictures.
    fn cut_slabs(&mut self, ctx: &Context) {
        self.slabs.retain(|id, _| self.state.guilds.iter().any(|g| g.id == *id));
        let Ok(sheet) = picture::from_png(SLABS) else { return };
        for g in &self.state.guilds {
            let icon = self.state.icon(g);
            let have = self.slabs.get(&g.id).map(|s| &s.1);
            if have == Some(&icon) {
                continue;
            }
            if have.is_none() || icon.is_none() {
                // The backs of the slabs from the design, and letters before them.
                let mut parts = part(&sheet, 1 + (g.id >> 22) as usize % 5);
                if let Some(l) = picture::letters(&initials(&g.name), 128) {
                    for (to, from) in parts.rgba.chunks_exact_mut(256 * 4).zip(l.rgba.chunks_exact(128 * 4)) {
                        to[128 * 4..].copy_from_slice(from);
                    }
                }
                let mut slab = Cube::with(ctx, &parts, (g.id >> 22) as f32 % 7.0);
                slab.still = shell::still();
                self.slabs.insert(g.id, (slab, None));
            }
            if let (Some(url), Some(l)) = (&icon, &self.link) {
                let _ = l.pictures.send(url.clone());
            }
            if let Some(s) = self.slabs.get_mut(&g.id) {
                s.1 = icon;
            }
        }
    }

    fn at_channel(&self) -> Option<Snow> {
        if let At::In(_, c) = self.at { Some(c) } else { None }
    }

    /// Whether threads are shown.
    fn on_board(&self) -> bool {
        self.list || self.at_channel().and_then(|c| self.state.channel(c)).is_some_and(Channel::is_forum)
    }

    /// Asks for the messages of the open channel if they are not here, and tells Fluxer that it is open.
    fn load(&mut self, ctx: &mut Context) {
        let At::In(g, c) = self.at else { return };
        let (forum, base) = (self.state.channel(c).is_some_and(Channel::is_forum), self.state.base(c));
        if self.state.channel(c).is_some_and(|c| c.is_thread() && !c.joined) {
            // What was written in it since isn't told of.
            self.state.talks.remove(&c);
        }
        if self.on_board() {
            // What is new is asked for each time.
            self.act(ctx, Do::Posts);
        }
        if !forum && self.state.talks.get(&c).is_none_or(|t| matches!(t.load, Load::Failed(_))) {
            self.state.talks.insert(c, Talk::default());
            self.ask(Ask::Page(c, None));
            (self.newest, self.scroll[0]) = (true, 0.0);
        }
        if g != 0
            && let Some(l) = &self.link
        {
            l.look(g, base);
        }
        ctx.request_repaint();
    }

    /// Tells Fluxer what was read, while the user looks at the newest message.
    fn note_read(&mut self, ctx: &mut Context) {
        let Some(c) = self.at_channel().filter(|c| self.low && !self.away && self.state.talks.get(c).is_some_and(|t| t.load == Load::Here)) else { return };
        if !self.state.channel(c).is_some_and(|n| self.state.is_new(n) || self.state.calls(c) > 0) {
            return;
        }
        let left = 1.5 - (ctx.time - self.read);
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        } else if let Some(last) = self.state.seen(c) {
            self.read = ctx.time;
            self.ask(Ask::Read(c, last));
        }
    }

    fn say(&mut self, time: f64, text: String) {
        self.note = Some((text, time));
    }

    fn enter(&mut self, ctx: &mut Context, at: At) {
        if self.at != at {
            let guild = |a: At| if let At::In(g, _) = a { g } else { 0 };
            if guild(self.at) != guild(at) {
                match self.slabs.get_mut(&guild(at)) {
                    Some(s) => s.0.spin(ctx.time),
                    None => self.friends.spin(ctx.time),
                }
            }
            self.came = ctx.time;
            self.text.clear();
            (self.note, self.reply, self.hold, self.change) = (None, None, None, None);
            self.files.clear();
            self.open.clear();
            self.labels.clear();
            self.title.clear();
            (self.list, self.begin, self.begins, self.label) = (false, None, false, None);
            // Pictures in messages are large. They come again when they are seen again.
            self.pics.borrow_mut().retain(|url, p| {
                let keep = ["/avatars/", "/emojis/"].iter().any(|k| url.contains(k));
                if let Some(p) = p.filter(|_| !keep) {
                    ctx.remove_image(p);
                }
                keep
            });
        }
        self.at = at;
        self.search.clear();
        (self.scroll[0], self.newest, self.low) = (0.0, true, false);
        self.focus = (at != At::Home).then_some("message");
        self.load(ctx);
    }

    fn act(&mut self, ctx: &mut Context, act: Do) {
        let time = ctx.time;
        match act {
            Do::Go(at) => {
                if at != self.at {
                    self.back.push(self.at);
                    self.forward.clear();
                }
                self.enter(ctx, at);
            }
            Do::Guild(g) => match self.state.guild(g).and_then(Guild::first) {
                // It opens where the user left it.
                Some(first) => {
                    let last = self.back.iter().rev().find(|a| matches!(a, At::In(o, c) if *o == g && self.state.channel(*c).is_some()));
                    let at = if matches!(self.at, At::In(o, _) if o == g) { self.at } else { last.copied().unwrap_or(At::In(g, first)) };
                    self.act(ctx, Do::Go(at));
                }
                None => self.say(time, "There is no text channel here that you can read.".into()),
            },
            Do::Person(who) => match self.state.directs.iter().find(|c| c.kind == 1 && c.people == [who]).map(|c| c.id) {
                Some(c) => self.act(ctx, Do::Go(At::In(0, c))),
                None => self.ask(Ask::Open(who)),
            },
            Do::Back => {
                if let Some(at) = self.back.pop() {
                    self.forward.push(self.at);
                    self.enter(ctx, at);
                }
            }
            Do::Forward => {
                if let Some(at) = self.forward.pop() {
                    self.back.push(self.at);
                    self.enter(ctx, at);
                }
            }
            Do::Say(what) => self.say(time, what.into()),
            Do::Open(link) => {
                if web::is_link(&link) {
                    apps::open(&link);
                }
            }
            Do::Members if matches!(self.at, At::In(1.., _)) => self.members = !self.members,
            Do::Members => self.say(time, "Members are shown in a community.".into()),
            Do::Find => {
                if self.at != At::Home {
                    self.act(ctx, Do::Go(At::Home));
                }
                self.focus = Some("friend");
            }
            Do::Threads => {
                self.list = !self.list;
                (self.begin, self.scroll[0], self.newest, self.low) = (None, 0.0, !self.list, false);
                if self.list {
                    self.act(ctx, Do::Posts);
                }
            }
            Do::Posts => {
                let Some(c) = self.at_channel() else { return };
                let b = self.state.boards.entry(c).or_default();
                if b.asked {
                    return;
                }
                let from = if b.more && self.scroll[0] > 0.0 { b.came } else { 0 };
                b.asked = true;
                self.ask(Ask::Posts(c, self.label, from));
            }
            Do::Label(l) if self.begin.is_some() => {
                if let Some(n) = self.labels.iter().position(|o| *o == l) {
                    self.labels.remove(n);
                } else if self.labels.len() < 5 {
                    self.labels.push(l);
                }
            }
            Do::Label(l) => {
                self.label = if self.label == Some(l) { None } else { Some(l) };
                self.scroll[0] = 0.0;
                if let Some(c) = self.at_channel() {
                    self.state.boards.insert(c, Board::default());
                }
                self.act(ctx, Do::Posts);
            }
            Do::Begin(from) => {
                let Some(c) = self.at_channel() else { return };
                let about = self.state.talks.get(&c).and_then(|t| t.messages.iter().find(|m| Some(m.id) == from));
                self.title = about.map_or(String::new(), |m| words::flat(&m.text).chars().take(50).collect());
                self.labels.clear();
                (self.begin, self.reply, self.scroll[0]) = (Some(from), None, 0.0);
                if self.change.take().is_some() {
                    self.put = Some(String::new());
                }
                if !self.on_board() {
                    self.list = true;
                    self.act(ctx, Do::Posts);
                }
                self.focus = Some("title");
            }
            Do::Follow(join) => {
                if let Some(c) = self.at_channel() {
                    self.ask(Ask::Thread(c, join));
                }
            }
            Do::New if self.on_board() => self.act(ctx, Do::Begin(None)),
            Do::New | Do::Smile | Do::Reply(_) => {
                let Some(c) = self.at_channel() else { return self.say(time, "Open a channel or a friend first.".into()) };
                match act {
                    Do::Smile => self.put = Some(format!("{}\u{1F642}", self.text)),
                    Do::Reply(None) => {
                        let last = self.state.talks.get(&c).and_then(|t| t.messages.iter().rfind(|m| m.who != self.state.me && !m.told));
                        self.reply = last.map(|m| (m.id, m.who));
                    }
                    Do::Reply(to) => self.reply = to,
                    _ => self.reply = None,
                }
                if !matches!(act, Do::Smile) && self.change.take().is_some() {
                    self.put = Some(String::new());
                }
                self.focus = Some("message");
            }
            Do::Change(which) => {
                let me = self.state.me;
                let all = self.at_channel().and_then(|c| self.state.talks.get(&c)).map(|t| &t.messages[..]).unwrap_or_default();
                let Some(m) = all.iter().rfind(|m| m.who == me && m.raw.is_some() && which.is_none_or(|w| w == m.id)) else { return };
                (self.change, self.reply, self.put) = (Some(m.id), None, m.raw.clone());
                self.files.clear();
                self.focus = Some("message");
            }
            Do::Delete(m) if self.gone.0 == m && time < self.gone.1 => {
                self.gone = (0, 0.0);
                if self.change == Some(m) {
                    self.act(ctx, Do::Leave);
                }
                if let Some(c) = self.at_channel() {
                    self.ask(Ask::Delete(c, m));
                }
            }
            Do::Delete(m) => {
                self.gone = (m, time + 4.0);
                ctx.request_repaint_after(Duration::from_secs(4));
            }
            Do::Leave => {
                (self.reply, self.begin) = (None, None);
                if self.change.take().is_some() {
                    self.put = Some(String::new());
                }
                self.focus = Some("message");
            }
            Do::Uncover(m) => _ = self.open.insert(m),
            Do::Name(name) => {
                if let Some(at) = self.text.rfind('@') {
                    self.put = Some(format!("{}@{name} ", &self.text[..at]));
                }
                self.focus = Some("message");
            }
            Do::Attach => {
                let (to, waker, h) = (self.picked.0.clone(), ctx.waker(), self.hwnd);
                shell::aside(move || {
                    let _ = to.send(shell::pick_files(h));
                    waker.inspect(|w| w.wake());
                });
            }
            Do::Files(new) => {
                if self.at_channel().is_none() || self.change.is_some() || (self.on_board() && self.begin.is_none()) {
                    return self.say(time, "Files go with a new message. Open a channel or a friend first.".into());
                }
                for f in new {
                    match std::fs::metadata(&f) {
                        Ok(m) if m.is_file() && m.len() <= LARGEST => {
                            if self.files.len() < FILES && !self.files.contains(&f) {
                                self.files.push(f);
                            }
                        }
                        Ok(m) if m.is_file() => self.say(time, format!("{} is too large. Fluxer takes files up to {}.", file_name(&f), bytes(LARGEST))),
                        Ok(_) => self.say(time, "A folder can\u{2019}t be sent. Pack it into a file first.".into()),
                        Err(e) => self.say(time, format!("{} can\u{2019}t be read: {e}", file_name(&f))),
                    }
                }
                self.focus = Some("message");
            }
            Do::Unfile(n) => _ = (n < self.files.len()).then(|| self.files.remove(n)),
            Do::Add => {
                if self.at != At::Home {
                    self.act(ctx, Do::Go(At::Home));
                }
                self.scroll[1] = 0.0;
                self.focus = Some("add");
            }
            Do::Look => match wanted(&self.add) {
                Some((name, Some(number))) => {
                    self.ask(Ask::Friend(name, number));
                    self.add.clear();
                }
                Some((code, None)) => self.ask(Ask::Invite(code)),
                None if self.add.trim().is_empty() => self.focus = Some("add"),
                None => self.say(time, "Enter an invite, or a name with its number, such as Marco#0001.".into()),
            },
            Do::Join(code) => self.ask(Ask::Join(code)),
            Do::NoJoin => self.invite = None,
            Do::Read => {
                let all: Vec<Snow> = match self.at {
                    At::In(g @ 1.., _) => self.state.guild(g).map(|g| g.channels.iter().map(|c| c.id).collect()).unwrap_or_default(),
                    _ => self.state.directs.iter().map(|c| c.id).collect(),
                };
                let all: Vec<_> = all.into_iter().filter_map(|c| Some((c, self.state.seen(c)?))).collect();
                if !all.is_empty() {
                    self.ask(Ask::ReadAll(all));
                }
            }
            Do::Send => {
                let text = self.text.trim().to_string();
                self.focus = Some("message");
                let At::In(g, c) = self.at else { return };
                if let Some(from) = self.begin {
                    let Some(channel) = self.state.channel(c).filter(|_| !self.begins) else { return };
                    let name: String = self.title.trim().chars().take(100).collect();
                    let missing = if name.is_empty() {
                        self.focus = Some("title");
                        Some("It needs a name first.")
                    } else if channel.is_forum() && text.is_empty() && self.files.is_empty() {
                        Some("Write the first message of the post too.")
                    } else if channel.needs_label && self.labels.is_empty() {
                        Some("Posts here need a label. Choose one at the top.")
                    } else {
                        self.lost.as_ref().map(|_| "There is no connection. What you wrote stays here until it is back.")
                    };
                    if let Some(m) = missing {
                        return self.say(time, m.into());
                    }
                    let draft = Draft { channel: c, text: self.state.call(g, c, &text), files: self.files.clone(), ..Draft::default() };
                    let kind = channel.kind;
                    self.begins = true;
                    return self.ask(Ask::Begin(Begin { name, kind, draft, from, labels: self.labels.clone() }));
                }
                if self.on_board() {
                    return;
                }
                if text.is_empty() && self.files.is_empty() {
                    if self.change.is_some() {
                        self.say(time, "To remove a message, use Delete beside it.".into());
                    }
                    return;
                }
                if self.lost.is_some() {
                    return self.say(time, "There is no connection. Your message stays here until it is back.".into());
                }
                let draft = Draft {
                    channel: c,
                    text: self.state.call(g, c, &text),
                    reply: self.reply.take().map(|r| r.0),
                    change: self.change.take(),
                    files: std::mem::take(&mut self.files),
                };
                self.text.clear();
                self.search.clear();
                self.newest |= draft.change.is_none();
                self.wrote = f64::MIN;
                self.sending += !draft.files.is_empty() as usize;
                self.ask(Ask::Send(draft));
            }
            Do::Mark(message, mark) => {
                let Some(c) = self.at_channel() else { return };
                let Some(m) = self.state.talks.get_mut(&c).and_then(|t| t.messages.iter_mut().find(|m| m.id == message)) else { return };
                // It is shown at once. Fluxer's own word on it then changes nothing.
                let add = match m.marks.iter_mut().find(|k| (k.own, &k.name) == (mark.own, &mark.name)) {
                    Some(k) => {
                        k.mine = !k.mine;
                        k.count = if k.mine { k.count + 1 } else { k.count - 1 };
                        k.mine
                    }
                    None => {
                        m.marks.push(state::Mark { count: 1, mine: true, ..mark.clone() });
                        true
                    }
                };
                m.marks.retain(|k| k.count > 0);
                self.ask(Ask::React(c, message, mark.path(), add));
            }
            Do::Befriend(who, yes) => self.ask(Ask::Befriend(who, yes)),
            Do::SignIn => self.connect(ctx),
            Do::Cancel => {
                self.link = None;
                self.stage = Stage::Out(String::new());
            }
            Do::Copy(code) => {
                ctx.copy_text(code);
                self.say(time, "The code is on the clipboard.".into());
            }
            Do::SignOut if time < self.sure => {
                self.sure = f64::MIN;
                self.ask(Ask::SignOut);
            }
            Do::SignOut => {
                self.sure = time + 4.0;
                ctx.request_repaint_after(Duration::from_secs(4));
            }
            Do::Older(c, first) => {
                if let Some(t) = self.state.talks.get_mut(&c) {
                    t.asked = true;
                }
                self.ask(Ask::Page(c, Some(first)));
            }
            Do::Again(c) => {
                self.state.talks.remove(&c);
                self.load(ctx);
            }
        }
        ctx.request_repaint();
    }

    /// A text field without a look of its own. Says whether Enter was pressed in it.
    fn edit(&mut self, ui: &mut Ui, name: &'static str, hint: &str, r: Rect, size: f32) -> bool {
        let enter = ui.ctx.input.keys.iter().any(|k| k.0 == Key::Enter);
        if name == "message"
            && let (Some(id), Some(text)) = (self.field, self.put.take())
        {
            ui.ctx.put_text(id, text);
        }
        let text = match name {
            "message" => &mut self.text,
            "friend" => &mut self.find,
            "add" => &mut self.add,
            "title" => &mut self.title,
            _ => &mut self.search,
        };
        let theme = (ui.ctx.theme.control_height, ui.ctx.theme.body_size);
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size) = (r.height(), size);
        let res = ui.in_rect(name, r, |ui| ui.add(TextEdit::new(text).hint(hint).width(r.width()).plain()));
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size) = theme;
        if let Some(n) = ui.access(res.id, rust_glass::accessibility::Role::TextInput, r) {
            n.label(hint);
        }
        if name == "message" {
            self.field = Some(res.id);
        }
        if self.focus == Some(name) {
            self.focus = None;
            ui.ctx.set_focus(Some(res.id));
        }
        // With Enter, the field has already given up the keyboard.
        let had = self.had == Some(res.id);
        let has = ui.ctx.has_focus(res.id);
        if has || had {
            self.had = has.then_some(res.id);
        }
        enter && had
    }

    /// The two blue bars, as in the file window.
    fn bars(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Do>) {
        let (o, right) = (f.min, f.max.x - DESIGN.x);
        for (label, b, can, act) in [
            ("Back", rect(28.0, 38.0, 28.0, 28.0), !self.back.is_empty(), Do::Back),
            ("Forward", rect(62.0, 43.0, 18.0, 18.0), !self.forward.is_empty(), Do::Forward),
        ] {
            let b = b.translate(o);
            if can {
                let r = look::press(ui, Id::new(label), label, b);
                ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.12) } else { Color::white(0.25 * r.hovered as u8 as f32) });
                ui.focus_ring(r.id, b, Corner::Capsule);
                if r.clicked {
                    acts.push(act);
                }
            } else {
                ui.painter().fill(b.shrink(2.0), Corner::Capsule, Color::hex(0x6CA2E8).alpha(0.62));
            }
        }
        let mut x = o.x + 112.0;
        for (label, art, from, act) in [
            ("Home", Some(Art::Old), rect(4.0, 0.0, 36.0, 35.0), Do::Go(At::Home)),
            ("Search", Some(Art::Old), rect(51.0, 0.0, 41.0, 37.0), Do::Find),
            ("Messages", Some(Art::Mail), rect(72.0, 56.0, 43.0, 37.0), self.state.directs().first().map_or(Do::Find, |c| Do::Go(At::In(0, c.id)))),
            ("Friends", None, rect(0.0, 0.0, 31.0, 31.0), Do::Go(At::Home)),
        ] {
            let l = ui.layout_text(label, &TextStyle::new(12.6).weight(Weight::Medium));
            let b = rect(x, o.y + 34.0, from.width() + l.size.x + 6.0, 40.0);
            if b.max.x > f.max.x - FAR {
                break;
            }
            let r = look::press(ui, Id::new(("big", label)), label, b);
            let level = ui.ctx.animate(r.id.with("level"), if r.held { 0.6 } else { r.hovered as u8 as f32 }, Tuning::SNAP);
            look::glow(&mut ui.painter(), b.expand2(vec2(3.0, 1.0)), level);
            let to = vec2(x, (b.center().y - from.height() / 2.0).round());
            match art {
                Some(a) => self.cut(ui, a, from, to, 1.0),
                None => {
                    let b = Rect::from_min_size(to + vec2(2.0, 2.0), Vec2::splat(27.0));
                    ui.painter().shadow(b.translate(vec2(0.0, 2.0)), 3.0, 4.0, Color::hex(0x00287A).alpha(0.45));
                    look::buddy(&mut ui.painter(), b);
                }
            }
            look::shaded(&mut ui.painter(), &l, vec2(x + from.width() + 3.0, (b.center().y - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(act);
            }
            x = b.max.x + 14.0;
        }
        for (label, link, x) in [("Fluxer on the Web", "https://fluxer.com/app", 24.0), ("Help", HELP, 160.0)] {
            let l = ui.layout_text(label, &TextStyle::new(10.6).weight(Weight::Medium));
            let b = rect(o.x + x - 6.0, o.y + 90.0, l.size.x + 12.0, 19.0);
            let r = look::press(ui, Id::new(("menu", label)), label, b);
            ui.painter().text(vec2(o.x + x - 0.5, (o.y + 99.0 - l.size.y / 2.0).round()), &l, if r.hovered { Color::WHITE } else { Color::hex(0x9BC5FF) });
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(Do::Open(link.into()));
            }
        }
        self.address(ui, o, right, acts);
        self.tools(ui, f, acts);
    }

    fn address(&mut self, ui: &mut Ui, o: Vec2, right: f32, acts: &mut Vec<Do>) {
        let row = |x: f32, wide: f32| rect(x, o.y + 92.0, wide, 15.0);
        self.cut(ui, Art::Parts, rect(731.0, 92.0, 1.5, 15.0), vec2(right + 731.0, o.y + 92.0), 1.0);
        let hint = format!("Search {}", if self.at == At::Home { "friends" } else { "here" });
        if self.at == At::Home {
            // Here it is the same as the field at the left.
            if self.edit(ui, "search", &hint, row(right + 740.0, 122.0), 11.6) {
                self.find = std::mem::take(&mut self.search);
            }
        } else {
            self.edit(ui, "search", &hint, row(right + 740.0, 122.0), 11.6);
        }
        let mut steps = vec![("my Fluxer".to_string(), At::Home)];
        if let At::In(g, c) = self.at {
            let name = self.state.channel(c).map_or(String::new(), |c| self.state.title(c));
            if let Some(g) = self.state.guild(g) {
                steps.push((g.name.clone(), At::In(g.id, g.first().unwrap_or(c))));
            }
            let base = self.state.base(c);
            if base != c
                && let Some(b) = self.state.channel(base)
            {
                steps.push((format!("# {}", b.name), At::In(g, base)));
            }
            steps.push((if g == 0 || base != c { name } else { format!("# {name}") }, self.at));
        }
        let mut x = o.x + 207.0;
        let last = steps.len() - 1;
        for (n, (name, at)) in steps.into_iter().enumerate() {
            let l = look::fit(ui, &name, &TextStyle::new(11.6).weight(Weight::Medium), 160.0);
            let lead = if n == 0 { 27.0 } else { 9.0 };
            let b = row(x, (lead + l.size.x + 23.0).round());
            if b.max.x > right + 720.0 {
                break;
            }
            // The first one has a round end.
            let (from, keep) = if n == 0 { (207.0, 26.0) } else { (443.0, 1.0) };
            if let Some(a) = self.art {
                let mut part = |from: Rect, to: Rect| look::part(&mut ui.painter(), a[1], DESIGN, from, to);
                part(rect(from, 92.0, keep, 15.0), rect(x, b.min.y, keep, 15.0));
                part(rect(480.0, 92.0, 50.0, 15.0), Rect { min: vec2(x + keep, b.min.y), max: b.max });
                part(rect(538.0, 96.0, 13.0, 9.0), rect(b.max.x - 17.0, o.y + 96.0, 13.0, 9.0));
                if n != last {
                    part(rect(442.0, 92.0, 1.0, 15.0), rect(b.max.x - 1.0, b.min.y, 1.0, 15.0));
                }
            }
            let r = look::press(ui, Id::new(("step", n)), &name, b);
            ui.painter().fill(Rect { min: b.min + vec2(if n == 0 { 8.0 } else { 0.0 }, 0.0), ..b }, 0.0, Color::white(0.2 * r.hovered as u8 as f32));
            ui.focus_ring(r.id, b, 2.0);
            look::shaded(&mut ui.painter(), &l, vec2(x + lead, (o.y + 99.5 - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
            if r.clicked {
                acts.push(Do::Go(at));
            }
            x = b.max.x;
        }
    }

    fn tools(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Do>) {
        let shown = self.members && matches!(self.at, At::In(1.., _));
        let mut x = f.min.x + 20.0;
        let folder = (Art::Mail, rect(72.0, 28.0, 18.0, 18.0));
        let more = match self.at_channel().and_then(|c| self.state.channel(c)) {
            Some(c) if c.is_text() => Some((if self.list { "Show Messages" } else { "Show Threads" }, folder.0, folder.1, Do::Threads)),
            Some(c) if c.is_thread() => Some((if c.joined { "Leave Thread" } else { "Join Thread" }, folder.0, folder.1, Do::Follow(!c.joined))),
            _ => None,
        };
        let new = match (self.on_board(), self.list) {
            (true, false) => "New Post",
            (true, true) => "New Thread",
            _ => "New Message",
        };
        for (n, (label, art, from, act)) in [
            (if shown { "Hide Members" } else { "Show Members" }, Art::Parts, rect(23.0, 118.0, 22.0, 24.0), Do::Members),
            (new, Art::Mail, rect(0.0, 0.0, 20.0, 22.0), Do::New),
            ("Reply", Art::Mail, rect(72.0, 0.0, 21.0, 22.0), Do::Reply(None)),
            ("Mark All as Read", Art::Mail, rect(180.0, 0.0, 26.0, 21.0), Do::Read),
        ]
        .into_iter()
        // In a list there is nothing to reply to.
        .filter(|t| !(self.on_board() && t.0 == "Reply"))
        .chain(more)
        .enumerate()
        {
            let l = ui.layout_text(label, &TextStyle::new(11.2).weight(Weight::Medium));
            let b = rect(x, f.min.y + 118.0, from.width() + l.size.x + 15.0, 24.0);
            if b.max.x > f.max.x - FAR - 6.0 {
                break;
            }
            let r = look::press(ui, Id::new(("tool", n)), label, b);
            let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
            look::glow(&mut ui.painter(), b, level);
            self.cut(ui, art, from, vec2(x + 5.0, (b.center().y - from.height() / 2.0).round()), 1.0);
            look::shaded(&mut ui.painter(), &l, vec2(x + from.width() + 9.0, (b.center().y - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(act);
            }
            x = b.max.x + 8.0;
        }
    }

    /// The servers as slabs of glass, at the far left.
    fn rail(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Do>) {
        ui.painter().gradient(area, 0.0, Color::hex(0x8BB7F0).alpha(0.24), Color::hex(0x8BB7F0).alpha(0.0), vec2(1.0, 0.0));
        let whole = ui.clip;
        ui.clip = area.intersect(whole);
        let mut y = area.min.y + 11.0 - self.scroll[3];
        // The slabs are lent out while they are drawn.
        let mut slabs = std::mem::take(&mut self.slabs);
        let home = !matches!(self.at, At::In(1.., _));
        let calls = self.state.directs.iter().map(|c| self.state.calls(c.id)).sum::<u32>() + self.state.ties.values().filter(|t| **t == ASKS).count() as u32;
        let first = std::iter::once((0, "Home and friends".to_string(), Do::Go(At::Home), home, calls, false));
        let own = self.state.guilds.iter().map(|g| {
            let calls = g.channels.iter().map(|c| self.state.calls(c.id)).sum();
            (g.id, g.name.clone(), Do::Guild(g.id), matches!(self.at, At::In(o, _) if o == g.id), calls, g.channels.iter().any(|c| !c.is_voice() && self.state.is_new(c)))
        });
        let all: Vec<_> = first.chain(own).collect();
        if !self.friends.ready(ui) {
            self.slabs = slabs;
            return;
        }
        slabs.values_mut().map(|s| &mut s.0).chain([&mut self.hero]).for_each(|s| s.share(&self.friends));
        let age = self.friends.age(ui.ctx.time);
        for (n, (id, name, act, on, calls, new)) in all.into_iter().enumerate() {
            let b = rect(area.min.x + 9.0, y, 68.0, 62.0);
            let r = look::press(ui, Id::new(("server", id)), &name, b);
            let over = ui.ctx.animate(r.id.with("over"), r.hovered as u8 as f32, Tuning::SNAP);
            if on {
                ui.painter().shadow(b.translate(vec2(0.0, 1.0)), 7.0, 3.0, Color::hex(0x2C5FA0).alpha(0.25));
                chosen(&mut ui.painter(), b, 1.0);
            }
            // They come one after another. The one in use sways, and the one under the mouse faces it.
            if age < 0.09 * n as f32 {
                ui.ctx.request_repaint();
            } else if b.intersects(&area)
                && let Some(s) = if id == 0 { Some(&mut self.friends) } else { slabs.get_mut(&id).map(|s| &mut s.0) }
            {
                (s.away, s.face) = (self.away || !(on || r.hovered), over);
                // Twice as large as it is shown, for smooth edges.
                if let Some(image) = s.render(ui, 2.0 * SLAB / cube::SIZE) {
                    let to = b.min + vec2(34.0, 28.0) - MIDDLE;
                    ui.painter().image(rect(to.x.round(), to.y.round(), SLAB, SLAB), 0.0, image, WHOLE, Color::WHITE);
                }
            }
            if calls > 0 {
                let l = ui.layout_text(&calls.to_string(), &TextStyle::new(10.0).weight(Weight::Semibold));
                let c = Rect::from_center_size(vec2(b.max.x - 6.0, b.min.y + 8.0), vec2((l.size.x + 8.0).max(16.0), 16.0));
                let mut p = ui.painter();
                p.shadow(c.translate(vec2(0.0, 1.0)), Corner::Capsule, 2.0, Color::black(0.4));
                p.fill(c.expand(1.5), Corner::Capsule, Color::WHITE);
                p.gradient(c, Corner::Capsule, Color::hex(0xFF9D6B), Color::hex(0xD8431F), DOWN);
                p.text(c.center() - l.size / 2.0, &l, Color::WHITE);
            } else if new && !on {
                ui.painter().fill(rect(b.min.x - 6.0, b.center().y - 3.0, 6.0, 6.0), Corner::Capsule, DEEP);
            }
            ui.focus_ring(r.id, b, 7.0);
            if r.clicked {
                acts.push(act);
            }
            y += 67.0;
            if n == 0 {
                for (x, from, to) in [(6.0, 0.0, 1.0), (33.0, 1.0, 0.0)] {
                    ui.painter().gradient(rect(b.min.x + x, y - 1.0, 27.0, 1.0), 0.0, Color::hex(0x8FB9EE).alpha(from), Color::hex(0x8FB9EE).alpha(to), vec2(1.0, 0.0));
                }
                y += 7.0;
            }
        }
        if pill(ui, "add", "Join\u{2026}", rect(area.min.x + 17.0, y + 2.0, 52.0, 20.0), false) {
            acts.push(Do::Add);
        }
        y += 30.0;
        self.slabs = slabs;
        ui.clip = whole;
        let height = y + self.scroll[3] - area.min.y;
        self.wheel(ui, 3, area, height);
    }

    /// Scrolls without a bar, for there is no room for one.
    fn wheel(&mut self, ui: &mut Ui, n: usize, area: Rect, height: f32) {
        let by = ui.scroll_wheel(Id::new(("page wheel", n)), area, false, true).y;
        self.scroll[n] = (self.scroll[n] - by).clamp(0.0, (height - area.height()).max(0.0));
    }

    /// One line at the left. Returns whether it was clicked.
    fn row(&self, ui: &mut Ui, id: Id, area: Rect, y: f32, name: &str, on: bool, new: bool) -> bool {
        let b = rect(area.min.x, y, area.width(), 22.0);
        let r = look::press(ui, id, name, b);
        if on {
            chosen(&mut ui.painter(), b, 1.0);
        }
        let strong = if on || new { Weight::Semibold } else { Weight::Regular };
        let l = look::fit(ui, name, &TextStyle::new(11.8).weight(strong), area.width() - if new { 66.0 } else { 32.0 });
        ui.painter().text(vec2(b.min.x + 25.0, (b.center().y - l.size.y / 2.0).round()), &l, if on || new || r.hovered { DEEP } else { GREY });
        if new && !on {
            let l = ui.layout_text("new", &TextStyle::new(9.6).weight(Weight::Semibold));
            let c = Rect::from_center_size(vec2(b.max.x - 20.0, b.center().y), vec2(l.size.x + 10.0, 14.0));
            ui.painter().fill(c, Corner::Capsule, Color::hex(0xE0603A));
            ui.painter().text(c.center() - l.size / 2.0, &l, Color::WHITE);
        }
        ui.focus_ring(r.id, b, 5.0);
        r.clicked
    }

    /// The channels, or the friends.
    fn left(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Do>) {
        let foot = 78.0;
        self.own(ui, Rect { min: vec2(area.min.x, area.max.y - foot), max: area.max }, acts);
        let list = Rect { max: vec2(area.max.x, area.max.y - foot - 8.0), ..area };
        let whole = ui.clip;
        ui.clip = list.expand2(vec2(3.0, 0.0)).intersect(whole);
        let x = area.min.x;
        let mut y = area.min.y + 21.0 - self.scroll[2];
        let sign = |ui: &mut Ui, s: &str, y: f32| {
            let l = ui.layout_text(s, &TextStyle::new(13.0));
            ui.painter().text(vec2(x + 11.0 - l.size.x / 2.0, (y + 11.0 - l.size.y / 2.0).round()), &l, LIGHT);
        };
        if let At::In(g @ 1.., c) = self.at {
            let guild = self.state.guild(g);
            for (n, (head, some)) in guild.map(Guild::groups).unwrap_or_default().into_iter().enumerate() {
                match head {
                    "" => _ = two(ui, "all ", "channels", 15.6, x + 20.0, y),
                    _ => {
                        let l = look::fit(ui, head, &TextStyle::new(15.0), area.width() - 24.0);
                        ui.painter().text(vec2(x + 20.0, (y - l.size.y / 2.0).round()), &l, if n % 2 == 0 { DEEP } else { LIGHT });
                    }
                }
                y += 16.0;
                for one in some {
                    let new = self.state.is_new(one) || self.state.calls(one.id) > 0;
                    if self.row(ui, Id::new(("channel", one.id)), area, y, &one.name, one.id == c && !one.is_voice(), new && !one.is_voice()) {
                        acts.push(if !one.is_voice() { Do::Go(At::In(g, one.id)) } else { Do::Say("Voice isn\u{2019}t part of this version yet.") });
                    }
                    if one.is_text() {
                        sign(ui, "#", y);
                    } else if one.is_forum() {
                        // Lines, one below the other.
                        for (k, wide) in [10.0, 10.0, 7.0].into_iter().enumerate() {
                            ui.painter().fill(rect(x + 6.0, y + 7.0 + 3.5 * k as f32, wide, 1.5), 0.0, LIGHT);
                        }
                    } else {
                        self.cut(ui, Art::List, rect(410.0, 226.0, 36.0, 42.0), vec2(x + 4.0, y + 2.0), 0.42);
                    }
                    y += 22.0;
                    let mine = guild.map(|g| g.threads(one.id)).unwrap_or_default().into_iter().filter(|t| t.id == c || (t.joined && !t.closed));
                    for t in mine {
                        let new = self.state.is_new(t) || self.state.calls(t.id) > 0;
                        let inner = Rect { min: vec2(x + 14.0, area.min.y), ..area };
                        if self.row(ui, Id::new(("thread", t.id)), inner, y, &t.name, t.id == c, new) {
                            acts.push(Do::Go(At::In(g, t.id)));
                        }
                        ui.painter().fill(rect(x + 23.0, y + 4.0, 1.0, 8.0), 0.0, LIGHT);
                        ui.painter().fill(rect(x + 23.0, y + 11.0, 8.0, 1.0), 0.0, LIGHT);
                        y += 22.0;
                    }
                    for who in guild.into_iter().flat_map(|g| g.voices(one.id)) {
                        self.face(ui, who, rect(x + 27.0, y + 2.0, 18.0, 18.0));
                        let l = look::fit(ui, &self.state.name(g, who), &TextStyle::new(11.0), area.width() - 56.0);
                        ui.painter().text(vec2(x + 52.0, (y + 11.0 - l.size.y / 2.0).round()), &l, GREY);
                        y += 22.0;
                    }
                }
                y += 27.0;
            }
        } else {
            two(ui, "my ", "Fluxer", 15.6, x + 20.0, y);
            y += 16.0;
            let asks = self.state.ties.values().any(|t| *t == ASKS);
            if self.row(ui, Id::new("friends"), area, y, "Friends", self.at == At::Home, asks) {
                acts.push(Do::Go(At::Home));
            }
            sign(ui, "\u{263A}", y);
            y += 49.0;
            two(ui, "direct ", "messages", 15.6, x + 20.0, y);
            y += 16.0;
            for c in self.state.directs() {
                let here = self.at == At::In(0, c.id);
                if self.row(ui, Id::new(("direct", c.id)), area, y, &self.state.title(c), here, self.state.is_new(c) || self.state.calls(c.id) > 0) {
                    acts.push(Do::Go(At::In(0, c.id)));
                }
                let b = rect(x + 3.0, y + 3.0, 16.0, 16.0);
                match c.people[..] {
                    [who] => self.face(ui, who, b),
                    [] => self.face(ui, self.state.me, b),
                    _ => look::buddy(&mut ui.painter(), b),
                }
                y += 22.0;
            }
            y += 27.0;
            two(ui, "find ", "friends", 15.6, x + 20.0, y);
            look::line(ui, "With the name:", 11.8, Weight::Regular, INK, x + 4.0, y + 25.0);
            let b = rect(x + 4.0, y + 37.0, area.width() - 8.0, 20.0);
            ui.painter().fill(b, Corner::Capsule, Color::WHITE);
            ui.painter().stroke(b.shrink(0.5), Corner::Capsule, 1.0, Color::hex(0x9DC3F2));
            self.edit(ui, "friend", "type here", b.shrink2(vec2(7.0, 1.0)), 11.4);
            if !self.find.is_empty() && self.at != At::Home {
                acts.push(Do::Find);
            }
            y += 60.0;
        }
        ui.clip = whole;
        let height = y + self.scroll[2] - area.min.y;
        self.wheel(ui, 2, list, height);
    }

    /// The user, and the call.
    fn own(&mut self, ui: &mut Ui, b: Rect, acts: &mut Vec<Do>) {
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(0.0, 1.0)), 7.0, 3.0, Color::hex(0x2C5FA0).alpha(0.2));
        p.fill(b, 7.0, Color::WHITE);
        p.gradient(Rect { max: vec2(b.max.x, b.min.y + 46.0), ..b }, 7.0, Color::hex(0xD5E6FD), Color::hex(0xD5E6FD).alpha(0.0), DOWN);
        p.stroke(b.shrink(0.5), 6.5, 1.0, Color::hex(0x8FB9EE));
        drop(p);
        let (y, me) = (b.min.y + 7.0, self.state.me);
        self.face(ui, me, rect(b.min.x + 8.0, y, 32.0, 32.0));
        let (mood, words) = self.mood(me);
        let room = b.width() - 56.0;
        let l = look::fit(ui, &self.state.name(0, me), &TextStyle::new(12.2).weight(Weight::Bold), room);
        ui.painter().text(vec2(b.min.x + 48.0, (y + 8.0 - l.size.y / 2.0).round()), &l, DEEP);
        dot(&mut ui.painter(), mood, vec2(b.min.x + 53.0, y + 24.0));
        let l = look::fit(ui, words, &TextStyle::new(10.4), room - 13.0);
        ui.painter().text(vec2(b.min.x + 61.0, (y + 24.0 - l.size.y / 2.0).round()), &l, GREY);
        let sure = ui.ctx.time < self.sure;
        let at = rect(b.min.x + 8.0, y + 39.0, b.width() - 16.0, 22.0);
        if pill(ui, "sign out", if sure { "Really sign out?" } else { "Sign Out" }, at, sure) {
            acts.push(Do::SignOut);
        }
    }

    fn members(&mut self, ui: &mut Ui, b: Rect) {
        let mut p = ui.painter();
        p.gradient(b, 8.0, Color::WHITE, Color::hex(0xF3F7FD), DOWN);
        p.gradient(Rect { max: vec2(b.max.x, b.min.y + 58.0), ..b }, 8.0, Color::hex(0xB9D7FD), Color::hex(0xB9D7FD).alpha(0.0), DOWN);
        p.stroke(b.shrink(0.5), 7.5, 1.0, Color::hex(0x6DA7EE));
        drop(p);
        let whole = ui.clip;
        ui.clip = b.shrink(2.0).intersect(whole);
        let mut y = b.min.y + 22.0 - self.scroll[1];
        let guild = if let At::In(g, _) = self.at { g } else { 0 };
        let (of, rows) = &self.state.members;
        if Some(*of) != self.at_channel().map(|c| self.state.base(c)) {
            two(ui, "all ", "members", 14.4, b.min.x + 14.0, y);
        } else {
            for (n, row) in rows.iter().enumerate() {
                match row {
                    Row::Head(name, count) => {
                        y += if n == 0 { 0.0 } else { 24.0 };
                        let w = if matches!(&name[..], "online" | "offline") {
                            two(ui, &format!("{name} "), "members", 14.4, b.min.x + 14.0, y)
                        } else {
                            let l = look::fit(ui, name, &TextStyle::new(14.4), b.width() - 60.0);
                            ui.painter().text(vec2(b.min.x + 14.0, (y - l.size.y / 2.0).round()), &l, LIGHT);
                            l.size.x
                        };
                        look::line(ui, &count.to_string(), 10.8, Weight::Regular, LIGHT, b.min.x + 19.0 + w, y + 1.0);
                        y += 14.0;
                    }
                    Row::One(who) => {
                        if y < b.max.y && y > b.min.y - 40.0 {
                            let ((mood, words), opacity) = (self.mood(*who), ui.opacity);
                            ui.opacity *= if mood == Mood::Off { 0.6 } else { 1.0 };
                            self.face(ui, *who, rect(b.min.x + 14.0, y + 5.0, 28.0, 28.0));
                            let room = b.width() - 82.0;
                            let l = look::fit(ui, &self.state.name(guild, *who), &TextStyle::new(11.8).weight(Weight::Semibold), room);
                            ui.painter().text(vec2(b.min.x + 51.0, (y + 12.0 - l.size.y / 2.0).round()), &l, colors(*who)[2]);
                            let l = look::fit(ui, words, &TextStyle::new(10.3), room);
                            ui.painter().text(vec2(b.min.x + 51.0, (y + 28.0 - l.size.y / 2.0).round()), &l, PALE);
                            dot(&mut ui.painter(), mood, vec2(b.max.x - 18.0, y + 19.0));
                            ui.opacity = opacity;
                        }
                        y += 40.0;
                    }
                }
            }
        }
        ui.clip = whole;
        let height = y + self.scroll[1] - b.min.y;
        self.wheel(ui, 1, b, height);
    }

    /// A line across the page, above what belongs together.
    fn heading(ui: &mut Ui, word: &str, rest: &str, x: f32, y: f32, wide: f32) {
        let b = rect(x, y, wide, 21.0);
        ui.painter().gradient(b, 3.0, Color::WHITE, Color::white(0.25), DOWN);
        ui.painter().fill(rect(x, y, wide, 1.0), 0.0, Color::hex(0x8FB9EE));
        let w = look::line(ui, word, 11.2, Weight::Semibold, DEEP, x + 9.0, y + 11.0);
        look::line(ui, &format!("| {rest}"), 11.2, Weight::Regular, LIGHT, x + 17.0 + w, y + 11.0);
    }

    fn home(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Do>) {
        // The picture goes in a low window.
        let high = if area.height() > 380.0 { 172.0 } else { 0.0 };
        if high > 0.0 {
            let o = area.min;
            if let Some(a) = self.art {
                let wide = 680.0f32.min(area.width() - 48.0);
                look::part(&mut ui.painter(), a[Art::Pictures as usize], PICS, rect(0.0, 206.0, 604.0 * wide / 680.0, 103.0), rect(o.x + 48.0, o.y, wide, 170.0));
            }
            self.hero.away = self.away;
            self.hero.draw(ui, o + vec2(-6.0, 0.0));
            look::line(ui, "Windows", 12.0, Weight::Regular, DEEP, o.x + 174.0, o.y + 24.0);
            two(ui, "my ", "Fluxer", 30.0, o.x + 178.0, o.y + 52.0);
            let mut x = o.x + 178.0;
            for (n, (first, rest, act)) in [
                ("my", " Communities", self.state.guilds.first().map_or(Do::Add, |g| Do::Guild(g.id))),
                ("New", " Message", self.state.directs().first().map_or(Do::Find, |c| Do::Go(At::In(0, c.id)))),
                ("Find", " Friends", Do::Find),
            ].into_iter().enumerate() {
                let words = [(first, Weight::Bold, DEEP), (rest, Weight::Regular, LIGHT)].map(|(t, w, c)| (ui.layout_text(t, &TextStyle::new(11.2).weight(w)), c));
                let wide = words[0].0.size.x + words[1].0.size.x;
                let b = rect(x, o.y + 90.0, wide, 56.0);
                let r = look::press(ui, Id::new(("task", n)), &format!("{first}{rest}"), b.expand2(vec2(6.0, 2.0)));
                look::glow(&mut ui.painter(), r.rect, r.hovered as u8 as f32);
                let to = |w: f32| vec2((b.center().x - w / 2.0).round(), b.min.y);
                match n {
                    0 => {
                        if let Some(image) = self.state.guilds.first().and_then(|g| self.slabs.get(&g.id)).and_then(|s| s.0.shown()) {
                            let r = Rect::from_min_size(vec2(b.center().x, b.min.y + 18.0) - MIDDLE * 0.7, Vec2::splat(SLAB * 0.7));
                            ui.painter().image(r, 0.0, image, WHOLE, Color::WHITE);
                        }
                    }
                    1 => self.cut(ui, Art::Mail, rect(72.0, 56.0, 43.0, 37.0), to(43.0), 1.0),
                    _ => self.cut(ui, Art::Old, rect(51.0, 0.0, 41.0, 37.0), to(41.0), 1.0),
                }
                let mut at = x;
                for (l, c) in words {
                    ui.painter().text(vec2(at, b.max.y - 15.0), &l, c);
                    at += l.size.x;
                }
                ui.focus_ring(r.id, r.rect, 3.0);
                if r.clicked {
                    acts.push(act);
                }
                x = b.max.x + 34.0;
            }
        }
        let mut list = Rect { min: area.min + vec2(0.0, high), max: area.max };
        let field = rect(list.min.x, list.min.y + 4.0, 330.0f32.min(list.width() - 90.0), 26.0);
        let mut p = ui.painter();
        p.fill(field, 6.0, Color::WHITE);
        p.stroke(field.shrink(0.5), 5.5, 1.0, Color::hex(0x8FB9EE));
        drop(p);
        let enter = self.edit(ui, "add", "Join with an invite, or add a friend: Marco#0001", field.expand2(vec2(-9.0, -3.0)), 11.6);
        if pill(ui, "look", "Add", rect(field.max.x + 8.0, field.min.y + 2.0, 54.0, 22.0), false) || enter {
            acts.push(Do::Look);
        }
        list.min.y += 38.0;
        if let Some((code, name, about)) = &self.invite {
            let b = rect(list.min.x, list.min.y, field.width() + 62.0, 44.0);
            let mut p = ui.painter();
            p.gradient(b, 6.0, Color::hex(0xFFFEF9), Color::hex(0xFCF4DE), DOWN);
            p.stroke(b.shrink(0.5), 5.5, 1.0, Color::hex(0xE6CF8E));
            drop(p);
            let l = look::fit(ui, name, &TextStyle::new(12.0).weight(Weight::Semibold), b.width() - 150.0);
            let middle = if about.is_empty() { b.center().y } else { b.min.y + 14.0 };
            ui.painter().text(vec2(b.min.x + 12.0, (middle - l.size.y / 2.0).round()), &l, DEEP);
            look::line(ui, about, 10.6, Weight::Regular, GREY, b.min.x + 12.0, b.min.y + 31.0);
            if pill(ui, "join", "Join", rect(b.max.x - 128.0, b.min.y + 11.0, 56.0, 22.0), false) {
                acts.push(Do::Join(code.clone()));
            }
            if pill(ui, "not join", "Cancel", rect(b.max.x - 66.0, b.min.y + 11.0, 56.0, 22.0), true) {
                acts.push(Do::NoJoin);
            }
            list.min.y += 52.0;
        }
        let whole = ui.clip;
        ui.clip = list.intersect(whole);
        let wide = list.width() - 24.0;
        let columns = ((wide + 12.0) / 227.0).floor().max(1.0);
        let card = (wide - 12.0 * (columns - 1.0)) / columns;
        let looks = self.find.trim().to_lowercase();
        let mut y = list.min.y + 6.0 - self.scroll[1];
        let fits = |w: &Snow| self.state.name(0, *w).to_lowercase().contains(&looks);
        let (off, on): (Vec<Snow>, Vec<Snow>) = self.state.tied(FRIEND).into_iter().filter(fits).partition(|w| self.mood(*w).0 == Mood::Off);
        let asks: Vec<Snow> = self.state.tied(ASKS).into_iter().filter(fits).collect();
        let asked: Vec<Snow> = self.state.tied(ASKED).into_iter().filter(fits).collect();
        for (word, some) in [("Friend requests", asks), ("Waiting for their answer", asked), ("Online", on), ("Offline", off)] {
            let choices = match word {
                "Friend requests" => &[("Accept", true), ("Ignore", false)][..],
                "Waiting for their answer" => &[("Cancel", false)],
                _ => &[],
            };
            let asks = !choices.is_empty();
            if asks && some.is_empty() {
                continue;
            }
            Self::heading(ui, word, &plural(some.len(), if asks { "person" } else { "friend" }).replace("persons", "people"), list.min.x, y, wide);
            y += 25.0;
            for (n, &who) in some.iter().enumerate() {
                let b = rect(list.min.x + (n as f32 % columns) * (card + 12.0), y + (n as f32 / columns).floor() * 64.0, card, 58.0);
                if !b.intersects(&list) {
                    continue;
                }
                let (name, (mood, words)) = (self.state.name(0, who), self.mood(who));
                let r = look::press(ui, Id::new(("card", who)), &name, b);
                let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
                chosen(&mut ui.painter(), b, level);
                self.face(ui, who, rect(b.min.x + 13.0, b.min.y + 8.0, 42.0, 42.0));
                let room = card - if asks { 74.0 } else { 98.0 };
                let l = look::fit(ui, &name, &TextStyle::new(12.0).weight(Weight::Semibold), room);
                ui.painter().text(vec2(b.min.x + 66.0, (b.center().y - 9.0 - l.size.y / 2.0).round()), &l, DEEP);
                if asks {
                    for (k, &(word, yes)) in choices.iter().enumerate() {
                        if pill(ui, &format!("{word} {who}"), word, rect(b.min.x + 66.0 + 60.0 * k as f32, b.center().y + 3.0, 55.0, 20.0), !yes) {
                            acts.push(Do::Befriend(who, yes));
                        }
                    }
                    continue;
                }
                let l = look::fit(ui, words, &TextStyle::new(10.6), room);
                ui.painter().text(vec2(b.min.x + 66.0, (b.center().y + 9.0 - l.size.y / 2.0).round()), &l, GREY);
                dot(&mut ui.painter(), mood, vec2(b.max.x - 18.0, b.center().y));
                ui.focus_ring(r.id, b, 5.0);
                if r.clicked {
                    acts.push(Do::Person(who));
                }
            }
            y += (some.len() as f32 / columns).ceil() * 64.0 + 12.0;
        }
        ui.clip = whole;
        let height = y + self.scroll[1] - list.min.y;
        self.wheel(ui, 1, list, height);
    }

    /// The text of a message with what is bold and so on. Returns its height, and draws it if it has where to put clicks.
    fn flow(&self, ui: &mut Ui, m: &Message, at: Vec2, room: f32, mut acts: Option<&mut Vec<Do>>) -> f32 {
        let open = self.open.contains(&m.id);
        let (mut y, mut count) = (at.y, 0);
        for b in &m.words {
            if b.kind == Kind::Code {
                let l = ui.layout_text(&b.spans[0].0, &TextStyle::new(11.0).mono().wrap(room - 20.0));
                if acts.is_some() {
                    let f = rect(at.x, y + 3.0, room, l.size.y + 12.0);
                    ui.painter().fill(f, 5.0, Color::hex(0xF7FAFE));
                    ui.painter().stroke(f.shrink(0.5), 4.5, 1.0, Color::hex(0xBCD3F1));
                    ui.painter().text(f.min + vec2(10.0, 6.0), &l, INK);
                }
                y += l.size.y + 18.0;
                continue;
            }
            let (size, inset) = match b.kind {
                Kind::Head(n) => ([18.0, 15.5, 13.5][n - 1], 0.0),
                Kind::Quote => (12.0, 12.0),
                Kind::Item => (12.0, 14.0),
                _ => (12.0, 0.0),
            };
            let tall = ui.layout_text("x", &TextStyle::new(size)).size.y;
            let (first, left, right) = (y, at.x + inset, at.x + room);
            let mut x = left;
            for (text, look) in &b.spans {
                let mut style = TextStyle::new(if look.code { size - 1.0 } else { size });
                style.weight = if look.bold || matches!(b.kind, Kind::Head(_)) { Weight::Bold } else { Weight::Regular };
                (style.mono, style.italic) = (look.code, look.italic);
                for word in text.split_inclusive(' ') {
                    let mut rest = word;
                    while !rest.is_empty() {
                        // A word that is longer than a line goes on in the next one.
                        let mut part = rest;
                        while part.chars().count() > 1 && ui.layout_text(part.trim_end(), &style).size.x > right - left {
                            let half = part.chars().count() / 2;
                            part = &part[..part.char_indices().nth(half).map_or(part.len(), |c| c.0)];
                        }
                        rest = &rest[part.len()..];
                        let l = ui.layout_text(part, &style);
                        if x > left && x + l.size.x > right && x + ui.layout_text(part.trim_end(), &style).size.x > right {
                            (x, y) = (left, y + tall);
                        }
                        let f = rect(x, y, l.size.x, tall);
                        x += l.size.x;
                        count += 1;
                        let Some(acts) = acts.as_deref_mut() else { continue };
                        self.word(ui, m, (part, look, count), f, &l, open, acts);
                    }
                }
            }
            y += tall;
            if acts.is_some() {
                match b.kind {
                    Kind::Quote => ui.painter().fill(rect(at.x, first + 1.0, 3.0, y - first - 2.0), 1.5, Color::hex(0x9BC1F2)),
                    Kind::Item => ui.painter().fill(rect(at.x + 4.0, first + tall / 2.0 - 1.5, 4.0, 4.0), Corner::Capsule, LIGHT),
                    _ => {}
                }
            }
        }
        y - at.y
    }

    /// One word of it, in its place.
    #[expect(clippy::too_many_arguments, reason = "only `flow` calls it")]
    fn word(&self, ui: &mut Ui, m: &Message, (text, look, n): (&str, &Look, usize), f: Rect, l: &std::rc::Rc<rust_glass::text::TextLayout>, open: bool, acts: &mut Vec<Do>) {
        if look.hidden && !open {
            let r = look::press(ui, Id::new(("hidden", m.id, n)), "Hidden. Click to show it", f);
            ui.painter().fill(f.expand2(vec2(0.5, -1.0)), 2.0, Color::hex(if r.hovered { 0x7F9CC4 } else { 0x93ABCD }));
            if r.clicked {
                acts.push(Do::Uncover(m.id));
            }
            return;
        }
        if look.hidden || look.code {
            ui.painter().fill(f.expand2(vec2(1.0, -0.5)), 2.0, Color::hex(0xDCE8F8));
        }
        let mut ink = INK;
        if let Some(link) = &look.link {
            let r = look::press(ui, Id::new(("word", m.id, n)), text, f);
            ink = if r.hovered { LIGHT } else { Color::hex(0x1B63BD) };
            if r.hovered {
                ui.painter().fill(rect(f.min.x, f.max.y - 2.0, f.width(), 1.0), 0.0, ink);
            }
            if r.clicked {
                acts.push(Do::Open(link.clone()));
            }
        }
        let mut p = ui.painter();
        p.text(vec2(f.min.x, (f.center().y - l.size.y / 2.0).round()), l, ink);
        for (on, y) in [(look.under, f.max.y - 2.0), (look.strike, f.center().y + 0.5)] {
            if on {
                p.fill(rect(f.min.x, y.round(), f.width(), 1.0), 0.0, ink);
            }
        }
    }

    /// One message at `y`. Returns its height.
    fn message(&self, ui: &mut Ui, m: &Message, b: (f32, f32, f32), area: Rect, acts: &mut Vec<Do>) -> f32 {
        let (x, y, wide) = b;
        let guild = if let At::In(g, _) = self.at { g } else { 0 };
        let (left, room) = (x + 58.0, wide - 74.0);
        let blocked = self.state.ties.get(&m.who) == Some(&BLOCKED);
        let text = if blocked { "A message from someone you blocked." } else { &m.text };
        let name = m.alias.clone().unwrap_or_else(|| self.state.name(guild, m.who));
        let l = ui.layout_text(text, &TextStyle::new(12.0).wrap(room));
        let rich = !blocked && !m.words.is_empty();
        let long = if rich { self.flow(ui, m, vec2(left, 0.0), room, None) } else { l.size.y };
        let above = if m.reply.is_some() && !blocked { 17.0 } else { 0.0 };
        let mut tall = above + 24.0 + if text.is_empty() { 0.0 } else { long };
        let extras = tall + 3.0;
        let high = |e: &Extra| match e {
            Extra::Picture { size, .. } => size.1 + 10.0,
            Extra::File { .. } | Extra::Thread(..) => 47.0,
            Extra::Link { about, .. } => if about.is_empty() { 29.0 } else { 45.0 },
        };
        let shown = if blocked { &[][..] } else { &m.extras };
        tall += shown.iter().map(high).sum::<f32>();
        let marks = tall + 5.0;
        tall += if m.marks.is_empty() || blocked { 0.0 } else { 26.0 };
        let b = rect(x, y, wide, (tall + 7.0).max(above + 51.0));
        if !b.intersects(&area) {
            return b.height();
        }
        // What is on the message takes the mouse, but it still is the one under it.
        let over = ui.ctx.input.pointer.is_some_and(|p| b.contains(p) && area.contains(p));
        if m.calls && !blocked {
            ui.painter().gradient(b, 6.0, Color::hex(0xFFFEF9), Color::hex(0xFCF4DE), DOWN);
            ui.painter().stroke(b.shrink(0.5), 5.5, 1.0, Color::hex(0xE6CF8E));
        } else if over {
            ui.painter().fill(b, 6.0, Color::white(0.6));
            ui.painter().stroke(b.shrink(0.5), 5.5, 1.0, Color::hex(0xC4DAF5));
        }
        if let Some((who, said)) = m.reply.as_ref().filter(|_| !blocked) {
            let said = if self.state.ties.get(who) == Some(&BLOCKED) { "\u{2026}" } else { &said[..] };
            let l = look::fit(ui, &format!("\u{21B0} {}: {said}", self.state.name(guild, *who)), &TextStyle::new(10.6), room);
            ui.painter().text(vec2(left, (y + 13.0 - l.size.y / 2.0).round()), &l, PALE);
        }
        let y = y + above;
        self.face(ui, m.who, rect(x + 10.0, y + 7.0, 38.0, 38.0));
        let n = look::fit(ui, &name, &TextStyle::new(12.0).weight(Weight::Semibold), room - 150.0);
        ui.painter().text(vec2(left, (y + 14.0 - n.size.y / 2.0).round()), &n, colors(m.who)[2]);
        let clock = files::clock(shelf::from_unix(m.at));
        look::line(ui, &format!("{clock}{}", if m.edited { ", edited" } else { "" }), 10.2, Weight::Regular, PALE, left + n.size.x + 8.0, y + 14.5);
        if rich {
            self.flow(ui, m, vec2(left, y + 23.0), room, Some(acts));
        } else if !text.is_empty() {
            ui.painter().text(vec2(left, y + 23.0), &l, if blocked || m.told { PALE } else { INK });
        }
        let y = y - above;
        let mut at = y + extras;
        for (n, e) in shown.iter().enumerate() {
            let id = Id::new(("extra", m.id, n));
            let (link, label) = match e {
                Extra::Picture { link, name, .. } | Extra::File { link, name, .. } => (link, name),
                Extra::Link { link, title, .. } => (link, title),
                Extra::Thread(_, name) => (&String::new(), name),
            };
            let f = match e {
                Extra::Picture { size, .. } => rect(left, at + 4.0, size.0, size.1),
                Extra::File { .. } | Extra::Thread(..) => rect(left, at + 2.0, 240.0f32.min(room), 40.0),
                Extra::Link { .. } => rect(left, at + 3.0, 380.0f32.min(room), high(e) - 5.0),
            };
            let r = look::press(ui, id, label, f);
            match e {
                Extra::Picture { from, .. } => {
                    ui.painter().shadow(f.translate(vec2(0.0, 1.0)), 5.0, 4.0, Color::hex(0x17386A).alpha(0.4));
                    ui.painter().fill(f.expand(3.0), 6.0, Color::WHITE);
                    match self.pic(from) {
                        Some(i) => ui.painter().image(f, 3.0, i, WHOLE, Color::WHITE),
                        None => ui.painter().gradient(f, 3.0, Color::hex(0xE4EEFB), Color::hex(0xCFE2FC), DOWN),
                    }
                }
                _ => {
                    ui.painter().gradient(f, 6.0, Color::WHITE, Color::hex(if r.hovered { 0xD3E5FC } else { 0xE4EEFB }), DOWN);
                    ui.painter().stroke(f.shrink(0.5), 5.5, 1.0, Color::hex(0xA9CBF4));
                    let (inset, about) = match e {
                        Extra::File { size, .. } => {
                            self.cut(ui, Art::Mail, rect(72.0, 28.0, 18.0, 18.0), f.min + vec2(9.0, 8.0), 1.4);
                            (43.0, bytes(*size))
                        }
                        Extra::Link { about, .. } => (11.0, about.clone()),
                        Extra::Thread(t, _) => (11.0, format!("Thread, {}", plural(self.state.channel(*t).map_or(0, |t| t.count) as usize, "message"))),
                        _ => (0.0, String::new()),
                    };
                    let l = look::fit(ui, label, &TextStyle::new(11.6).weight(Weight::Semibold), f.width() - inset - 10.0);
                    let middle = if about.is_empty() { f.center().y } else { f.min.y + 12.0 };
                    ui.painter().text(vec2(f.min.x + inset, (middle - l.size.y / 2.0).round()), &l, DEEP);
                    let l = look::fit(ui, &about, &TextStyle::new(11.0), f.width() - inset - 10.0);
                    ui.painter().text(vec2(f.min.x + inset, (f.min.y + 28.0 - l.size.y / 2.0).round()), &l, GREY);
                }
            }
            ui.focus_ring(r.id, f, 5.0);
            if r.clicked
                && let Extra::Thread(t, _) = e
            {
                acts.push(Do::Go(At::In(guild, *t)));
            }
            if r.clicked && !link.is_empty() {
                acts.push(Do::Open(link.clone()));
            }
            at += high(e);
        }
        let mut at = left;
        for (k, mark) in m.marks.iter().enumerate().filter(|_| !blocked) {
            let own = (mark.own != 0).then(|| self.pic(&self.state.emoji(mark.own))).flatten();
            let s = ui.layout_text(&if mark.own == 0 { mark.name.clone() } else { format!(":{}:", mark.name) }, &TextStyle::new(11.0));
            let sign = if own.is_some() { 14.0 } else { s.size.x };
            let l = ui.layout_text(&mark.count.to_string(), &TextStyle::new(11.0).weight(if mark.mine { Weight::Semibold } else { Weight::Regular }));
            let b = rect(at, y + marks, sign + l.size.x + 21.0, 19.0);
            if b.max.x > left + room {
                break;
            }
            let r = look::press(ui, Id::new(("mark", m.id, k)), &format!("{} {}", mark.name, mark.count), b);
            let mut p = ui.painter();
            if mark.mine {
                p.gradient(b, Corner::Capsule, Color::hex(0xE8F3FF), Color::hex(0xBCD9FB), DOWN);
            } else {
                p.fill(b, Corner::Capsule, Color::white(if r.hovered { 1.0 } else { 0.72 }));
            }
            p.stroke(b.shrink(0.5), Corner::Capsule, 1.0, if mark.mine { LIGHT } else { Color::hex(0xBCD3F1) });
            match own {
                Some(i) => p.image(rect(at + 8.0, b.center().y - 7.0, 14.0, 14.0), 0.0, i, WHOLE, Color::WHITE),
                None => p.text(vec2(at + 8.0, (b.center().y - s.size.y / 2.0).round()), &s, if mark.own == 0 { Color::WHITE } else { GREY }),
            }
            p.text(vec2(at + 13.0 + sign, (b.center().y - l.size.y / 2.0).round()), &l, if mark.mine { DEEP } else { GREY });
            drop(p);
            ui.focus_ring(r.id, b, Corner::Capsule);
            if r.clicked {
                acts.push(Do::Mark(m.id, mark.clone()));
            }
            at = b.max.x + 5.0;
        }
        let size = b;
        if over && !m.told && !m.begins && !blocked {
            let mut b = rect(x + wide - 56.0, y + 5.0, 48.0, 19.0);
            // Where a thread can begin, and there is none yet.
            let can = self.at_channel().and_then(|c| self.state.channel(c)).is_some_and(Channel::is_text) && !m.extras.iter().any(|e| matches!(e, Extra::Thread(..)));
            if can && m.raw.is_some() {
                if pill(ui, &format!("thread {}", m.id), "Thread", rect(b.min.x - 4.0, b.min.y, 52.0, 19.0), false) {
                    acts.push(Do::Begin(Some(m.id)));
                }
                b = b.translate(vec2(-56.0, 0.0));
            }
            if pill(ui, &format!("reply {}", m.id), "Reply", b, false) {
                acts.push(Do::Reply(Some((m.id, m.who))));
            }
            if m.who == self.state.me {
                let sure = self.gone.0 == m.id && ui.ctx.time < self.gone.1;
                let b = rect(b.min.x - 58.0, b.min.y, 54.0, 19.0);
                if pill(ui, &format!("delete {}", m.id), if sure { "Really?" } else { "Delete" }, b, true) {
                    acts.push(Do::Delete(m.id));
                }
                if m.raw.is_some() && pill(ui, &format!("change {}", m.id), "Edit", rect(b.min.x - 44.0, b.min.y, 40.0, 19.0), false) {
                    acts.push(Do::Change(Some(m.id)));
                }
                return size.height();
            }
            for (k, sign) in ["\u{1F44D}", "\u{2764}\u{FE0F}", "\u{1F602}"].into_iter().enumerate() {
                if pill(ui, &format!("{sign} {}", m.id), sign, rect(b.min.x - 34.0 * (k + 1) as f32, b.min.y, 30.0, 19.0), false) {
                    acts.push(Do::Mark(m.id, state::Mark { name: sign.into(), own: 0, count: 0, mine: false }));
                }
            }
        }
        b.height()
    }

    /// The posts of a forum, or the threads of a channel, and a new one while it is written.
    fn board(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Do>) {
        self.low = false;
        let At::In(g, c) = self.at else { return };
        let Some(channel) = self.state.channel(c).cloned() else { return };
        let forum = channel.is_forum();
        let (one, add) = if forum { ("post", "New Post") } else { ("thread", "New Thread") };
        if forum {
            self.head(ui, area, &channel);
        } else {
            self.heads(ui, area, ("threads: ", &channel.name), ("In ", &format!("#{}", channel.name)));
        }
        let mut list = Rect { min: area.min + vec2(0.0, 59.0), max: area.max };
        if self.begin.is_some() {
            // The name above the field for the first message.
            list.max.y -= 38.0 + 19.0 + 36.0 + 8.0;
            let b = rect(area.min.x, area.max.y - 38.0 - 19.0 - 32.0, area.width(), 28.0);
            let mut p = ui.painter();
            p.fill(b, 6.0, Color::WHITE);
            p.stroke(b.shrink(0.5), 5.5, 1.0, Color::hex(0x8FB9EE));
            drop(p);
            let hint = format!("Name of the {one}");
            let enter = self.edit(ui, "title", &hint, Rect { min: b.min + vec2(10.0, 4.0), max: b.max - vec2(72.0, 4.0) }, 12.4);
            if pill(ui, "no thread", "Cancel", rect(b.max.x - 63.0, b.min.y + 4.0, 57.0, 20.0), true) {
                acts.push(Do::Leave);
            }
            if enter {
                self.focus = Some("message");
            }
            self.composer(ui, area, if forum { "The first message" } else { "The first message, if you like" }, acts);
        }
        // The labels, of which one shows only its posts, or up to five go with the new one.
        let (mut x, begins) = (list.min.x + 2.0, self.begin.is_some());
        if !begins {
            let wide = ui.layout_text(add, &TextStyle::new(11.2).weight(Weight::Medium)).size.x + 22.0;
            if pill(ui, "begin", add, rect(x, list.min.y, wide, 22.0), false) {
                acts.push(Do::Begin(None));
            }
            x += wide + 14.0;
        }
        for l in channel.choices.iter().filter(|l| !(begins && l.moderated)) {
            let on = if begins { self.labels.contains(&l.id) } else { self.label == Some(l.id) };
            let name = if on { format!("\u{2713} {}", l.name) } else { l.name.clone() };
            let wide = ui.layout_text(&name, &TextStyle::new(11.2).weight(Weight::Medium)).size.x + 18.0;
            if x + wide > list.max.x {
                (x, list.min.y) = (list.min.x + 2.0, list.min.y + 24.0);
            }
            if pill(ui, &format!("label {}", l.id), &name, rect(x, list.min.y + 1.0, wide, 20.0), false) {
                acts.push(Do::Label(l.id));
            }
            x += wide + 6.0;
        }
        list.min.y += 30.0;

        let looks = self.search.trim().to_lowercase();
        let all = self.state.guild(g).map(|g| g.threads(c)).unwrap_or_default();
        let some: Vec<Channel> = all.into_iter().filter(|t| t.name.to_lowercase().contains(&looks) && self.label.is_none_or(|l| t.labels.contains(&l))).cloned().collect();
        let (load, more) = self.state.boards.get(&c).map_or((Load::Comes, false), |b| (b.load.clone(), b.more));
        let whole = ui.clip;
        ui.clip = list.intersect(whole);
        let wide = list.width() - 24.0;
        let mut y = list.min.y - self.scroll[0];
        for t in &some {
            let first = self.state.firsts.get(&t.id);
            let b = rect(list.min.x, y + 2.0, wide, 62.0);
            y += 68.0;
            if !b.intersects(&list) {
                continue;
            }
            let r = look::press(ui, Id::new(("post", t.id)), &t.name, b);
            let new = self.state.is_new(t) || self.state.calls(t.id) > 0;
            let mut p = ui.painter();
            p.gradient(b, 6.0, Color::WHITE, Color::hex(if r.hovered { 0xD9E8FC } else { 0xEDF4FD }), DOWN);
            p.stroke(b.shrink(0.5), 5.5, 1.0, Color::hex(if new { 0x6DA4E8 } else { 0xBCD3F1 }));
            drop(p);
            let blocked = self.state.ties.get(&t.owner) == Some(&BLOCKED);
            self.face(ui, t.owner, rect(b.min.x + 11.0, b.min.y + 12.0, 38.0, 38.0));
            let (left, room) = (b.min.x + 60.0, wide - 72.0);
            let count = plural(t.count as usize, if forum { "answer" } else { "message" });
            let at = first.map(|m| shelf::from_unix(m.at)).map_or(String::new(), |at| format!("{}, ", day(at, shelf::now())));
            let state = [(t.pinned, "pinned, "), (t.locked, "locked, "), (t.closed && !t.locked, "closed, ")].iter().filter(|s| s.0).map(|s| s.1).collect::<String>();
            let l = ui.layout_text(&format!("{at}{state}{count}"), &TextStyle::new(10.4));
            ui.painter().text(vec2(b.max.x - 12.0 - l.size.x, (b.min.y + 14.0 - l.size.y / 2.0).round()), &l, PALE);
            let name = look::fit(ui, &t.name, &TextStyle::new(12.6).weight(if new { Weight::Bold } else { Weight::Semibold }), room - l.size.x - 14.0);
            ui.painter().text(vec2(left, (b.min.y + 14.0 - name.size.y / 2.0).round()), &name, DEEP);
            let who = if t.owner == 0 { String::new() } else { format!("{}: ", self.state.name(g, t.owner)) };
            let said = match first {
                _ if blocked => "\u{2026}".into(),
                Some(m) if !m.text.is_empty() => words::flat(&m.text),
                Some(m) if !m.extras.is_empty() => "sent a file".into(),
                _ => String::new(),
            };
            let l = look::fit(ui, format!("{who}{said}").trim_end_matches(": "), &TextStyle::new(11.2), room);
            ui.painter().text(vec2(left, (b.min.y + 31.0 - l.size.y / 2.0).round()), &l, GREY);
            let mut x = left;
            for l in t.labels.iter().filter_map(|l| channel.choices.iter().find(|c| c.id == *l)) {
                let l = ui.layout_text(&l.name, &TextStyle::new(9.8));
                let c = rect(x, b.min.y + 41.0, l.size.x + 12.0, 15.0);
                if c.max.x > left + room {
                    break;
                }
                ui.painter().fill(c, Corner::Capsule, Color::hex(0xD3E5FC));
                ui.painter().text(vec2(c.min.x + 6.0, (c.center().y - l.size.y / 2.0).round()), &l, DEEP);
                x = c.max.x + 5.0;
            }
            ui.focus_ring(r.id, b, 6.0);
            if r.clicked {
                acts.push(Do::Go(At::In(g, t.id)));
            }
        }
        let said = match load {
            Load::Comes => format!("The {one}s are coming\u{2026}"),
            Load::Failed(e) => {
                if pill(ui, "again", "Try Again", rect(list.min.x + 10.0, y + 28.0, 76.0, 23.0), false) {
                    acts.push(Do::Posts);
                }
                e
            }
            Load::Here if more => "More are coming\u{2026}".into(),
            Load::Here if some.is_empty() && (self.label.is_some() || !looks.is_empty()) => "None of them fits.".into(),
            Load::Here if some.is_empty() => format!("There are no {one}s yet."),
            Load::Here => String::new(),
        };
        let l = look::fit(ui, &said, &TextStyle::new(11.4), wide - 20.0);
        ui.painter().text(vec2(list.min.x + 10.0, y + 7.0), &l, PALE);
        y += 58.0;
        ui.clip = whole;
        let height = y + self.scroll[0] - list.min.y;
        if height > list.height()
            && let Some(a) = self.art
        {
            window::bar(ui, a[6], 0, list.max.x - 21.0, list, (list.min.y + 12.0, list.max.y - 12.0), height, &mut self.scroll[0]);
        } else {
            self.scroll[0] = 0.0;
        }
        if more && self.scroll[0] > 0.0 && self.scroll[0] > height - list.height() - 200.0 && self.lost.is_none() {
            acts.push(Do::Posts);
        }
    }

    /// The name of a channel and what it is about. Returns how to name it.
    fn head(&self, ui: &mut Ui, area: Rect, channel: &Channel) -> String {
        let name = self.state.title(channel);
        let (head, topic, about, to) = match self.state.guild(channel.guild) {
            Some(g) => {
                if channel.is_thread() {
                    let of = self.state.channel(channel.parent);
                    let kind = if of.is_some_and(Channel::is_forum) { "post: " } else { "thread: " };
                    let of = of.map_or("", |c| &c.name);
                    let state = if channel.locked { ", locked" } else if channel.closed { ", closed until someone writes" } else { "" };
                    return self.heads(ui, area, (kind, &name), ("In ", &format!("#{of}{state}")));
                }
                let topic = if channel.topic.is_empty() { "none yet".into() } else { channel.topic.clone() };
                (format!("{}: ", g.name.split(' ').next().unwrap_or_default().to_lowercase()), "Topic: ", topic, format!("#{name}"))
            }
            None => ("chat: ".into(), "Direct message ", if channel.people.len() > 1 { "in a group" } else { "" }.into(), name.clone()),
        };
        self.heads(ui, area, (&head, &name), (topic, &about));
        to
    }

    fn heads(&self, ui: &mut Ui, area: Rect, (head, name): (&str, &str), (topic, about): (&str, &str)) -> String {
        let wide = area.width();
        let w = look::line(ui, head, 24.5, Weight::Semibold, Color::hex(0x9AA7BB), area.min.x, area.min.y + 23.0);
        let l = look::fit(ui, name, &TextStyle::new(24.5), (wide - w).max(20.0));
        ui.painter().text(vec2(area.min.x + w, (area.min.y + 23.0 - l.size.y / 2.0).round()), &l, Color::hex(0xA9B4C6));
        let w = look::line(ui, topic, 11.2, Weight::Regular, DEEP, area.min.x, area.min.y + 46.0);
        let l = look::fit(ui, about, &TextStyle::new(11.2), (wide - w).max(20.0));
        ui.painter().text(vec2(area.min.x + w, (area.min.y + 46.0 - l.size.y / 2.0).round()), &l, LIGHT);
        name.into()
    }

    fn talk(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Do>) {
        let At::In(_, c) = self.at else { return };
        let Some(channel) = self.state.channel(c) else { return };
        let locked = channel.locked;
        let to = self.head(ui, area, channel);
        let write = Rect { min: vec2(area.min.x, area.max.y - 38.0), max: area.max };
        let list = Rect { min: vec2(area.min.x, area.min.y + 59.0), max: vec2(area.max.x, write.min.y - 19.0) };
        // The messages are lent out while they are drawn.
        let talk = self.state.talks.remove(&c).unwrap_or_default();
        let looks = self.search.trim().to_lowercase();
        let some: Vec<(u64, &Message)> = talk.messages.iter().filter(|m| m.text.to_lowercase().contains(&looks)).map(|m| (shelf::from_unix(m.at), m)).collect();
        let whole = ui.clip;
        ui.clip = list.intersect(whole);
        let wide = list.width() - 24.0;
        let top = list.min.y - self.scroll[0];
        let mut y = top + 4.0;
        let said = match &talk.load {
            Load::Comes => "The messages are coming\u{2026}".into(),
            Load::Failed(e) => {
                if pill(ui, "again", "Try Again", rect(list.min.x + 10.0, y + 32.0, 76.0, 23.0), false) {
                    acts.push(Do::Again(c));
                }
                e.clone()
            }
            Load::Here if !looks.is_empty() => format!("{} found among those that were loaded.", plural(some.len(), "message")),
            Load::Here if talk.messages.is_empty() => format!("No messages yet. Say hello to {to}."),
            Load::Here if talk.more => "Older messages are coming\u{2026}".into(),
            Load::Here => "This is the beginning.".into(),
        };
        let l = look::fit(ui, &said, &TextStyle::new(11.4), wide - 20.0);
        ui.painter().text(vec2(list.min.x + 10.0, (y + 13.0 - l.size.y / 2.0).round()), &l, PALE);
        y += 27.0;
        let (today, mut last) = (shelf::now(), None);
        for (at, m) in &some {
            let this = at / shelf::DAY;
            if last != Some(this) {
                last = Some(this);
                y += 4.0;
                if y < list.max.y && y > list.min.y - 25.0 {
                    let count = some.iter().filter(|s| s.0 / shelf::DAY == this).count();
                    Self::heading(ui, &day(*at, today), &plural(count, "message"), list.min.x, y, wide);
                }
                y += 26.0;
            }
            y += self.message(ui, m, (list.min.x, y, wide), list, acts) + 2.0;
        }
        ui.clip = whole;
        let height = y - top + 4.0;
        let most = (height - list.height()).max(0.0);
        let before = self.scroll[0];
        if let Some(old) = self.hold.take() {
            // Older ones came above, and what was seen stays where it was.
            self.scroll[0] += height - old;
        } else if self.newest || (self.low && height != self.tall) {
            self.newest = talk.load == Load::Comes;
            self.scroll[0] = most;
        }
        if self.scroll[0] != before {
            ui.ctx.request_repaint();
        }
        self.tall = height;
        if height > list.height()
            && let Some(a) = self.art
        {
            let track = (list.min.y + 12.0, list.max.y - 12.0);
            window::bar(ui, a[6], 0, list.max.x - 21.0, list, track, height, &mut self.scroll[0]);
        } else {
            self.scroll[0] = 0.0;
        }
        self.low = self.scroll[0] >= most - 4.0;
        if self.scroll[0] < 200.0
            && talk.more
            && !talk.asked
            && !self.newest
            && self.lost.is_none()
            && let Some(first) = talk.messages.first()
        {
            acts.push(Do::Older(c, first.id));
        }
        self.state.talks.insert(c, talk);
        let hint = if locked { "This thread is locked. Only moderators can write here".into() } else { format!("Write to {to}") };
        self.composer(ui, area, &hint, acts);
    }

    /// The field at the bottom, and above it, who is answered, the files, or who writes.
    fn composer(&mut self, ui: &mut Ui, area: Rect, hint: &str, acts: &mut Vec<Do>) {
        let At::In(g, c) = self.at else { return };
        let write = Rect { min: vec2(area.min.x, area.max.y - 38.0), max: area.max };
        let time = ui.ctx.time;
        let line = write.min.y - 10.0;
        let mut x = area.min.x + 10.0;
        let to_whom = self.reply.map(|r| format!("Reply to {}", self.state.name(g, r.1)));
        // The names that begin with what is written after the last @.
        let begun = self.text.rfind('@').filter(|a| !self.text[..*a].ends_with(char::is_alphanumeric)).map(|a| self.text[a + 1..].to_lowercase());
        let mut names = begun.map_or(Vec::new(), |b| self.state.around(g, c).into_iter().filter(|n| n.0.to_lowercase().starts_with(&b)).collect());
        names.truncate(5);
        if !names.is_empty() {
            for (name, who) in names {
                let wide = ui.layout_text(&name, &TextStyle::new(11.2).weight(Weight::Medium)).size.x + 16.0;
                if x + wide > area.max.x {
                    break;
                }
                if pill(ui, &format!("call {who}"), &name, rect(x, line - 8.0, wide, 16.0), false) {
                    acts.push(Do::Name(name));
                }
                x += wide + 6.0;
            }
        } else if self.change.is_some() || self.reply.is_some() || !self.files.is_empty() || self.sending > 0 {
            let first = if self.change.is_some() { Some("Editing your message".into()) } else { to_whom };
            let files = self.files.iter().enumerate().map(|(n, f)| (file_name(f), Do::Unfile(n)));
            for (n, (words, act)) in first.map(|f| (f, Do::Leave)).into_iter().chain(files).enumerate() {
                let l = look::fit(ui, &words, &TextStyle::new(10.6).weight(Weight::Semibold), 150.0);
                if x + l.size.x + 34.0 > area.max.x {
                    look::line(ui, "\u{2026}", 10.6, Weight::Semibold, LIGHT, x, line);
                    break;
                }
                ui.painter().text(vec2(x, (line - l.size.y / 2.0).round()), &l, LIGHT);
                if pill(ui, &format!("without {n}"), "\u{00D7}", rect(x + 6.0 + l.size.x, line - 7.0, 18.0, 14.0), false) {
                    acts.push(act);
                }
                x += l.size.x + 36.0;
            }
            if self.sending > 0 {
                look::line(ui, "Files are on their way\u{2026}", 10.6, Weight::Regular, LIGHT, x, line);
            }
        } else {
            self.state.typing.retain(|t| t.2 > time);
            let who: Vec<_> = self.state.typing.iter().filter(|t| t.0 == c).map(|t| self.state.name(g, t.1)).collect();
            if !who.is_empty() {
                let words = if who.len() > 3 { "Several people are typing\u{2026}".into() } else { format!("{} {} typing\u{2026}", who.join(" and "), if who.len() == 1 { "is" } else { "are" }) };
                look::line(ui, &words, 10.6, Weight::Regular, LIGHT, area.min.x + 10.0, line);
                ui.ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        let mut p = ui.painter();
        p.shadow(write.translate(vec2(0.0, 1.0)), 8.0, 4.0, Color::hex(0x2C5FA0).alpha(0.2));
        p.fill(write, 8.0, Color::WHITE);
        p.gradient(Rect { max: vec2(write.max.x, write.min.y + 16.0), ..write }, 8.0, Color::hex(0xCFE2FC), Color::hex(0xCFE2FC).alpha(0.0), DOWN);
        let has = self.field.is_some() && self.had == self.field;
        p.stroke(write.shrink(0.5), 7.5, if has { 1.5 } else { 1.0 }, if has { LIGHT } else { Color::hex(0x8FB9EE) });
        drop(p);
        let clip = rect(write.min.x + 5.0, write.min.y + 6.0, 26.0, 26.0);
        let r = look::press(ui, Id::new("attach"), "Attach Files", clip);
        look::glow(&mut ui.painter(), clip, r.hovered as u8 as f32);
        self.cut(ui, Art::Mail, rect(72.0, 28.0, 18.0, 18.0), clip.min + vec2(4.0, 4.0), 1.0);
        ui.focus_ring(r.id, clip, 4.0);
        if r.clicked {
            acts.push(Do::Attach);
        }
        let send = rect(write.max.x - 55.0, write.min.y + 8.0, 47.0, 22.0);
        let smile = rect(send.min.x - 40.0, send.min.y, 32.0, 22.0);
        let r = Rect { min: vec2(write.min.x + 34.0, write.min.y + 7.0), max: vec2(smile.min.x - 8.0, write.max.y - 7.0) };
        let old = self.text.len();
        let enter = self.edit(ui, "message", hint, r, 12.4);
        if self.text.len() > old && !enter && time - self.wrote > 8.0 && self.begin.is_none() {
            self.wrote = time;
            self.ask(Ask::Typing(c));
        }
        let keys = &ui.ctx.input.keys;
        let pressed = |k: Key| keys.iter().any(|i| i.0 == k);
        if pressed(Key::Escape) && (self.change.is_some() || self.reply.is_some() || self.begin.is_some()) {
            acts.push(Do::Leave);
        }
        if pressed(Key::Up) && has && self.text.is_empty() {
            acts.push(Do::Change(None));
        }
        if keys.iter().any(|(k, m)| *k == Key::Char('v') && m.command) && has && shell::can_paste() {
            acts.extend(shell::copied(self.hwnd).map(|f| Do::Files(f.0)));
        }
        if pill(ui, "send", if self.change.is_some() { "Save" } else if self.begins { "\u{2026}" } else if self.begin.is_some() { "Post" } else { "Send" }, send, false) || enter {
            acts.push(Do::Send);
        }
        if pill(ui, "smile", "\u{263A}", smile, false) {
            acts.push(Do::Smile);
        }
    }

    fn page(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Do>) {
        let page = Rect { min: vec2(f.min.x + NEAR + 1.0, f.min.y + files::TOP), max: f.max - vec2(FAR + 1.0, FAR + 1.0) };
        let (whole, opacity) = (ui.clip, ui.opacity);
        if self.stage != Stage::In {
            self.door(ui, page, acts);
            return self.told(ui, page);
        }
        self.rail(ui, Rect { max: vec2(page.min.x + 84.0, page.max.y), ..page }, acts);
        self.left(ui, Rect { min: page.min + vec2(90.0, 0.0), max: vec2(page.min.x + 262.0, page.max.y - 10.0) }, acts);
        let mut main = Rect { min: page.min + vec2(282.0, 0.0), max: page.max - vec2(14.0, 12.0) };
        let shown = self.members && matches!(self.at, At::In(1.., _)) && page.width() > 860.0;
        let t = ui.ctx.animate(Id::new("members"), shown as u8 as f32, Tuning::SMOOTH).clamp(0.0, 1.0);
        if t > 0.01 {
            ui.opacity *= t;
            ui.clip = page.intersect(whole);
            let x = page.max.x - 210.0 * t;
            self.members(ui, Rect { min: vec2(x, page.min.y + 12.0), max: vec2(x + 196.0, page.max.y - 27.0) });
            (ui.clip, ui.opacity) = (whole, opacity);
            main.max.x -= 210.0 * t;
        }
        if self.at != At::Home {
            // Beside the dots in the corner.
            main.max.x -= 20.0 * (1.0 - t);
        }
        // Another place comes in from the right.
        let come = if shell::still() { 1.0 } else { ((ui.ctx.time - self.came) / 0.28).clamp(0.0, 1.0) as f32 };
        if come < 1.0 {
            ui.opacity *= come;
            ui.clip = main.expand2(vec2(12.0, 12.0)).intersect(whole);
            ui.ctx.request_repaint();
        }
        let main = main.translate(vec2((26.0 * (1.0 - come).powi(3)).round(), 0.0));
        if self.at == At::Home {
            self.home(ui, main, acts)
        } else if self.on_board() {
            self.board(ui, main, acts)
        } else {
            self.talk(ui, main, acts)
        }
        (ui.clip, ui.opacity) = (whole, opacity);
        // The dots in the corner, by which the window is sized.
        for (x, y) in [(8.5, 26.5), (17.5, 17.5), (8.5, 17.5), (17.5, 8.5), (26.5, 8.5)] {
            let c = f.max - vec2(FAR, FAR) - vec2(x, y);
            ui.painter().fill(Rect::from_center_size(c + vec2(0.0, 0.5), Vec2::splat(6.5)), Corner::Capsule, Color::black(0.22));
            ui.painter().fill(Rect::from_center_size(c, Vec2::splat(5.0)), Corner::Capsule, Color::WHITE);
        }
        self.told(ui, page);
    }

    /// Signing in. The user enters the code where they are signed in already, so this program never sees a password.
    fn door(&mut self, ui: &mut Ui, page: Rect, acts: &mut Vec<Do>) {
        let o = vec2((page.center().x - 250.0).max(page.min.x + 20.0), (page.center().y - 200.0).max(page.min.y + 8.0));
        self.hero.away = self.away;
        self.hero.draw(ui, o);
        look::line(ui, "Windows", 12.0, Weight::Regular, DEEP, o.x + 180.0, o.y + 34.0);
        two(ui, "my ", "Fluxer", 30.0, o.x + 184.0, o.y + 62.0);
        look::line(ui, "Not made by Fluxer. It is a client of its own, which Fluxer allows.", 11.0, Weight::Regular, PALE, o.x + 184.0, o.y + 92.0);
        let (x, mut y) = (o.x + 40.0, o.y + 184.0);
        let mut say = |ui: &mut Ui, text: &str, color: Color| {
            let l = ui.layout_text(text, &TextStyle::new(12.6).wrap(page.max.x.min(x + 440.0) - x - 10.0));
            ui.painter().text(vec2(x, y), &l, color);
            y += l.size.y + 12.0;
            y
        };
        let left = if let Stage::Code(_, _, until) = self.stage { until - ui.ctx.time } else { 0.0 };
        match self.stage.clone() {
            Stage::Out(why) => {
                if !why.is_empty() {
                    say(ui, &why, Color::hex(0xA4301A));
                }
                let y = say(ui, "Sign in with the Fluxer account you already have. You get a code here, and enter it on Fluxer\u{2019}s own page. This program never asks for your password.", INK);
                if pill(ui, "sign in", "Get a Code", rect(x, y + 4.0, 110.0, 26.0), false) {
                    acts.push(Do::SignIn);
                }
            }
            Stage::Code(code, link, _) if left > 0.0 => {
                say(ui, "1.  Open Fluxer\u{2019}s page and sign in there, if you aren\u{2019}t yet.", INK);
                let y = say(ui, "2.  Enter this code there and allow it. Then this window goes on by itself.", INK);
                let b = rect(x, y + 2.0, 330.0, 58.0);
                let mut p = ui.painter();
                p.shadow(b.translate(vec2(0.0, 1.0)), 8.0, 4.0, Color::hex(0x2C5FA0).alpha(0.25));
                p.gradient(b, 8.0, Color::WHITE, Color::hex(0xDFEBFB), DOWN);
                p.stroke(b.shrink(0.5), 7.5, 1.0, Color::hex(0x8FB9EE));
                drop(p);
                let middle = code.len().div_ceil(2);
                let l = ui.layout_text(&format!("{}  {}", &code[..middle], &code[middle..]), &TextStyle::new(30.0).weight(Weight::Medium));
                ui.painter().text(b.center() - l.size / 2.0, &l, DEEP);
                if pill(ui, "page", "Open the Page", rect(x, b.max.y + 14.0, 110.0, 26.0), false) {
                    acts.push(Do::Open(link));
                }
                if pill(ui, "copy", "Copy the Code", rect(x + 118.0, b.max.y + 14.0, 110.0, 26.0), false) {
                    acts.push(Do::Copy(code));
                }
                if pill(ui, "cancel", "Cancel", rect(x + 236.0, b.max.y + 14.0, 94.0, 26.0), true) {
                    acts.push(Do::Cancel);
                }
                let left = left.ceil() as u32;
                look::line(ui, &format!("Valid for {}:{:02} more. Give it to nobody.", left / 60, left % 60), 11.0, Weight::Regular, PALE, x, b.max.y + 58.0);
                ui.ctx.request_repaint_after(Duration::from_secs(1));
            }
            Stage::Code(..) => {
                acts.push(Do::Cancel);
            }
            Stage::Asked => _ = say(ui, "Fluxer is asked for a code\u{2026}", INK),
            Stage::Comes | Stage::In => {
                let y = say(ui, self.lost.as_deref().unwrap_or("Connecting to Fluxer\u{2026}"), INK);
                if self.lost.is_some() {
                    look::line(ui, "It is tried again by itself.", 11.0, Weight::Regular, PALE, x, y + 6.0);
                }
            }
        }
    }

    /// What isn't there, said for a moment.
    fn told(&mut self, ui: &mut Ui, page: Rect) {
        if let Some(why) = self.lost.as_ref().filter(|_| self.stage == Stage::In) {
            let l = ui.layout_text(&format!("{why} Trying again\u{2026}"), &TextStyle::new(11.4));
            let b = Rect::from_center_size(vec2(page.center().x, page.min.y + 14.0), l.size + vec2(28.0, 10.0));
            let mut p = ui.painter();
            p.shadow(b.translate(vec2(0.0, 2.0)), 6.0, 6.0, Color::hex(0x0F2F66).alpha(0.3));
            p.gradient(b, 6.0, Color::hex(0xFFFEF9), Color::hex(0xFBE9B8), DOWN);
            p.stroke(b.shrink(0.5), 5.5, 1.0, Color::hex(0xE6CF8E));
            p.text(b.center() - l.size / 2.0, &l, INK);
        }
        let Some((text, since)) = &self.note else { return };
        let left = 2.4 + 0.03 * text.len() as f64 - (ui.ctx.time - since);
        if left <= 0.0 {
            self.note = None;
            return;
        }
        let (whole, l) = (ui.opacity, ui.layout_text(text, &TextStyle::new(11.8).wrap(page.width() - 120.0)));
        ui.opacity *= (left / 0.3).min(1.0) as f32;
        let b = Rect::from_center_size(vec2(page.center().x, page.max.y - 76.0), l.size + vec2(34.0, 18.0));
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(0.0, 5.0)), 7.0, 14.0, Color::hex(0x0F2F66).alpha(0.35));
        p.gradient(b, 7.0, Color::WHITE, Color::hex(0xDBE8FA), DOWN);
        p.stroke(b.shrink(0.5), 6.5, 1.0, Color::hex(0x8FB9EE));
        p.text(b.center() - l.size / 2.0, &l, DEEP);
        drop(p);
        ui.opacity = whole;
        ui.ctx.request_repaint();
    }
}

/// A picture with a light back where it has none, for the inside of a slab is dark.
fn on_glass(mut p: Picture) -> Picture {
    for c in p.rgba.chunks_exact_mut(4) {
        let a = c[3] as u32;
        for (v, back) in c.iter_mut().zip([0xCFu32, 0xE2, 0xFC]) {
            *v = ((*v as u32 * a + back * (255 - a)) / 255) as u8;
        }
        c[3] = 255;
    }
    p
}

/// The parts of one slab: its back, and what stands before that.
fn part(all: &Picture, n: usize) -> Picture {
    let size = (all.width * all.width / 2 * 4) as usize;
    Picture { width: all.width, height: all.width / 2, rgba: all.rgba[n * size..][..size].to_vec() }
}

impl App for Fluxer {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        self.hwnd = window::dress(window, SIZE, true, 0.0).unwrap_or_default();
        if let Some(w) = ctx.waker() {
            let _ = WAKER.set(w);
        }
        // SAFETY: the window belongs to this thread, and `goal_proc` keeps no data.
        let _ = unsafe { SetWindowSubclass(HWND(self.hwnd as _), Some(goal_proc), 7, 0) };
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.art = look::art(ctx, [files::FRAME, files::PARTS, files::LISTS, files::OLDS, SHEET, files::PICTURES_ART, window::PARTS]);
        let Ok(all) = picture::from_png(SLABS) else { return };
        self.friends = Cube::with(ctx, &part(&all, 0), 2.0);
        self.hero = Cube::with(ctx, &part(&all, 0), 0.0);
        [&mut self.friends, &mut self.hero].into_iter().for_each(|s| s.still = shell::still());
        if link::has_key() {
            self.connect(ctx);
        }
    }

    fn window_event(&mut self, ctx: &mut Context, event: &WindowEvent) -> bool {
        if let WindowEvent::Focused(on) = event {
            self.away = !on;
            ctx.request_repaint();
        }
        false
    }

    fn file_dropped(&mut self, ctx: &mut Context, path: &std::path::Path) {
        self.act(ctx, Do::Files(vec![path.into()]));
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        window::moves(ctx, self.hwnd);
        self.hear(ctx);
        for files in self.picked.1.try_iter().collect::<Vec<_>>().into_iter().filter(|f| !f.is_empty()) {
            self.act(ctx, Do::Files(files));
        }
        if self.stage == Stage::In
            && let c @ 1.. = GOAL.swap(0, Ordering::SeqCst)
            && let Some(g) = self.state.channel(c).map(|c| c.guild)
        {
            self.act(ctx, Do::Go(At::In(g, c)));
        }
        self.note_read(ctx);
        if ctx.input.keys.iter().any(|(k, m)| *k == Key::Char('w') && m.command) && self.close_requested(ctx) {
            return;
        }
        let (f, zoomed) = window::place(ctx, self.hwnd);
        let place = self.place();
        let mut acts = Vec::new();
        region(ctx, "fluxer", ctx.screen, |ui| {
            let Some(art) = self.art else { return };
            window::frame(ui, art[0], DESIGN, f, [230.0, 150.0, 60.0, 60.0]);
            window::title(ui, art[6], self.hwnd, f, zoomed, &place, false);
            if self.stage == Stage::In {
                self.bars(ui, f, &mut acts);
            }
            self.page(ui, f, &mut acts);
        });
        for a in acts {
            self.act(ctx, a);
        }
    }
}
