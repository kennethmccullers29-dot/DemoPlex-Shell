//! The sidebar, after the user's design in Figma: `assets/side-background.png` is its surface, `side-parts.png` has
//! the buttons and pictures at the places where they belong, and `side-pause.png` and `side-paper.png` are the
//! button without its triangle and the note without its drawing. All are twice as large as on the screen.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use rust_glass::winit::event::{ElementState, WindowEvent};
use rust_glass::winit::window::{CursorIcon, Window as Host};
use windows::Win32::Foundation::{HWND, RECT, SYSTEMTIME};
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::agenda::{self, Due};
use crate::apps::{self, Found};
use crate::live::{self, News, Order, Song};
use crate::mail::{self, Letter};
use crate::piece::Message;
use crate::pins::{self, Line, Person, Pins};
use crate::shell;
use crate::{desk, files, look, piece, post, start, web};

const DESIGN: Vec2 = vec2(desk::SIDE, 1058.0);
const WIDE: f32 = desk::SIDE;
/// Where text and pictures begin, and text next to a picture.
const PAD: f32 = 7.0;
const TEXT: f32 = 29.0;
const ROW: f32 = 22.0;
const LINE: f32 = 18.0;
const HEAD: f32 = 25.0;
/// Rows in the tile of programs, as in the design.
const PROGRAMS: usize = 7;
/// Seconds it takes to slide in, and for one photo to follow another.
const SLIDE: f64 = 0.45;
const FADE: f64 = 0.8;
/// How far the pointer moves with a tile before the tile comes along.
const SLACK: f32 = 6.0;
/// Three small letters, 22 wide: a new one, one that was seen, and one that stands for none. Below them a large one.
/// They are from the demo of 2002.
pub const LETTERS: &[u8] = include_bytes!("../assets/mail-parts.png");
pub const LETTERS_SIZE: Vec2 = vec2(160.0, 160.0);
/// The skyline of the demo, without the words on it.
pub const CITY: &[u8] = include_bytes!("../assets/side-city.png");
pub const CITY_SIZE: Vec2 = vec2(106.0, 36.0);
/// Cities to choose from, with what Windows calls their time.
const CITIES: [(&str, &str); 28] = [
    ("Amsterdam", "W. Europe Standard Time"),
    ("Anchorage", "Alaskan Standard Time"),
    ("Atlanta", "Eastern Standard Time"),
    ("Berlin", "W. Europe Standard Time"),
    ("Cairo", "Egypt Standard Time"),
    ("Chicago", "Central Standard Time"),
    ("Dallas", "Central Standard Time"),
    ("Denver", "Mountain Standard Time"),
    ("Dubai", "Arabian Standard Time"),
    ("Hong Kong", "China Standard Time"),
    ("Honolulu", "Hawaiian Standard Time"),
    ("Johannesburg", "South Africa Standard Time"),
    ("London", "GMT Standard Time"),
    ("Los Angeles", "Pacific Standard Time"),
    ("Mexico City", "Central Standard Time (Mexico)"),
    ("Miami", "Eastern Standard Time"),
    ("Mumbai", "India Standard Time"),
    ("New York", "Eastern Standard Time"),
    ("Paris", "Romance Standard Time"),
    ("Phoenix", "US Mountain Standard Time"),
    ("S\u{e3}o Paulo", "E. South America Standard Time"),
    ("Seattle", "Pacific Standard Time"),
    ("Seoul", "Korea Standard Time"),
    ("Singapore", "Singapore Standard Time"),
    ("Sydney", "AUS Eastern Standard Time"),
    ("Tokyo", "Tokyo Standard Time"),
    ("Toronto", "Eastern Standard Time"),
    ("Vancouver", "Pacific Standard Time"),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tile {
    User,
    City,
    Contacts,
    Mail,
    Calendar,
    Slides,
    Player,
    Online,
    Notes,
    Programs,
    News,
    Clock,
}

impl Tile {
    pub const ALL: [Tile; 12] =
        [Tile::User, Tile::City, Tile::Contacts, Tile::Mail, Tile::Calendar, Tile::Slides, Tile::Player, Tile::Online, Tile::Notes, Tile::Programs, Tile::News, Tile::Clock];

    /// What `pins.txt` calls it, and its name for the user.
    pub fn names(self) -> (&'static str, &'static str) {
        match self {
            Tile::User => ("User", "My Account"),
            Tile::City => ("City", "City"),
            Tile::Contacts => ("Contacts", "Contacts"),
            Tile::Mail => ("Mail", "Mail"),
            Tile::Calendar => ("Calendar", "Calendar"),
            Tile::Slides => ("Slides", "Slide Show"),
            Tile::Player => ("Player", "Player"),
            Tile::Online => ("Online", "Go Online"),
            Tile::Notes => ("Notes", "Sticky Notes"),
            Tile::Programs => ("Programs", "Programs"),
            Tile::News => ("News", "News"),
            Tile::Clock => ("Clock", "Clock"),
        }
    }

    fn height(self, rows: usize) -> f32 {
        let rows = rows as f32;
        match self {
            Tile::Contacts | Tile::Programs | Tile::Mail => 26.0 + rows * ROW,
            Tile::User => 28.0,
            Tile::City => 47.0,
            Tile::Slides => 101.0,
            Tile::Player => 64.0,
            Tile::Online => 28.0,
            Tile::Notes => 120.0,
            Tile::News | Tile::Calendar => 28.0 + rows * LINE,
            Tile::Clock => 40.0,
        }
    }
}

/// All tiles in the order that the user gave them, with these names. One without a place, for it is new, comes after the
/// one that it usually follows. The clock is always the last.
pub fn arranged(names: &[&str]) -> Vec<Tile> {
    let mut all: Vec<Tile> = Vec::new();
    for t in names.iter().filter_map(|n| Tile::ALL.into_iter().find(|t| t.names().0.eq_ignore_ascii_case(n))) {
        if t != Tile::Clock && !all.contains(&t) {
            all.push(t);
        }
    }
    for (i, t) in Tile::ALL.into_iter().enumerate() {
        if !all.contains(&t) {
            let at = Tile::ALL[..i].last().filter(|_| t != Tile::Clock).map_or(if i == 0 { 0 } else { all.len() }, |before| 1 + all.iter().position(|a| a == before).unwrap());
            all.insert(at, t);
        }
    }
    all
}

/// The order after `tile` was dragged until its top is at `y`, over the tiles that are `shown`.
pub fn moved(order: &[Tile], shown: &[(Tile, f32, f32, usize)], tile: Tile, y: f32) -> Vec<Tile> {
    let (mut top, mut before) = (HEAD, Tile::Clock);
    for (t, from, to, _) in shown.iter().filter(|t| t.0 != tile && t.0 != Tile::Clock) {
        if y < top + (to - from) / 2.0 {
            before = *t;
            break;
        }
        top += to - from;
    }
    let mut all: Vec<Tile> = order.iter().copied().filter(|t| *t != tile).collect();
    all.insert(all.iter().position(|t| *t == before).unwrap_or(all.len()), tile);
    all
}

/// The tiles with their top, bottom and number of rows. The clock is at the bottom, the others follow each other from
/// the top. The news take what the contacts leave, and what doesn't fit is left out.
pub fn layout(height: f32, order: &[Tile], [contacts, mail, calendar, programs, news]: [usize; 5], hidden: impl Fn(Tile) -> bool) -> Vec<(Tile, f32, f32, usize)> {
    let mut tiles: Vec<(Tile, usize)> = order
        .iter()
        .copied()
        .filter(|t| !hidden(*t))
        .map(|t| (t, match t { Tile::Contacts | Tile::Mail => 1, Tile::Calendar => calendar.clamp(1, 3), Tile::Programs => programs.max(1), Tile::News => 2, _ => 0 }))
        .collect();
    let free = |tiles: &[(Tile, usize)]| height - HEAD - tiles.iter().map(|t| t.0.height(t.1)).sum::<f32>();
    for least in [Tile::Notes, Tile::Slides, Tile::News, Tile::Programs, Tile::City, Tile::Online, Tile::Calendar, Tile::Mail, Tile::User, Tile::Player, Tile::Contacts] {
        if free(&tiles) < 0.0 {
            tiles.retain(|t| t.0 != least);
        }
    }
    // First four lines of news, then the appointments, the mail and the contacts, then more news.
    for (tile, wanted, row) in [(Tile::News, news.min(4), LINE), (Tile::Calendar, calendar, LINE), (Tile::Mail, mail, ROW), (Tile::Contacts, contacts, ROW), (Tile::News, news, LINE)] {
        let more = (free(&tiles) / row).max(0.0) as usize;
        if let Some(t) = tiles.iter_mut().find(|t| t.0 == tile) {
            t.1 += wanted.saturating_sub(t.1).min(more);
        }
    }
    let mut y = HEAD;
    let mut all = Vec::new();
    for (tile, rows) in tiles {
        let top = if tile == Tile::Clock { height - tile.height(0) } else { y };
        y = top + tile.height(rows);
        all.push((tile, top, y, rows));
    }
    all
}

/// A tile under the pressed button of the mouse.
struct Held {
    tile: Tile,
    /// Where the pointer took it, from its top, and where it is now.
    grip: f32,
    y: f32,
    moves: bool,
}

#[derive(Default)]
pub struct Side {
    pub live: Option<(Sender<Order>, Receiver<News>)>,
    pub song: Option<Song>,
    pub online: Option<String>,
    pub pins: Pins,
    pub note: String,
    pub headlines: Vec<(String, String)>,
    /// `None` if the calendar can't be read.
    pub agenda: Option<Vec<Due>>,
    /// `None` as long as nobody tells about mail.
    pub mail: Option<Vec<Letter>>,
    /// Letters that were clicked, by their number.
    seen: HashSet<u32>,
    held: Option<Held>,
    /// Where each tile is on its way to its place.
    tops: HashMap<Tile, Spring>,
    /// The photo, the one before it, and when they changed.
    pub photo: Option<(PathBuf, ImageId, f32)>,
    pub before: Option<(ImageId, f32)>,
    pub photo_at: f64,
    pub no_photos: bool,
    pub began: Option<f64>,
    /// It slides out, and then hides.
    pub leaves: bool,
    pub still: bool,
    hwnd: isize,
    /// The blur behind it is off while it slides, for that would not move along.
    slides: bool,
    /// The background, the parts, the button, the paper, the letters and the skyline.
    art: Option<[ImageId; 6]>,
    pub name: String,
    /// The picture of the user's account.
    me: Option<ImageId>,
    /// The time zone of the city, with its name.
    zone: (String, Option<DYNAMIC_TIME_ZONE_INFORMATION>),
    /// The tile whose menu opens in the next frame.
    asks: Option<Tile>,
    apps: Vec<apps::App>,
    used: Vec<usize>,
    found: Option<(Sender<Found>, Receiver<Found>)>,
    icons: HashMap<String, ImageId>,
    /// Programs whose icons were asked for.
    asked: HashSet<String>,
}

pub fn run() -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    rust_glass::run(piece::options(piece::SIDE), Side { still: shell::still(), name: live::user_name(), ..Default::default() })
}

fn place() -> RECT {
    let free = desk::free_area(desk::screen(), desk::scale(), true);
    RECT { left: free.right, right: desk::screen().right, ..free }
}

/// Hour and minute, both as texts, and the seconds until the next minute.
fn now() -> (f32, f32, String, String, u64) {
    let text = |n: i32, t: &[u16]| String::from_utf16_lossy(&t[..(n - 1).max(0) as usize]);
    let (mut time, mut date) = ([0u16; 32], [0u16; 64]);
    // SAFETY: plain calls that write into the buffers. The length includes a zero at the end.
    unsafe {
        let t = GetLocalTime();
        let n = GetTimeFormatEx(PCWSTR::null(), Default::default(), Some(&t), w!("h:mm"), Some(&mut time));
        let time = text(n, &time);
        let n = GetDateFormatEx(PCWSTR::null(), Default::default(), Some(&t), w!("ddd MMM d"), Some(&mut date), PCWSTR::null());
        (t.wHour as f32, t.wMinute as f32, time, text(n, &date), 60 - (t.wSecond as u64).min(59))
    }
}

/// A time zone by its name in Windows.
pub fn zone(name: &str) -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    let mut zones = (0..).map_while(|i| {
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // SAFETY: a plain call that writes into `z`.
        (unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } == 0).then_some(z)
    });
    zones.find(|z| String::from_utf16_lossy(&z.TimeZoneKeyName).split('\0').next() == Some(name))
}

/// Hour and minute in a city, as in the demo, and "tomorrow" or "yesterday" if it isn't today there. It is the time of
/// this computer without a zone.
pub fn time_in(zone: Option<&DYNAMIC_TIME_ZONE_INFORMATION>) -> String {
    let mut text = [0u16; 32];
    // SAFETY: plain calls that write into what is given to them. The length includes a zero at the end.
    unsafe {
        let here = GetLocalTime();
        let mut there = here;
        if zone.is_some() {
            let _ = SystemTimeToTzSpecificLocalTimeEx(zone.map(|z| z as *const _), &GetSystemTime(), &mut there);
        }
        let n = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&there), None, Some(&mut text));
        let time = String::from_utf16_lossy(&text[..(n - 1).max(0) as usize]).to_lowercase();
        let day = |t: SYSTEMTIME| (t.wYear, t.wMonth, t.wDay);
        match day(there).cmp(&day(here)) {
            std::cmp::Ordering::Less => format!("{time} yesterday"),
            std::cmp::Ordering::Equal => time,
            std::cmp::Ordering::Greater => format!("{time} tomorrow"),
        }
    }
}

/// Lets the user choose a city from a menu at the pointer.
pub fn choose_city(h: isize) {
    let now = pins::load().unwrap_or_default().city().0;
    let mut items: Vec<(&str, bool)> = CITIES.iter().map(|c| (c.0, c.0 == now)).collect();
    items.extend([("", false), ("Another city\u{2026}", false)]);
    let result = match shell::choose(h, &items) {
        Some(i) if i < CITIES.len() => pins::edit(|p| p.set_city(CITIES[i].0, CITIES[i].1)),
        // It is in the file now, ready to be changed.
        Some(_) => pins::edit(|p| {
            let (city, zone) = p.city();
            p.set_city(&city, &zone);
        })
        .map(|_| edit_pins()),
        None => return,
    };
    if let Err(e) = result {
        eprintln!("can't write the pins: {e}");
    }
    piece::send(piece::SIDE, Message::PinsChanged);
}

/// What the user can do with the account.
fn account_menu(h: isize) {
    match shell::choose(h, &[("Lock or switch user", false), ("Log off", false), ("", false), ("Change my account\u{2026}", false)]) {
        Some(0) => start::end(start::Power::Lock),
        Some(1) => start::end(start::Power::LogOff),
        Some(_) => apps::open("ms-settings:yourinfo"),
        None => {}
    }
}

/// Asks for a folder and pins it. On a thread, so that the sidebar goes on.
pub fn pick_folder() {
    shell::aside(|| {
        if let Some(p) = shell::pick_folder(0) {
            pin_folder(p);
        }
    });
}

pub fn pin_folder(p: PathBuf) {
    let line = Line::Folder(p);
    let result = pins::edit(|pins| {
        if !pins.0.contains(&line) {
            pins.0.push(line);
        }
    });
    if let Err(e) = result {
        eprintln!("can't write the pins: {e}");
    }
}

/// Opens the window for the tiles, or brings it back. It ends with the shell, like the pieces.
fn open_tiles() {
    // SAFETY: plain calls. The click was here, so this process may let another one come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if let Some(h) = piece::find(piece::TILES) {
            let _ = ShowWindowAsync(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(h);
            return;
        }
    }
    let parent = std::env::args().nth(2).unwrap_or_default();
    let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(["tiles", &parent]).spawn());
    if let Err(e) = started {
        eprintln!("can't open the tiles: {e}");
    }
}

/// Opens the note in the text editor.
pub fn edit_note() {
    let file = pins::note_file();
    let made = std::fs::create_dir_all(file.parent().unwrap()).and_then(|_| std::fs::OpenOptions::new().append(true).create(true).open(&file));
    match made {
        Ok(_) => apps::open(&file.to_string_lossy()),
        Err(e) => eprintln!("can't write the note: {e}"),
    }
}

/// Opens the page "my Contacts".
pub fn show_contacts() {
    files::show(Some(std::path::Path::new(files::CONTACTS)));
}

/// Opens the calendar of MSN, with this appointment chosen.
pub fn show_calendar(id: &str) {
    let page = format!("{}calendar", files::msn::HOME);
    let one = format!("{page}#{id}");
    files::msn::show(Some(if web::is_link(&one) { &one } else { &page }));
}

/// Opens the pins in the text editor.
pub fn edit_pins() {
    match pins::edit(|_| {}) {
        Ok(()) => apps::open(&pins::file().to_string_lossy()),
        Err(e) => eprintln!("can't write the pins: {e}"),
    }
}

impl Side {
    pub fn hear(&mut self, ctx: &mut Context, news: News) {
        match news {
            News::Song(s) => self.song = s,
            News::Online(o) => self.online = o,
            News::Pins(p) => self.pins = p,
            News::Note(n) => self.note = n,
            News::Headlines(h) => self.headlines = h,
            News::Mail(m) => self.mail = m,
            News::Agenda(a) => self.agenda = a,
            News::Me(p) => {
                let new = p.map(|p| p.upload(ctx));
                if let Some(old) = std::mem::replace(&mut self.me, new) {
                    ctx.remove_image(old);
                }
            }
            News::Photo(None) => self.no_photos = true,
            News::Photo(Some((path, p))) => {
                self.no_photos = false;
                let shape = p.width as f32 / p.height.max(1) as f32;
                if let Some((old, _)) = self.before.take() {
                    ctx.remove_image(old);
                }
                self.before = self.photo.take().map(|p| (p.1, p.2));
                self.photo = Some((path, p.upload(ctx), shape));
                self.photo_at = ctx.time;
            }
        }
    }

    fn hear_all(&mut self, ctx: &mut Context) -> bool {
        let news: Vec<News> = self.live.iter().flat_map(|l| l.1.try_iter()).collect();
        let any = !news.is_empty();
        news.into_iter().for_each(|n| self.hear(ctx, n));
        let found: Vec<Found> = self.found.iter().flat_map(|f| f.1.try_iter()).collect();
        let any = any || !found.is_empty();
        for f in found {
            match f {
                Found::List(apps, used) => (self.apps, self.used) = (apps, used),
                Found::Icon(id, p) => _ = self.icons.insert(id, p.upload(ctx)),
                Found::Drives(_) => {}
            }
        }
        if any {
            let new: Vec<String> = self.programs().into_iter().map(|a| a.id).filter(|id| !self.asked.contains(id)).collect();
            if let Some((to, _)) = self.found.as_ref().filter(|_| !new.is_empty()) {
                self.asked.extend(new.iter().cloned());
                apps::icons(new, to.clone(), piece::wake);
            }
        }
        any
    }

    fn order(&self, order: Order) {
        if let Some((to, _)) = &self.live {
            let _ = to.send(order);
        }
    }
}

impl App for Side {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        self.hwnd = piece::dress(ctx, window, place(), true).map_or(0, |h| h.0 as isize);
        piece::follow_wallpaper(self.hwnd);
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.art = look::art(
            ctx,
            [
                include_bytes!("../assets/side-background.png"),
                include_bytes!("../assets/side-parts.png"),
                include_bytes!("../assets/side-pause.png"),
                include_bytes!("../assets/side-paper.png"),
                LETTERS,
                CITY,
            ],
        );
        self.live = Some(live::start(piece::wake));
        let (to, found) = channel();
        apps::load(None, to.clone(), piece::wake);
        self.found = Some((to, found));
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        piece::place_if_moved(self.hwnd, place());
        let (hide, back) = (piece::received(Message::HideSide), piece::received(Message::ShowSide));
        if hide || back {
            if hide {
                piece::send(piece::MUSIC, Message::CloseMusic);
            }
            piece::blur(HWND(self.hwnd as _), false);
            (self.leaves, self.slides, self.began) = (hide, true, None);
            self.hear_all(ctx);
            return true;
        }
        if piece::received(Message::PinsChanged)
            && let Some(p) = pins::load()
        {
            self.hear(ctx, News::Pins(p));
            ctx.request_repaint();
            self.hear_all(ctx);
            return true;
        }
        self.hear_all(ctx)
    }

    fn window_event(&mut self, _: &mut Context, event: &WindowEvent) -> bool {
        // A click here takes the keyboard from nobody, so Start wouldn't notice it.
        if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
            piece::send(piece::START, Message::CloseStart);
        }
        matches!(event, WindowEvent::CloseRequested)
    }

    fn file_dropped(&mut self, _: &mut Context, path: &Path) {
        if path.is_dir() {
            pin_folder(path.into());
        }
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        match self.asks.take() {
            Some(Tile::City) => choose_city(self.hwnd),
            Some(_) => account_menu(self.hwnd),
            None => {}
        }
        let size = ctx.screen.size();
        let began = *self.began.get_or_insert(ctx.time);
        let long = if self.leaves { SLIDE / 2.0 } else { SLIDE };
        let t = if self.still { 1.0 } else { ((ctx.time - began) / long).min(1.0) as f32 };
        if t < 1.0 {
            ctx.request_repaint();
        } else if std::mem::take(&mut self.slides) {
            let h = HWND(self.hwnd as _);
            if self.leaves {
                // SAFETY: a plain call for our own window.
                let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
            } else {
                piece::blur(h, true);
            }
        }
        let out = if self.leaves { t.powi(3) } else { (1.0 - t).powi(3) };
        let r = Rect::from_min_size(vec2((size.x * out).round(), 0.0), size);
        region(ctx, "side", r, |ui| {
            if let Some([surface, ..]) = self.art {
                ui.painter().image(r, 0.0, surface, rect(0.0, 0.0, 1.0, 1.0), Color::white(look::GLASS));
            }
            self.header(ui, r.min.x);
            let contacts = self.pins.people().count();
            let programs = (self.programs().len() + self.folders().count()).min(PROGRAMS);
            let counts = [contacts, self.mail.as_ref().map_or(0, Vec::len), agenda::lines(self.agenda.as_deref().unwrap_or_default()), programs, self.headlines.len()];
            let place = |pins: &Pins, order: &[Tile]| layout(size.y, order, counts, |t| pins.hides(t.names().0));
            let mut order = arranged(&self.pins.order());
            let mut tiles = place(&self.pins, &order);
            if self.drag(ui.ctx, &mut order, &tiles) {
                tiles = place(&self.pins, &order);
            }
            let dragged = self.held.as_ref().filter(|h| h.moves).map(|h| (h.tile, h.y - h.grip));
            // The one that is dragged comes last, above all others.
            tiles.sort_by_key(|t| dragged.is_some_and(|d| d.0 == t.0));
            for (tile, top, bottom, rows) in tiles {
                let tall = bottom - top;
                let spring = self.tops.entry(tile).or_default();
                match dragged.filter(|d| d.0 == tile) {
                    Some((_, y)) => *spring = Spring::new(y.clamp(HEAD, (size.y - 40.0 - tall).max(HEAD))),
                    None if self.still => *spring = Spring::new(top),
                    None => {
                        if spring.step(top, Tuning::SMOOTH, ui.ctx.dt) {
                            ui.ctx.request_repaint();
                        }
                    }
                }
                let top = if spring.value == top || dragged.is_some_and(|d| d.0 == tile) { spring.value } else { spring.value.round() };
                let bottom = top + tall;
                let at = vec2(r.min.x, top);
                if dragged.is_some_and(|d| d.0 == tile) {
                    let b = rect(at.x + 1.0, top, WIDE - 2.0, tall - 1.0);
                    ui.painter().shadow(b.translate(vec2(0.0, 3.0)), 3.0, 9.0, Color::hex(0x00103F).alpha(0.55));
                    ui.painter().gradient(b, 3.0, Color::hex(0x6FA3EA).alpha(0.94), Color::hex(0x3D6FBE).alpha(0.94), vec2(0.0, 1.0));
                    ui.painter().stroke(b.shrink(0.5), 3.0, 1.0, Color::white(0.55));
                }
                if tile != Tile::Clock {
                    self.separator(ui, vec2(r.min.x, bottom));
                }
                match tile {
                    Tile::User => self.user(ui, at),
                    Tile::City => self.city(ui, at),
                    Tile::Contacts => self.contacts(ui, at, contacts, rows),
                    Tile::Mail => self.letters(ui, at, rows),
                    Tile::Calendar => self.calendar(ui, at, rows),
                    Tile::Slides => self.slideshow(ui, at),
                    Tile::Player => self.player(ui, at),
                    Tile::Online => self.network(ui, at),
                    Tile::Notes => self.notes(ui, at),
                    Tile::Programs => self.program_rows(ui, at, bottom),
                    Tile::News => self.news(ui, at, rows),
                    Tile::Clock => self.clock(ui, at),
                }
            }
        });
    }
}

impl Side {
    /// Takes along the tile under the pressed mouse, and says whether that changed the order.
    fn drag(&mut self, ctx: &mut Context, order: &mut Vec<Tile>, tiles: &[(Tile, f32, f32, usize)]) -> bool {
        let pointer = ctx.input.pointer.map(|p| p.y);
        if ctx.input.pressed {
            let under = |y: f32| tiles.iter().find(|t| t.0 != Tile::Clock && (t.1..t.2).contains(&y));
            self.held = pointer.and_then(|y| under(y).map(|t| Held { tile: t.0, grip: y - t.1, y, moves: false }));
        }
        let Some(h) = &mut self.held else { return false };
        h.y = pointer.unwrap_or(h.y);
        h.moves |= (h.y - ctx.input.press_origin.y).abs() > SLACK;
        let (tile, y, moves) = (h.tile, h.y - h.grip, h.moves);
        if moves {
            // So that what is under the pointer isn't clicked in the end.
            ctx.grab(Id::new("tile"));
            ctx.cursor = Cursor::Other(CursorIcon::Grabbing);
        }
        let new = if moves { moved(order, tiles, tile, y) } else { order.clone() };
        let changed = new != *order;
        let names: Vec<&str> = new.iter().map(|t| t.names().0).collect();
        if changed {
            self.pins.set_order(&names);
        }
        if !ctx.input.down {
            self.held = None;
            ctx.request_repaint();
            if moves && let Err(e) = pins::edit(|p| p.set_order(&names)) {
                eprintln!("can't write the pins: {e}");
            }
        }
        *order = new;
        changed
    }

    /// The programs with a row: Explorer, then the same as in Start.
    fn programs(&self) -> Vec<apps::App> {
        let explorer = apps::App { name: "Explorer".into(), id: "Microsoft.Windows.Explorer".into() };
        let pinned = start::favorites(&self.apps, &self.used, &self.pins).into_iter().map(|f| self.apps[f.0].clone());
        let mut all = vec![explorer];
        all.extend(pinned.filter(|a| a.id != "Microsoft.Windows.Explorer"));
        all.truncate(PROGRAMS);
        all
    }

    fn folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.pins.0.iter().filter_map(|l| if let Line::Folder(p) = l { Some(p) } else { None })
    }

    /// A part of the design, moved so that its top left corner is at `to`.
    fn part(&self, ui: &mut Ui, from: Rect, to: Vec2) {
        if let Some([_, parts, ..]) = self.art {
            look::part(&mut ui.painter(), parts, DESIGN, from, Rect::from_min_size(to, from.size()));
        }
    }

    /// The line that ends a tile at `at`, with the light above it.
    fn separator(&self, ui: &mut Ui, at: Vec2) {
        self.part(ui, rect(0.0, 413.0, WIDE, 12.0), at - vec2(0.0, 12.0));
    }

    fn text(ui: &mut Ui, text: &str, size: f32, at: Vec2) {
        Self::styled(ui, text, TextStyle::new(size), at);
    }

    fn styled(ui: &mut Ui, text: &str, style: TextStyle, at: Vec2) {
        // While it slides in, the edge of the window is nearer.
        let room = (desk::SIDE - at.x).max(0.0);
        look::faded(ui, text, style, Color::WHITE, at.x, at.y, room, &look::ON_SIDE);
    }

    fn header(&self, ui: &mut Ui, x: f32) {
        for (label, b) in [("Options", rect(x + 28.0, 2.0, 60.0, 19.0)), ("Hide the sidebar", rect(x + 89.0, 2.0, 17.0, 19.0))] {
            let r = look::press(ui, Id::new(("head", label)), label, b);
            look::glow(&mut ui.painter(), b, r.hovered as u8 as f32);
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked && label == "Options" {
                open_tiles();
            } else if r.clicked {
                piece::send(piece::BAR, Message::ToggleSide);
            }
        }
        look::faded(ui, "Options", TextStyle::new(11.0), Color::hex(0xD7EBFF).alpha(0.9), x + 34.0, 12.0, 60.0, &look::ON_SIDE);
        self.part(ui, rect(0.0, 0.0, WIDE, HEAD), vec2(x, 0.0));
    }

    /// A row at `at`, with a picture that `draw` puts into the place it gets.
    fn row(ui: &mut Ui, at: Vec2, id: Id, label: &str, name: &str, draw: impl FnOnce(&mut rust_glass::Painter, Rect)) -> bool {
        let b = Rect::from_min_size(at + vec2(3.0, 0.5), vec2(desk::SIDE - 5.0, ROW - 1.0));
        let res = look::press(ui, id, label, b);
        let level = ui.ctx.animate(id.with("level"), res.hovered as u8 as f32, Tuning::SNAP);
        look::glow(&mut ui.painter(), b, level);
        ui.focus_ring(id, b, 3.0);
        draw(&mut ui.painter(), Rect::from_min_size(at + vec2(PAD, 3.0), vec2(16.0, 16.0)));
        Self::text(ui, name, 11.0, at + vec2(TEXT, 11.0));
        res.clicked
    }

    fn user(&mut self, ui: &mut Ui, at: Vec2) {
        let me = self.me;
        let clicked = Self::row(ui, at + vec2(0.0, 2.0), Id::new("me"), &format!("{}, my account", self.name), &self.name, |p, b| match me {
            Some(i) => {
                p.shadow(b.translate(vec2(0.0, 1.0)), 0.0, 3.0, Color::hex(0x00103F).alpha(0.6));
                p.image(b, 0.0, i, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            None => look::buddy(p, b),
        });
        if clicked {
            self.asks = Some(Tile::User);
            ui.ctx.request_repaint();
        }
    }

    fn city(&mut self, ui: &mut Ui, at: Vec2) {
        let (name, its) = self.pins.city();
        if self.zone.0 != its {
            self.zone = (its.clone(), zone(&its));
        }
        let time = time_in(self.zone.1.as_ref());
        let b = Rect::from_min_size(at + vec2(1.0, 0.0), vec2(WIDE - 2.0, 43.0));
        let r = look::press(ui, Id::new("city"), &format!("{name}, {time}. Choose another city"), b);
        let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
        if let Some([.., sky]) = self.art {
            ui.painter().image(Rect::from_min_size(at + vec2(1.0, 7.0), CITY_SIZE), 0.0, sky, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        look::glow(&mut ui.painter(), b, 0.7 * level);
        ui.focus_ring(r.id, b, 3.0);
        Self::text(ui, &name, 11.0, at + vec2(PAD, 11.0));
        Self::text(ui, &time, 10.5, at + vec2(PAD + 1.0, 29.0));
        ui.ctx.request_repaint_after(Duration::from_secs(now().4));
        if r.clicked {
            self.asks = Some(Tile::City);
            ui.ctx.request_repaint();
        }
    }

    fn contacts(&self, ui: &mut Ui, at: Vec2, count: usize, rows: usize) {
        Self::text(ui, "Contacts", 11.0, at + vec2(PAD, 11.0));
        let mut y = at.y + ROW;
        if count == 0 && Self::row(ui, vec2(at.x, y), Id::new("nobody"), "Add a contact", "Add\u{2026}", look::buddy) {
            show_contacts();
        }
        // The last row stands for those without one.
        let shown = if count > rows { rows - 1 } else { count };
        for (i, Person { name, .. }) in self.pins.people().take(shown).enumerate() {
            if Self::row(ui, vec2(at.x, y), Id::new(("person", i)), name, name, look::buddy) {
                // SAFETY: a plain call. The click was here, so this process may let another one come to the front.
                let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                let top = (place().top + (y * desk::scale()) as i32).clamp(1, 0xFFFF);
                piece::send_with(piece::MUSIC, Message::ToggleCard, ((i.min(0x7FFF) as i32) << 16 | top) as isize);
            }
            y += ROW;
        }
        if count > shown {
            let more = format!("{} more\u{2026}", count - shown);
            if Self::row(ui, vec2(at.x, y), Id::new("more"), &more, &more, |_, _| {}) {
                show_contacts();
            }
        }
    }

    fn letters(&mut self, ui: &mut Ui, at: Vec2, rows: usize) {
        Self::text(ui, "Mail", 11.0, at + vec2(PAD, 11.0));
        let art = self.art.map(|a| a[4]);
        let icon = |n: f32| {
            move |p: &mut rust_glass::Painter, b: Rect| {
                if let Some(a) = art {
                    look::part(p, a, LETTERS_SIZE, rect(n * 24.0, 0.0, 22.0, 22.0), b.expand(3.0));
                }
            }
        };
        let at = at + vec2(0.0, ROW);
        let letters = self.mail.as_deref().unwrap_or_default();
        if letters.is_empty() {
            let name = if self.mail.is_some() { "No new mail" } else { "Open mail" };
            if Self::row(ui, at, Id::new("mail"), "Open your mail", name, icon(2.0)) {
                Self::open_mail(None);
            }
        }
        let mut clicked = None;
        for (i, l) in letters.iter().take(rows).enumerate() {
            let at = at + vec2(0.0, i as f32 * ROW);
            let new = l.new && !self.seen.contains(&l.id);
            let label = format!("{}{} from {}", if new { "New: " } else { "" }, l.subject, l.from);
            if Self::row(ui, at, Id::new(("letter", l.id)), &label, "", icon(if new { 0.0 } else { 1.0 })) {
                clicked = Some(l.id);
            }
            let weight = if new { Weight::Bold } else { Weight::Regular };
            Self::styled(ui, &l.subject, TextStyle::new(11.0).weight(weight), at + vec2(TEXT, 11.0));
        }
        if let Some(id) = clicked {
            self.seen.insert(id);
            Self::open_mail(Some(id));
        }
    }

    fn calendar(&self, ui: &mut Ui, at: Vec2, rows: usize) {
        Self::text(ui, "Calendar", 11.0, at + vec2(PAD, 11.0));
        let (hour, minute, .., left) = now();
        ui.ctx.request_repaint_after(Duration::from_secs(left));
        let minute = (hour * 60.0 + minute) as u64;
        let (due, more) = agenda::fitting(self.agenda.as_deref().unwrap_or_default(), rows, minute);
        let mut y = at.y + 22.5;
        let mut line = |ui: &mut Ui, id: Id, label: &str, time: &str, name: &str, over: f32| {
            let b = rect(at.x + 7.0, y, WIDE - 9.0, LINE - 1.0);
            y += LINE;
            let r = look::press(ui, id, label, b);
            look::glow(&mut ui.painter(), b, r.hovered as u8 as f32);
            ui.focus_ring(r.id, b, 3.0);
            let (x, ink) = (b.min.x + 4.0, Color::white(over));
            let style = TextStyle::new(10.0);
            let wide = if time.is_empty() { 0.0 } else { ui.layout_text(time, &style.clone().weight(Weight::Semibold)).size.x + 4.0 };
            look::faded(ui, time, style.clone().weight(Weight::Semibold), Color::hex(0xCFE4FF).alpha(over), x, b.center().y, wide, &look::ON_SIDE);
            look::faded(ui, name, style, ink, x + wide, b.center().y, (desk::SIDE - x - wide).max(0.0), &look::ON_SIDE);
            (r.clicked, b)
        };
        if due.is_empty() {
            let name = if self.agenda.is_some() { "No appointments" } else { "Can't be read" };
            if line(ui, Id::new("calendar"), "Open the calendar", "", name, 1.0).0 {
                show_calendar("");
            }
        }
        let mut day = None;
        for d in &due {
            if day.replace(d.tomorrow) != Some(d.tomorrow) {
                let name = if d.tomorrow { "Tomorrow" } else { "Today" };
                if line(ui, Id::new(name), "Open the calendar", name, "", 1.0).0 {
                    show_calendar("");
                }
            }
            let (time, over) = (d.starts().unwrap_or_default(), if d.is_over(minute) { 0.55 } else { 1.0 });
            let (clicked, b) = line(ui, Id::new(("due", &d.id)), &format!("{} {time} {}", if d.tomorrow { "Tomorrow" } else { "Today" }, d.title), &time, &d.title, over);
            if d.is_now(minute) {
                // The mark of the demo.
                let mut p = ui.painter();
                for i in 0..4 {
                    let i = i as f32;
                    p.fill(Rect::from_center_size(vec2(b.min.x - 3.0 + i, b.center().y), vec2(1.1, 8.0 - 2.0 * i)), 0.0, Color::hex(0xFFB030));
                }
            }
            if clicked {
                show_calendar(&d.id);
            }
        }
        if more > 0 && line(ui, Id::new("more due"), "Open the calendar", "", &format!("{more} more\u{2026}"), 1.0).0 {
            show_calendar("");
        }
    }

    /// The page "my Mail" with this letter, or the mail program if the user hasn't signed in to that page.
    fn open_mail(letter: Option<u32>) {
        if post::account().is_none() {
            return mail::open();
        }
        let what = letter.map_or(files::MAIL.into(), |l| format!("{}:{l}", files::MAIL));
        files::show(Some(std::path::Path::new(&what)));
    }

    /// The list of music comes out next to this tile, or goes back.
    fn music(top: f32) {
        // SAFETY: a plain call. The click was here, so this process may let another one come to the front.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        piece::send_with(piece::MUSIC, Message::ToggleMusic, (place().top + (top * desk::scale()) as i32).max(1) as isize);
    }

    fn slideshow(&mut self, ui: &mut Ui, at: Vec2) {
        Self::text(ui, "Slide Show", 11.0, at + vec2(PAD, 11.0));
        let r = Rect::from_min_size(at + vec2(0.0, ROW), vec2(desk::SIDE, 77.0));
        let Some((path, image, shape)) = self.photo.clone() else {
            Self::text(ui, if self.no_photos { "No photos" } else { "Looking\u{2026}" }, 10.0, vec2(at.x + PAD, r.center().y));
            return;
        };
        // The part of a photo that fills the tile.
        let part = |shape: f32| {
            let want = r.width() / r.height();
            let size = if shape > want { vec2(want / shape, 1.0) } else { vec2(1.0, shape / want) };
            Rect::from_center_size(vec2(0.5, 0.5), size)
        };
        let t = if self.still { 1.0 } else { ((ui.ctx.time - self.photo_at) / FADE).clamp(0.0, 1.0) as f32 };
        if t < 1.0 {
            ui.ctx.request_repaint();
            if let Some((old, shape)) = self.before {
                ui.painter().image(r, 0.0, old, part(shape), Color::WHITE);
            }
        }
        ui.painter().image(r, 0.0, image, part(shape), Color::white(t));
        ui.painter().gradient(Rect { max: vec2(r.min.x + 5.0, r.max.y), ..r }, 0.0, Color::white(0.45), Color::white(0.0), vec2(1.0, 0.0));
        if look::press(ui, Id::new("photo"), "Open photo", r).clicked {
            apps::open(&path.to_string_lossy());
        }
    }

    fn player(&self, ui: &mut Ui, at: Vec2) {
        let whole = rect(at.x + 2.0, at.y + 1.0, WIDE - 4.0, 60.0);
        let r = look::press(ui, Id::new("music"), "Show my Music", whole);
        let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
        look::glow(&mut ui.painter(), whole, 0.7 * level);
        ui.focus_ring(r.id, whole, 3.0);
        if r.clicked {
            Self::music(at.y);
        }
        let title = self.song.as_ref().map_or("No music", |s| &s.title);
        Self::text(ui, title, 11.0, at + vec2(PAD, 11.0));
        let y = at.y + 39.5;
        self.part(ui, rect(0.0, 548.0, WIDE, 34.0), at + vec2(0.0, 22.0));
        let plays = self.song.as_ref().is_some_and(|s| s.plays);
        if plays && let Some([_, _, button, ..]) = self.art {
            ui.painter().image(rect(at.x + 2.0, at.y + 22.0, 36.0, 36.0), 0.0, button, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            for x in [16.5, 23.5] {
                ui.painter().fill(Rect::from_center_size(vec2(at.x + x, y), vec2(4.0, 11.0)), 0.5, Color::hex(0xF0F0F0));
            }
        }
        for (label, x, size, order) in [
            (if plays { "Pause" } else { "Play" }, 20.0, 24.0, Order::PlayOrPause),
            ("Stop", 46.5, 15.0, Order::Stop),
            ("Previous", 68.5, 15.0, Order::Back),
            ("Next", 88.5, 15.0, Order::Forward),
        ] {
            let b = Rect::from_center_size(vec2(at.x + x, y), vec2(size, size));
            let res = look::press(ui, Id::new(("player", order as u32)), label, b);
            let over = if res.held { Color::black(0.2) } else { Color::white(0.25 * res.hovered as u8 as f32) };
            ui.painter().fill(b, Corner::Capsule, over);
            ui.focus_ring(res.id, b, size / 2.0);
            if res.clicked && self.song.is_some() {
                self.order(order);
            } else if res.clicked && size > 20.0 {
                Self::music(at.y);
            }
        }
    }

    fn network(&self, ui: &mut Ui, at: Vec2) {
        let name = match &self.online {
            Some(n) if !n.is_empty() => n,
            Some(_) => "Online",
            None => "Go Online",
        };
        let label = if self.online.is_some() { format!("Online: {name}") } else { name.into() };
        if Self::row(ui, at + vec2(0.0, 2.0), Id::new("network"), &label, name, |_, _| {}) {
            apps::open("ms-settings:network");
        }
        self.part(ui, rect(5.0, 593.0, 20.0, 20.0), at + vec2(5.0, 3.0));
    }

    fn notes(&self, ui: &mut Ui, at: Vec2) {
        Self::text(ui, "Sticky Notes", 11.0, at + vec2(PAD, 11.0));
        let paper = Rect::from_min_size(at + vec2(10.0, 29.0), vec2(88.0, 80.0));
        if self.note.is_empty() {
            self.part(ui, rect(5.0, 643.0, 98.0, 88.0), at + vec2(5.0, 25.0));
        } else if let Some([_, _, _, empty, ..]) = self.art {
            ui.painter().image(rect(at.x, at.y + 20.0, WIDE, 96.0), 0.0, empty, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            let (first, rest) = self.note.split_once('\n').unwrap_or((&self.note, ""));
            let title = look::fit(ui, first.trim(), &TextStyle::new(9.5), 80.0);
            let body = ui.layout_text(rest.trim(), &TextStyle::new(9.0).wrap(80.0));
            let before = std::mem::replace(&mut ui.clip, paper);
            let mut p = ui.painter();
            p.text(vec2(paper.min.x + 4.0, paper.min.y + 8.0 - title.size.y * 0.5), &title, Color::BLACK);
            p.text(paper.min + vec2(4.0, 19.0), &body, Color::black(0.85));
            drop(p);
            ui.clip = before;
        }
        let res = look::press(ui, Id::new("note"), "Edit the note", paper);
        ui.focus_ring(res.id, paper, 0.0);
        if res.clicked {
            edit_note();
        }
    }

    fn program_rows(&self, ui: &mut Ui, at: Vec2, bottom: f32) {
        // The box behind the last rows.
        self.part(ui, rect(20.0, 830.0, 87.0, 86.0), vec2(at.x + 20.0, bottom - 88.0));
        Self::text(ui, "Pinned Programs", 11.0, at + vec2(PAD, 11.0));
        let mut y = at.y + ROW;
        let folders: Vec<&PathBuf> = self.folders().take(PROGRAMS - 1).collect();
        for app in self.programs().iter().take(PROGRAMS - folders.len()) {
            let icon = self.icons.get(&app.id).copied();
            let clicked = Self::row(ui, vec2(at.x, y), Id::new(("app", &app.id)), &app.name, &app.name, |p, at| {
                if let Some(i) = icon {
                    p.image(at, 0.0, i, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                }
            });
            if clicked {
                apps::start(app);
            }
            y += ROW;
        }
        for (i, path) in folders.into_iter().enumerate() {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            if Self::row(ui, vec2(at.x, y), Id::new(("folder", i)), &name, &name, look::folder) {
                files::open(&path.to_string_lossy());
            }
            y += ROW;
        }
    }

    fn news(&self, ui: &mut Ui, at: Vec2, rows: usize) {
        Self::text(ui, "News Headlines", 11.0, at + vec2(PAD, 11.0));
        if self.headlines.is_empty() {
            Self::text(ui, "No news yet", 10.0, at + vec2(11.0, 31.0));
        }
        for (i, (title, link)) in self.headlines.iter().take(rows).enumerate() {
            let b = Rect::from_min_size(at + vec2(7.0, 22.5 + i as f32 * LINE), vec2(desk::SIDE - 9.0, LINE - 1.0));
            let res = look::press(ui, Id::new(("news", i)), title, b);
            look::glow(&mut ui.painter(), b, res.hovered as u8 as f32);
            ui.focus_ring(res.id, b, 3.0);
            Self::text(ui, title, 10.0, vec2(at.x + 11.0, b.center().y));
            if res.clicked {
                apps::open(link);
            }
        }
    }

    fn clock(&self, ui: &mut Ui, at: Vec2) {
        let (hour, minute, time, date, left) = now();
        ui.ctx.request_repaint_after(Duration::from_secs(left));
        self.part(ui, rect(4.0, 1020.0, 36.0, 38.0), at + vec2(4.0, 2.0));
        let c = at + vec2(21.5, 19.5);
        for (turns, length, width) in [((hour + minute / 60.0) / 12.0, 5.0, 1.2), (minute / 60.0, 8.0, 0.8)] {
            let a = turns * std::f32::consts::TAU;
            ui.painter().line(c, c + vec2(a.sin(), -a.cos()) * length, width, Color::BLACK);
        }
        Self::text(ui, &time, 10.5, at + vec2(42.0, 12.5));
        Self::text(ui, &date, 10.5, at + vec2(42.0, 25.5));
    }
}
