//! The file window, after the user's designs "Plex Window" and "my Music Window" in Figma. What those don't show, such
//! as the page "my Stuff", is after the concept of 2002. Each window has a process of its own.

mod albums;
pub mod documents;
mod edits;
pub mod favorites;
pub mod mail;
pub mod moves;
pub mod import;
pub mod msn;
pub mod music;
pub mod alike;
pub mod panel;
pub mod people;
pub mod pictures;
pub mod programs;
pub mod rolls;
pub mod search;
pub mod site;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

use rust_glass::context::{Order, Waker};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::winit::event::{ElementState, MouseButton, WindowEvent};
use rust_glass::winit::keyboard::Key as WinKey;
use rust_glass::winit::window::Window as Host;
use rust_glass::{WindowIcon, accessibility::Role};
use windows::Win32::Foundation::HWND;
use windows::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SetWindowTextW};
use windows::core::{HSTRING, PCWSTR};

use self::moves::Part;
use crate::look::ON_WINDOW;
use crate::menus::{self, Row};
use crate::pins;
use crate::shelf::{self, By, Entry, Filter, Group, Kind, When};
use crate::shell::{self, Drive, Job, Small, Sort};
use crate::window::{self, FAR, LIGHT};
use crate::{apps, desk, live, look, online, picture, piece, post, properties, side, songs, write};

/// The sizes of the designs that the pictures were cut from: the frame and the parts, the list, and the 2002 originals.
pub const DESIGN: Vec2 = vec2(910.0, 661.0);
pub const LIST: Vec2 = vec2(867.0, 732.0);
pub const OLD: Vec2 = vec2(512.0, 384.0);
pub const PARTS: &[u8] = include_bytes!("../assets/files-parts.png");
pub const FRAME: &[u8] = include_bytes!("../assets/files-frame.png");
pub const LISTS: &[u8] = include_bytes!("../assets/files-list.png");
pub const OLDS: &[u8] = include_bytes!("../assets/files-2002.png");
const PROGRAMS_ART: &[u8] = include_bytes!("../assets/files-programs.png");
pub const PICTURES_ART: &[u8] = include_bytes!("../assets/files-pictures.png");

const DEEP: Color = Color::hex(0x13529D);
const GREY: Color = Color::hex(0x666666);
const NAME: Color = Color::hex(0x225D91);
/// Where the page starts below the bars of the window.
pub const TOP: f32 = 144.0;
/// The sizes that the pictures in the list can have.
const SIZES: (f32, f32) = (32.0, 160.0);

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    /// The page "my Stuff".
    Stuff,
    /// The page "my Documents".
    Documents,
    /// The page "my Pictures & Videos".
    Pictures,
    /// The pictures of one folder, on the same page.
    Shots(PathBuf),
    /// The page "my Albums", or one of them.
    Albums(Option<String>),
    /// The page "my Music".
    Music,
    /// Music that sounds like a song or album of it.
    Soundslike,
    /// The page "my Mail".
    Mail,
    /// The page "my Contacts".
    Contacts,
    /// The page "Search".
    Search,
    /// The page "my Programs", or one of its categories.
    Programs(Option<usize>),
    /// The page "my Control Panel".
    Panel,
    /// A page of the web, with the number of the visit.
    Web(u64),
    Folder(PathBuf),
    /// A search in a folder, or in all places of the user.
    Find(Option<PathBuf>, Filter),
}

#[derive(Clone, Debug)]
enum Act {
    Go(Place),
    /// Goes there and looks for this.
    GoWith(Place, String),
    /// A website, or a page of the settings of Windows.
    Start(String),
    Back,
    Forward,
    Up,
    Refresh,
    /// Stops loading a page of the web.
    Stop,
    /// Opens this page of the web here.
    Web(String),
    /// Opens what is chosen.
    Open,
    NewFolder,
    NewDocument,
    /// Writes a letter with what is chosen.
    Send,
    Rename,
    /// Something from the menu of Windows, with what is chosen.
    Verb(&'static str),
    Paste,
    Undo,
    /// Copies or moves what is chosen to a folder that the user picks.
    To { copy: bool },
    All,
    GroupBy(By),
    SortBy(By),
    Details(bool),
    Tasks,
    Folders,
    Preview,
    Search,
    Address,
    NewWindow,
    /// Asks for a new favorite.
    Favorite,
    Fav(favorites::Do),
    Filter(Filter),
    Menu(Vec2, Vec<Item>),
    Explorer,
    /// Turns on and off that folders of other programs open here.
    Catch,
    Login,
    /// Fills the screen with pictures, one after the other if it plays.
    Show { plays: bool },
    Print,
    /// The month that the calendar shows.
    Month(u16, u16),
    /// Whether pictures are grouped by the month, and how they are sorted.
    Arrange(rolls::Span, By),
    /// Something with albums and single pictures.
    Pics(albums::Do),
    /// Something on the page "my Music".
    Music(music::Do),
    Alike(alike::Do),
    /// Something on the page "my Mail".
    Mail(mail::Do),
    /// Something on the page "my Contacts".
    People(people::Do),
    /// Something on the page "my Programs".
    Programs(programs::Do),
    Close,
}

#[derive(Clone, Debug)]
struct Item {
    text: String,
    /// `None` is a line between two parts of the menu, or something that can't be done now.
    act: Option<Act>,
    on: bool,
}

fn item(text: &str, act: Act) -> Item {
    Item { text: text.into(), act: Some(act), on: false }
}

/// Shown, but only to be clicked with `can`.
fn maybe(text: &str, can: bool, act: Act) -> Item {
    Item { text: text.into(), act: can.then_some(act), on: false }
}

fn split() -> Item {
    Item { text: String::new(), act: None, on: false }
}

struct Menu {
    at: Vec2,
    items: Vec<Item>,
    scroll: f32,
    /// It opened in this frame, whose click must not close it.
    new: bool,
    since: f64,
}

/// What other threads send, with the number of the visit it is for.
enum News {
    Listed(u64, Result<Vec<Entry>, String>),
    Found(u64, Vec<Entry>),
    Done(u64),
    Drives(u64, Vec<Drive>),
    /// Files that were opened last.
    Recent(Vec<Entry>),
    Apps(Vec<apps::Program>),
    /// The items of the control panel.
    Panel(Vec<apps::App>),
    Made(PathBuf),
    /// What a photo or video says about itself.
    Facts(PathBuf, (bool, Vec<(&'static str, String)>)),
    /// What an app plays.
    Playing(Option<live::Now>),
    /// For the first page of MSN, as it reads them.
    Stories(String),
    /// The turned cover for the banner of the music, with what it is of.
    Online(online::Who, Result<Vec<(Entry, songs::Info)>, String>),
    Cover(String, Option<picture::Picture>),
    Heard(PathBuf, u64, Option<crate::sounds::Sound>),
    Tile(String, Option<picture::Picture>),
    /// The folder that stands above the albums, with what it was made for.
    Stands(u64, Option<picture::Picture>),
    /// Players for music, with what starts them.
    Programs(Vec<(String, String)>),
    /// The same for documents.
    Writers(Vec<(String, String)>),
    /// A photo for the window that edits it, and the file that it became.
    Photo(PathBuf, Result<picture::Picture, String>),
    Edited(PathBuf, Result<PathBuf, String>),
    /// From a camera.
    Import(Arc<std::sync::atomic::AtomicBool>, import::Tell),
    /// From Gmail.
    Post(crate::post::Tell),
}

#[derive(Default)]
pub struct Shown {
    image: Option<(ImageId, Vec2)>,
    /// It shows what is in the file, not just its kind.
    real: bool,
    asked: i32,
    /// When the first picture came.
    since: f64,
    /// The frame that drew it last.
    seen: u64,
    changed: u64,
}

/// Asks for a picture of a file of at least this size, unless that has been done.
fn ask(from: &mut HashMap<PathBuf, Shown>, wanted: &shell::Wanted, path: &Path, changed: u64, want: i32, frame: u64) {
    let shown = from.entry(path.to_path_buf()).or_default();
    shown.seen = frame;
    shown.changed = changed;
    if shown.asked < want {
        shown.asked = want;
        wanted.0.lock().unwrap().push((path.to_path_buf(), want));
        wanted.1.notify_one();
    }
}

/// Shows the pictures that have been made.
fn receive(ctx: &mut Context, news: &mpsc::Receiver<Small>, to: &mut HashMap<PathBuf, Shown>) {
    while let Ok(s) = news.try_recv() {
        let Some((p, real)) = s.picture else { continue };
        let size = vec2(p.width as f32, p.height as f32);
        let image = p.upload(ctx);
        let shown = to.entry(s.path).or_default();
        // A larger one may have come first.
        if shown.asked > s.size && shown.image.is_some() {
            ctx.remove_image(image);
            continue;
        }
        shown.real = real;
        if shown.image.is_none() {
            shown.since = ctx.time;
        }
        if let Some((old, _)) = shown.image.replace((image, size)) {
            ctx.remove_image(old);
        }
    }
}

pub struct Files {
    pub place: Place,
    /// It is MSN Explorer, and shows only the web.
    pub msn: bool,
    msn_art: Option<ImageId>,
    back: Vec<(Place, f32)>,
    forward: Vec<(Place, f32)>,
    /// The scroll position to return to when the files are there.
    return_to: Option<f32>,
    entries: Vec<Entry>,
    groups: Vec<Group>,
    drives: Vec<Drive>,
    /// Folders with a name of their own.
    pub places: Vec<(PathBuf, &'static str)>,
    error: Option<String>,
    pub busy: bool,

    pub group: By,
    pub sort: By,
    pub details: bool,
    pub size: f32,
    pub filter: Filter,
    /// Groups that are folded up.
    closed: HashSet<String>,
    /// Headings of the left column whose part is folded away.
    pub folds: HashSet<(&'static str, &'static str)>,
    pub chosen: BTreeSet<PathBuf>,
    /// Where a selection with Shift starts, and the file that the arrow keys move from.
    from: Option<PathBuf>,
    last: Option<PathBuf>,
    /// A selection with a frame that is being drawn, and what was chosen before.
    lasso: Option<BTreeSet<PathBuf>>,
    typed: (String, f64),
    follow: bool,

    pub tasks: bool,
    pub folders: bool,
    pub preview: bool,
    scroll: f32,
    scroll_left: f32,
    search: String,
    stuff_search: String,
    address: Option<String>,
    renames: Option<(PathBuf, String)>,
    /// A new folder that gets its name as soon as it is in the list.
    made: Option<PathBuf>,
    /// Counts the fields that opened, for each is a new one.
    fields: u64,
    /// The field that gets the keyboard in the next frame.
    focus: Option<&'static str>,
    /// Whether a field had the keyboard in the last frame, and in this one.
    typing: bool,
    typing_now: bool,
    /// The field that had the keyboard in the last frame.
    field_before: Option<Id>,
    menu: Option<Menu>,
    /// The menu that fades out: its place, its rows, the one that was lit, how far it was scrolled, and since when.
    old_menu: Option<(Rect, Vec<Row>, Option<usize>, f32, f64)>,
    /// The menu of Windows opens in the next frame, so that this one still shows what is chosen.
    popup: Option<(i32, i32)>,
    /// The menu waits until the right button is up, for letting go would close it again.
    right_down: bool,
    paste: bool,
    dropped: Vec<PathBuf>,
    pushed: Vec<Act>,

    /// The frame, the parts, the list, the originals, the parts that all windows share, the player of the sidebar,
    /// the banner of the music, the icons of the mail, the banner of the documents, the page for searches, and the
    /// parts of the programs and the control panel, and of the pictures and albums.
    art: Option<[ImageId; 14]>,
    /// For menus.
    paper: Option<ImageId>,
    pub docs: documents::Documents,
    pub pics: pictures::Pictures,
    pub tunes: music::Music,
    pub post: mail::Mail,
    pub people: people::People,
    pub favs: favorites::Favorites,
    pub finds: search::Search,
    sites: site::Sites,
    pub progs: programs::Programs,
    pub panel: Vec<apps::App>,
    images: HashMap<PathBuf, Shown>,
    types: HashMap<String, String>,
    wanted: shell::Wanted,
    small: (mpsc::Sender<Small>, mpsc::Receiver<Small>),
    news: (mpsc::Sender<News>, mpsc::Receiver<News>),
    waker: Option<Waker>,
    visit: Arc<AtomicU64>,
    /// The place on the page, and when it came there.
    came: Option<(Place, f64)>,
    pub moves: moves::Moves,
    /// The user has turned off animations.
    pub still: bool,
    frame: u64,
    /// What this window did, for Undo.
    past: shell::Past,
    hwnd: isize,
}

/// What the program is told instead of a folder, for the page "my Mail".
pub const MAIL: &str = "mail";
/// For the page "my Contacts", also with the place of someone in the file.
pub const CONTACTS: &str = "contacts";
pub const PROGRAMS: &str = "programs";
pub const PANEL: &str = "control panel";

/// Opens a file window at this folder.
pub fn show(folder: Option<&Path>) {
    let _ = show_with(folder, None);
}

/// With a file in it that is chosen.
pub fn show_with(folder: Option<&Path>, chosen: Option<&Path>) -> Option<std::process::Child> {
    start(&["files".into()].into_iter().chain(folder.map(Into::into)).chain(chosen.map(Into::into)).collect::<Vec<_>>())
}

/// Starts a window of this program.
pub fn start(with: &[std::ffi::OsString]) -> Option<std::process::Child> {
    let started = std::env::current_exe().and_then(|exe| {
        // SAFETY: a plain call. The click was here, so this process may let another one come to the front.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        std::process::Command::new(exe).args(with).spawn()
    });
    started.inspect_err(|e| eprintln!("can't open the window: {e}")).ok()
}

/// Opens a folder in a file window, and everything else as Windows does.
pub fn open(what: &str) {
    if [PROGRAMS, PANEL].contains(&what) {
        return show(Some(Path::new(what)));
    }
    let folder = (what.starts_with("shell:") || Path::new(what).is_absolute()).then(|| shell::folder(what)).flatten();
    match folder {
        Some(f) => show(Some(&f)),
        None => apps::open(what),
    }
}

/// MSN Explorer at this page.
pub fn run_msn(url: &str) -> Result<(), String> {
    // SAFETY: as below.
    let _ = unsafe { OleInitialize(None) };
    if url != msn::HOME && !crate::web::is_link(url) {
        return Err("not an address of the web".into());
    }
    let icon = picture::from_png(msn::ICON).ok().map(|p| WindowIcon { width: p.width, height: p.height, rgba: p.rgba });
    let mut files = Files::new(Place::Stuff);
    files.msn = true;
    files.starts_with(url);
    rust_glass::run(Options { title: "msn.com".into(), size: (msn::SIZE.x, msn::SIZE.y), min_size: (msn::SIZE.x, 400.0), icon, ..piece::options("") }, files)
}

pub fn run(folder: Option<PathBuf>, chosen: Option<PathBuf>) -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { OleInitialize(None) };
    let icon = picture::from_png(PARTS).ok().map(|p| {
        // The folder of the toolbar.
        let row = |y: usize| &p.rgba[(y * p.width as usize + 634) * 4..][..40 * 4];
        WindowIcon { width: 40, height: 40, rgba: (240..280).flat_map(row).copied().collect() }
    });
    // From the sidebar, with the number of the letter that was clicked.
    let letter = folder.as_ref().and_then(|f| f.to_str()?.strip_prefix(MAIL).map(|n| n.trim_start_matches(':').parse().ok()));
    let person = folder.as_ref().and_then(|f| f.to_str()?.strip_prefix(CONTACTS).map(|n| n.trim_start_matches(':').parse().ok()));
    let web = folder.as_ref().and_then(|f| f.to_str()).filter(|f| *f == site::WEB || crate::web::is_link(f)).map(str::to_string);
    let mut files = Files::new(match folder {
        _ if letter.is_some() => Place::Mail,
        _ if person.is_some() => Place::Contacts,
        Some(f) if f.as_os_str() == PROGRAMS => Place::Programs(None),
        Some(f) if f.as_os_str() == PANEL => Place::Panel,
        Some(_) if web.is_some() => Place::Stuff,
        // The pages of the user's folders don't show every file.
        Some(f) if chosen.is_some() => Place::Folder(f),
        Some(f) if Some(&f) == shell::known(&FOLDERID_Documents).as_ref() => Place::Documents,
        Some(f) if Some(&f) == shell::known(&FOLDERID_Pictures).as_ref() => Place::Pictures,
        Some(f) if Some(&f) == shell::known(&FOLDERID_Music).as_ref() => Place::Music,
        Some(f) => Place::Folder(f.to_string_lossy().replace('/', "\\").into()),
        None => Place::Stuff,
    });
    files.pics.goto = chosen;
    if let Some(url) = web {
        files.starts_with(&url);
    }
    files.post.goto = letter.flatten();
    files.people.goto = person.flatten();
    let options = Options { title: files.title(), size: (DESIGN.x, 735.0), min_size: (560.0, 380.0), icon, ..piece::options("") };
    let result = rust_glass::run(options, files);
    // What is being written comes to its end, and nothing new begins.
    std::mem::forget(shell::WRITES.lock());
    result
}

/// Where a folder of the user is shown.
fn place_of(name: &str, folder: &Path) -> Place {
    match name {
        "my Documents" => Place::Documents,
        "my Pictures" => Place::Pictures,
        "my Music" => Place::Music,
        _ => Place::Folder(folder.into()),
    }
}

/// The date and time in the way the user set up Windows.
pub fn when(time: u64) -> String {
    let t = shelf::date(time);
    let mut d = [0u16; 64];
    // SAFETY: a plain call that writes into the buffer. The length includes a zero at the end.
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&t), PCWSTR::null(), Some(&mut d), PCWSTR::null()) };
    format!("{} {}", String::from_utf16_lossy(&d[..(n - 1).max(0) as usize]), clock(time))
}

pub fn clock(time: u64) -> String {
    let mut c = [0u16; 64];
    // SAFETY: as above.
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&shelf::date(time)), PCWSTR::null(), Some(&mut c)) };
    String::from_utf16_lossy(&c[..(n - 1).max(0) as usize])
}

/// Light and deep words, as in the headings of the design. Returns the width.
pub fn two(ui: &mut Ui, light: &str, deep: &str, size: f32, x: f32, y: f32) -> f32 {
    let w = look::line(ui, light, size, Weight::Regular, LIGHT, x, y);
    w + look::line(ui, deep, size, Weight::Medium, DEEP, x + w, y)
}

/// Words that do something when they are clicked.
fn link(ui: &mut Ui, id: Id, light: &str, deep: &str, x: f32, y: f32, on: bool) -> (bool, f32) {
    let style = |w| TextStyle::new(10.8).weight(w);
    let (a, b) = (ui.layout_text(light, &style(Weight::Regular)), ui.layout_text(deep, &style(if on { Weight::Bold } else { Weight::Medium })));
    let wide = a.size.x + b.size.x;
    let r = look::press(ui, id, &format!("{light}{deep}"), rect(x, y - 8.0, wide, 16.0));
    let top = (y - a.size.y.max(b.size.y) * 0.5).round();
    ui.painter().text(vec2(x, top), &a, LIGHT);
    ui.painter().text(vec2(x + a.size.x, top), &b, DEEP);
    if r.hovered || on {
        ui.painter().fill(rect(x, y + 7.0, wide, 1.0), 0.0, DEEP.alpha(0.5));
    }
    ui.focus_ring(r.id, r.rect, 2.0);
    (r.clicked, wide)
}

impl Files {
    pub fn new(place: Place) -> Self {
        let places = [
            (FOLDERID_Documents, "my Documents"),
            (FOLDERID_Pictures, "my Pictures"),
            (FOLDERID_Music, "my Music"),
            (FOLDERID_Videos, "my Videos"),
            (FOLDERID_Downloads, "my Downloads"),
            (FOLDERID_Desktop, "my Desktop"),
            (FOLDERID_Profile, "my Files"),
        ];
        Files {
            place,
            msn: false,
            msn_art: None,
            back: Vec::new(),
            forward: Vec::new(),
            return_to: None,
            entries: Vec::new(),
            groups: Vec::new(),
            drives: Vec::new(),
            places: places.into_iter().filter_map(|(id, name)| Some((shell::known(&id)?, name))).collect(),
            error: None,
            busy: false,
            group: By::Kind,
            sort: By::Name,
            details: false,
            size: 50.0,
            filter: Filter::default(),
            closed: HashSet::new(),
            folds: HashSet::new(),
            chosen: BTreeSet::new(),
            from: None,
            last: None,
            lasso: None,
            typed: Default::default(),
            follow: false,
            tasks: true,
            folders: false,
            preview: false,
            scroll: 0.0,
            scroll_left: 0.0,
            search: String::new(),
            stuff_search: String::new(),
            address: None,
            renames: None,
            made: None,
            fields: 0,
            focus: None,
            typing: false,
            typing_now: false,
            field_before: None,
            menu: None,
            old_menu: None,
            popup: None,
            right_down: false,
            paste: false,
            dropped: Vec::new(),
            pushed: Vec::new(),
            art: None,
            paper: None,
            docs: Default::default(),
            pics: Default::default(),
            tunes: Default::default(),
            post: Default::default(),
            people: Default::default(),
            favs: Default::default(),
            finds: Default::default(),
            sites: Default::default(),
            progs: Default::default(),
            panel: Vec::new(),
            images: HashMap::new(),
            types: HashMap::new(),
            wanted: Default::default(),
            small: mpsc::channel(),
            news: mpsc::channel(),
            waker: None,
            visit: Default::default(),
            came: None,
            moves: Default::default(),
            still: false,
            frame: 0,
            past: Default::default(),
            hwnd: 0,
        }
    }

    pub fn load_art(&mut self, ctx: &mut Context) {
        self.paper = Some(menus::paper().upload(ctx));
        if self.msn {
            self.msn_art = picture::from_png(msn::STRIP_ART).ok().map(|p| p.upload(ctx));
        }
        self.art = look::art(
            ctx,
            [
                FRAME,
                PARTS,
                LISTS,
                OLDS,
                window::PARTS,
                include_bytes!("../assets/side-parts.png"),
                include_bytes!("../assets/side-pause.png"),
                include_bytes!("../assets/files-music.png"),
                mail::SHEET,
                include_bytes!("../assets/files-documents.png"),
                include_bytes!("../assets/files-search.png"),
                PROGRAMS_ART,
                PICTURES_ART,
                rolls::ART,
            ],
        );
    }

    fn known(&self, name: &str) -> Option<&PathBuf> {
        self.places.iter().find(|p| p.1 == name).map(|p| &p.0)
    }

    fn name_of(&self, folder: &Path) -> String {
        if let Some((_, name)) = self.places.iter().find(|p| p.0 == folder) {
            return (*name).into();
        }
        folder.file_name().map_or_else(|| folder.to_string_lossy().trim_end_matches('\\').into(), |n| n.to_string_lossy().into_owned())
    }

    /// The place and those it is in, for the address.
    fn steps(&self) -> Vec<(String, Place)> {
        let mut all = vec![("my Stuff".into(), Place::Stuff)];
        let folder = match &self.place {
            Place::Folder(f) | Place::Find(Some(f), _) => Some(f),
            _ => None,
        };
        if let Some(folder) = folder {
            let mut steps = shelf::steps(folder);
            // Folders of the user are not shown as part of the drive.
            if let Some(i) = steps.iter().rposition(|s| self.places.iter().any(|p| p.0 == *s)) {
                steps.drain(..i);
            }
            all.extend(steps.into_iter().map(|s| (self.name_of(&s), Place::Folder(s))));
        }
        match &self.place {
            Place::Find(_, f) => all.push((f.title(), self.place.clone())),
            Place::Documents => all.push(("my Documents".into(), Place::Documents)),
            Place::Pictures => all.push((pictures::TITLE.into(), Place::Pictures)),
            Place::Shots(f) => all.extend([(pictures::TITLE.into(), Place::Pictures), (self.name_of(f), self.place.clone())]),
            Place::Albums(name) => {
                all.extend([(pictures::TITLE.into(), Place::Pictures), ("my Albums".into(), Place::Albums(None))]);
                all.extend(name.clone().map(|n| (n, self.place.clone())));
            }
            Place::Music => all.push(("my Music".into(), Place::Music)),
            Place::Soundslike => all.extend([("my Music".into(), Place::Music), (alike::TITLE.into(), Place::Soundslike)]),
            Place::Mail => all.push(("my Mail".into(), Place::Mail)),
            Place::Contacts => all.push(("my Contacts".into(), Place::Contacts)),
            Place::Search => all.push(("Search".into(), Place::Search)),
            Place::Panel => all.push(("my Control Panel".into(), Place::Panel)),
            Place::Web(_) => all.push((site::host(&self.url().unwrap_or_default()), self.place.clone())),
            Place::Programs(kind) => {
                all.push(("my Programs".into(), Place::Programs(None)));
                all.extend(kind.map(|k| (apps::KINDS[k].into(), self.place.clone())));
            }
            _ => {}
        }
        all
    }

    pub fn title(&self) -> String {
        if let Some(t) = self.web_title() {
            return t;
        }
        self.steps().pop().unwrap().0
    }

    /// The open folder, into which files can be put.
    fn folder(&self) -> Option<&PathBuf> {
        if let Place::Folder(f) = &self.place { Some(f) } else { None }
    }

    /// The open folder, or the one that a page is about.
    fn about(&self) -> Option<&PathBuf> {
        match &self.place {
            Place::Shots(f) => Some(f),
            Place::Documents => self.known("my Documents"),
            Place::Pictures | Place::Albums(_) => self.known("my Pictures"),
            Place::Music | Place::Soundslike => self.known("my Music"),
            _ => self.folder(),
        }
    }

    /// Whether this is a page without files.
    fn no_files(&self) -> bool {
        matches!(self.place, Place::Search | Place::Panel | Place::Programs(_) | Place::Albums(None) | Place::Web(_))
    }

    /// Whether the files are a list, and not small pictures.
    fn listed(&self) -> bool {
        if self.music() { self.tunes.lists[self.tunes.view.single() as usize] } else { self.details }
    }

    /// Whether this place shows its preview.
    fn preview_on(&mut self) -> &mut bool {
        match self.place {
            Place::Documents => &mut self.docs.preview,
            Place::Pictures | Place::Shots(_) | Place::Albums(_) => &mut self.pics.preview,
            Place::Music | Place::Soundslike => &mut self.tunes.banner,
            Place::Mail => &mut self.post.pane,
            _ => &mut self.preview,
        }
    }

    /// Reads the place again, on a thread that then watches it.
    pub fn read(&mut self) {
        let visit = self.visit.fetch_add(1, Ordering::Relaxed) + 1;
        let (now, to, waker) = (self.visit.clone(), self.news.0.clone(), self.waker.clone());
        let send = move |news: News| {
            let ok = to.send(news).is_ok();
            if let Some(w) = &waker {
                w.wake();
            }
            ok
        };
        let places: Vec<PathBuf> = self.places.iter().filter(|p| p.1 != "my Files").map(|p| p.0.clone()).collect();
        let place = self.place.clone();
        let both = ["my Pictures", "my Videos"].iter().filter_map(|n| self.known(n).cloned());
        let mut both: Vec<PathBuf> = both.filter(|p| p.is_dir()).collect();
        if both.len() == 2 && both[1].starts_with(&both[0]) {
            both.pop();
        }
        if let Place::Shots(f) = &self.place {
            both = vec![f.clone()];
        }
        let (dates, infos) = (self.pics.dates.clone(), self.tunes.infos.clone());
        let music: Vec<PathBuf> = self.known("my Music").cloned().into_iter().collect();
        let (pages, documents) = (self.docs.pages.clone(), self.known("my Documents").cloned().into_iter().collect());
        if self.music() {
            self.start_music();
        }
        if self.documents() {
            self.start_documents();
        }
        self.read_favorites();
        if self.pictures() || self.place == Place::Albums(None) {
            self.read_book();
        }
        if self.no_files() {
            self.busy = false;
            return match self.place {
                Place::Albums(_) => {}
                Place::Panel => self.start_panel(),
                Place::Programs(_) => self.start_programs(),
                Place::Web(_) => self.start_web(),
                _ => self.start_search(),
            };
        }
        if self.mail() || self.contacts() || matches!(self.place, Place::Find(None, _)) {
            // The mail shows who isn't a contact yet.
            self.read_people();
        }
        if self.contacts() {
            self.busy = false;
            return;
        }
        if self.mail() {
            self.busy = false;
            return self.start_mail();
        }
        self.busy = true;
        std::thread::spawn(move || {
            let current = move || now.load(Ordering::Relaxed) == visit;
            match place {
                Place::Stuff => _ = send(News::Drives(visit, shell::drives())),
                // These are read elsewhere.
                Place::Mail | Place::Contacts | Place::Search | Place::Panel | Place::Programs(_) | Place::Albums(None) | Place::Web(_) => {}
                Place::Documents => pictures::collect(
                    documents,
                    |e| documents::KINDS.contains(&e.kind),
                    |e| !documents::plain(&e.path) || pages.lock().unwrap().get(&e.path).is_some_and(|p| p.0 == e.changed),
                    |e| {
                        let page = Arc::new(documents::read_page(&e.path));
                        pages.lock().unwrap().insert(e.path.clone(), (e.changed, page));
                    },
                    current,
                    |all| send(News::Listed(visit, Ok(all))),
                ),
                Place::Pictures | Place::Shots(_) | Place::Albums(Some(_)) => pictures::collect(
                    both,
                    |e| matches!(e.kind, Kind::Picture | Kind::Video),
                    |e| {
                        let known = dates.lock().unwrap().get(&e.path).filter(|d| d.0 == e.changed).map(|d| d.1);
                        e.taken = known.unwrap_or(e.taken);
                        known.is_some()
                    },
                    |e| {
                        let taken = shell::taken(&e.path).unwrap_or(e.changed);
                        dates.lock().unwrap().insert(e.path.clone(), (e.changed, taken));
                    },
                    current,
                    |all| send(News::Listed(visit, Ok(all))),
                ),
                Place::Music | Place::Soundslike => pictures::collect(
                    music,
                    |e| e.kind == Kind::Music || songs::is_list(&e.path),
                    |e| songs::is_list(&e.path) || infos.lock().unwrap().get(&e.path).is_some_and(|i| i.0 == e.changed),
                    |e| {
                        let song = shell::song(&e.path);
                        infos.lock().unwrap().insert(e.path.clone(), (e.changed, song));
                    },
                    current,
                    |all| send(News::Listed(visit, Ok(all))),
                ),
                Place::Folder(f) => {
                    let list = || shelf::read(&f).map_err(|e| e.to_string());
                    let first = list();
                    let there = first.is_ok();
                    if send(News::Listed(visit, first)) && there {
                        shell::watch(&f, false, |changed| current() && (!changed || send(News::Listed(visit, list()))));
                    }
                }
                Place::Find(root, filter) => {
                    let roots = root.map_or(places, |r| vec![r]);
                    let now = shelf::now();
                    shelf::search(roots, |e| filter.fits(e, now), shelf::MOST, |more| current() && send(News::Found(visit, more)));
                    send(News::Done(visit));
                }
            }
        });
    }

    fn visit(&mut self, place: Place, scroll: f32) {
        if !self.keep_person() {
            return;
        }
        self.people.gone_away();
        self.leave_web();
        self.keep_note();
        self.pics.writing = None;
        self.place = place;
        self.moves.back = false;
        self.entries.clear();
        self.groups.clear();
        self.chosen.clear();
        self.closed.clear();
        (self.from, self.last, self.lasso, self.error, self.address, self.renames, self.made) = Default::default();
        self.filter = Filter::default();
        self.search.clear();
        self.scroll = 0.0;
        self.scroll_left = 0.0;
        self.return_to = (scroll > 0.0).then_some(scroll);
        // What was asked for and is now forgotten has to be asked for again.
        for (wanted, images) in [(&self.wanted, &mut self.images), (&self.pics.wanted, &mut self.pics.large)] {
            wanted.0.lock().unwrap().clear();
            images.retain(|_, s| s.image.is_some());
        }
        if self.hwnd != 0 {
            // SAFETY: the text lives until the call returns.
            let _ = unsafe { SetWindowTextW(HWND(self.hwnd as _), &HSTRING::from(self.title())) };
        }
        self.read();
    }

    pub fn go(&mut self, place: Place) {
        if self.msn && !matches!(place, Place::Web(_)) {
            return;
        }
        if place != self.place {
            self.back.push((self.place.clone(), self.scroll));
            self.forward.clear();
        }
        self.visit(place, 0.0);
    }

    fn arrange(&mut self) {
        if self.music() {
            return self.arrange_music();
        }
        if self.pictures() {
            self.mark_days();
            if let Some(name) = self.album().map(str::to_string) {
                return self.arrange_album(&name);
            }
            self.groups = shelf::days(&self.entries, &self.filter, self.pics.span == rolls::Span::Month, self.pics.sort, &self.pics.book);
            self.arrange_rolls();
            return;
        }
        if let (true, Some(root)) = (self.documents(), self.known("my Documents")) {
            self.groups = shelf::projects(&self.entries, &self.filter, root, self.docs.group, self.docs.sort, shelf::now());
            return;
        }
        self.groups = shelf::groups(&self.entries, &self.filter, self.group, self.sort, shelf::now());
    }

    /// Numbers of the files in the order in which they are shown.
    fn order(&self) -> Vec<usize> {
        self.groups.iter().flat_map(|g| self.seen(g).iter().copied()).collect()
    }

    /// The files that a group shows: none when it is folded up, and on the page "my Documents" one row until it is opened.
    fn seen<'a>(&self, g: &'a Group) -> &'a [usize] {
        match (self.closed.contains(&g.what), self.documents()) {
            (false, false) | (true, true) => &g.files,
            (true, false) => &[],
            (false, true) => &g.files[..g.files.len().min(self.docs.row)],
        }
    }

    fn take_news(&mut self, ctx: &mut Context) {
        let visit = self.visit.load(Ordering::Relaxed);
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::Listed(v, result) if v == visit => {
                    let first = std::mem::take(&mut self.busy);
                    let at = self.last.as_ref().and_then(|p| self.order().iter().position(|i| self.entries[*i].path == *p));
                    match result {
                        Ok(mut entries) => {
                            // Folders in this one are folders of pictures of their own.
                            if let Place::Shots(f) = &self.place {
                                entries.retain(|e| e.path.parent() == Some(f));
                            }
                            for e in &entries {
                                // A picture of what was in the file before.
                                if [&self.images, &self.pics.large].iter().any(|m| m.get(&e.path).is_some_and(|s| s.changed != e.changed)) {
                                    self.forget(ctx, &e.path);
                                }
                            }
                            if !first && !self.music() {
                                let old: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
                                self.moves.new = entries.iter().map(|e| &e.path).filter(|p| !old.contains(p)).cloned().collect();
                            }
                            *(if self.music() { &mut self.tunes.all } else { &mut self.entries }) = entries;
                            self.error = None;
                        }
                        Err(e) => {
                            self.entries.clear();
                            self.chosen.clear();
                            self.error = Some(e);
                        }
                    }
                    self.arrange();
                    let there: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
                    self.chosen.retain(|p| there.contains(p));
                    if self.pictures() {
                        self.keep_place(at);
                    }
                }
                News::Facts(p, facts) => _ = self.pics.facts.insert(p, Some(facts)),
                News::Playing(now) => self.tunes.other = now,
                News::Stories(all) => self.page_of_web().into_iter().for_each(|p| p.tell(msn::HOME, &all)),
                News::Online(who, found) => self.take_online(who, found),
                News::Cover(album, cover) => self.take_cover(ctx, album, cover),
                News::Heard(path, changed, sound) => self.take_sound(ctx, path, changed, sound),
                News::Tile(key, cover) => self.take_tile(ctx, key, cover),
                News::Stands(key, p) => self.take_standing(ctx, key, p),
                News::Programs(all) => self.tunes.programs = all,
                News::Writers(all) => self.take_writers(all),
                News::Post(t) => self.take_post(t),
                News::Photo(p, photo) => self.take_photo(&p, photo),
                News::Edited(p, new) => self.take_edited(&p, new),
                News::Import(of, t) => self.take_import(of, t),
                News::Found(v, more) if v == visit => {
                    self.entries.extend(more);
                    self.arrange();
                }
                News::Done(v) if v == visit => self.busy = false,
                News::Drives(v, d) if v == visit => (self.drives, self.busy) = (d, false),
                News::Recent(all) => self.finds.recent = all,
                News::Apps(all) => self.progs.all = all,
                News::Panel(all) => self.panel = all,
                News::Made(p) => self.made = Some(p),
                _ => {}
            }
        }
        if let Some(p) = self.made.take_if(|p| self.entries.iter().any(|e| e.path == *p)) {
            self.choose_only(p);
            self.follow = true;
            self.pushed.push(Act::Rename);
        }
        if let Some(p) = self.pics.goto.take_if(|p| self.entries.iter().any(|e| e.path == *p)) {
            self.choose_only(p);
            self.follow = true;
        }
        receive(ctx, &self.small.1, &mut self.images);
        receive(ctx, &self.pics.news.1, &mut self.pics.large);
        for (images, most) in [(&mut self.images, 800), (&mut self.pics.large, 4)] {
            if images.len() > most {
                images.retain(|_, s| {
                    let keep = s.seen + 2 >= self.frame;
                    if let (false, Some((image, _))) = (keep, s.image) {
                        ctx.remove_image(image);
                    }
                    keep
                });
            }
        }
    }

    fn forget(&mut self, ctx: &mut Context, path: &Path) {
        for (image, _) in [self.images.remove(path), self.pics.large.remove(path)].into_iter().flatten().filter_map(|s| s.image) {
            ctx.remove_image(image);
        }
        self.pics.facts.remove(path);
    }

    /// Draws the small version of a file here, as soon as there is one. Returns where, if it shows what is in the file.
    fn small(&mut self, ui: &mut Ui, path: &Path, changed: u64, to: Rect) -> Option<Rect> {
        let points = to.width() * desk::scale();
        let want = [32, 48, 96, 256].into_iter().find(|s| *s as f32 >= points).unwrap_or(256);
        ask(&mut self.images, &self.wanted, path, changed, want, self.frame);
        let shown = &self.images[path];
        let (image, size) = shown.image?;
        let r = Rect::from_center_size(to.center(), size * (to.width() / size.x).min(to.height() / size.y));
        let level = if self.still { 1.0 } else { ((ui.ctx.time - shown.since) / 0.18).clamp(0.0, 1.0) as f32 };
        if level < 1.0 {
            ui.ctx.request_repaint();
        }
        let mut p = ui.painter();
        p.opacity *= level;
        if shown.real {
            p.shadow(r.translate(vec2(1.0, 2.0)), 0.0, 5.0, Color::black(0.3));
            p.fill(r, 0.0, Color::WHITE);
        }
        p.image(if shown.real { r.shrink(1.0) } else { r }, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        shown.real.then_some(r)
    }

    fn part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[1], DESIGN, from, to);
        }
    }

    fn list_part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[2], LIST, from, to);
        }
    }

    fn old(&self, ui: &mut Ui, from: Rect, to: Vec2) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[3], OLD, from, Rect::from_min_size(to, from.size()));
        }
    }

    /// The light box behind a button of the toolbar, whose ends keep their size.
    fn glow(&self, ui: &mut Ui, b: Rect, level: f32) {
        let Some(a) = self.art else { return };
        for (x0, x1, to0, to1) in [(209.0, 215.0, b.min.x, b.min.x + 6.0), (238.0, 290.0, b.min.x + 6.0, b.max.x - 6.0), (296.0, 302.0, b.max.x - 6.0, b.max.x)] {
            let at = |v: Vec2| vec2(v.x / DESIGN.x, v.y / DESIGN.y);
            let uv = Rect { min: at(vec2(x0, 178.0)), max: at(vec2(x1, 202.0)) };
            let to = Rect { min: vec2(to0, b.min.y), max: vec2(to1, b.max.y) };
            ui.painter().image(to, 0.0, a[1], uv, Color::white(level));
        }
    }

    /// A white field with round ends from the design. Returns where the text goes.
    fn field(&self, ui: &mut Ui, x: f32, y: f32, wide: f32) -> Rect {
        for (x0, x1, to0, to1) in [(25.0, 36.0, x - 1.0, x + 10.0), (40.0, 140.0, x + 10.0, x + wide - 10.0), (146.0, 157.0, x + wide - 10.0, x + wide + 1.0)] {
            self.list_part(ui, Rect { min: vec2(x0, 393.0), max: vec2(x1, 414.0) }, Rect { min: vec2(to0, y - 1.0), max: vec2(to1, y + 20.0) });
        }
        rect(x + 6.0, y, wide - 12.0, 18.0)
    }

    /// Text that can be changed, without a look of its own. Says whether Enter was pressed.
    fn edit(&mut self, ui: &mut Ui, name: &'static str, text: &mut String, hint: &str, r: Rect, size: f32, select: usize) -> (bool, Response) {
        let id = (name, self.fields * matches!(name, "address" | "rename" | "favorite" | "favorite address") as u64);
        let enter = ui.ctx.input.keys.iter().any(|k| k.0 == Key::Enter);
        let theme = (ui.ctx.theme.control_height, ui.ctx.theme.body_size);
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size) = (r.height(), size);
        let mut field = TextEdit::new(text).hint(hint).width(r.width()).plain().select(select);
        if name == "password" {
            field = field.password();
        }
        if name == "comment" {
            field = field.pane(r.height(), &mut self.pics.view);
        }
        let res = ui.in_rect(id, r, |ui| ui.add(field));
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size) = theme;
        if self.focus == Some(name) {
            self.focus = None;
            ui.ctx.set_focus(Some(res.id));
        }
        let has = ui.ctx.has_focus(res.id);
        self.typing_now |= has;
        // With Enter, the field has already given up the keyboard.
        let had = self.field_before == Some(res.id);
        if has || had {
            self.field_before = has.then_some(res.id);
        }
        (enter && had, res)
    }

    fn choose_only(&mut self, p: PathBuf) {
        self.chosen = [p.clone()].into();
        self.from = Some(p.clone());
        self.last = Some(p);
    }

    /// What a click on a file or an arrow key does to the selection.
    fn choose(&mut self, i: usize, shift: bool, add: bool) {
        let path = self.entries[i].path.clone();
        if shift {
            let order = self.order();
            let at = |p: &PathBuf| order.iter().position(|i| self.entries[*i].path == *p);
            let (a, b) = (self.from.as_ref().and_then(at).unwrap_or(0), at(&path).unwrap_or(0));
            let all: Vec<PathBuf> = order[a.min(b)..=a.max(b)].iter().map(|i| self.entries[*i].path.clone()).collect();
            if !add {
                self.chosen.clear();
            }
            self.chosen.extend(all);
            self.from = self.from.take().or(Some(path.clone()));
            self.last = Some(path);
        } else if add {
            if !self.chosen.remove(&path) {
                self.chosen.insert(path.clone());
            }
            self.from = Some(path.clone());
            self.last = Some(path);
        } else {
            self.choose_only(path);
        }
    }

    fn work(&self, job: Job) {
        let (h, to, waker, past) = (self.hwnd, self.news.0.clone(), self.waker.clone(), self.past.clone());
        shell::aside(move || {
            let done = shell::work(h, &job, &past);
            // Windows has already told the user.
            if let Err(e) = done {
                eprintln!("{job:?} did not work: {e}");
                return;
            }
            let made = match job {
                Job::Make(folder, name) | Job::MakeFile(folder, name) => Some(folder.join(name)),
                _ => None,
            };
            let _ = made.map(|m| to.send(News::Made(m)));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn can_undo(&self) -> bool {
        !self.past.lock().unwrap().is_empty()
    }

    fn paste_into(&self, folder: PathBuf) {
        let Some((files, cut)) = shell::copied(self.hwnd) else { return };
        // Cut and pasted in the same place, a file stays where it is.
        if !cut {
            self.work(Job::Copy(files, folder));
        } else if files.iter().any(|f| f.parent() != Some(&folder)) {
            shell::forget_cut(self.hwnd);
            self.work(Job::Move(files, folder));
        }
    }

    /// The files that are chosen.
    fn chosen(&self) -> Vec<PathBuf> {
        if self.music() { self.chosen_songs() } else { self.chosen.iter().cloned().collect() }
    }

    fn open_path(&mut self, path: &Path) {
        let link = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        let folder = if path.is_dir() { Some(path.to_path_buf()) } else if link { shell::target(path) } else { None };
        match folder {
            Some(f) => self.go(Place::Folder(f)),
            None => shell::launch(self.hwnd, path),
        }
    }

    fn act(&mut self, ctx: &mut Context, act: Act) {
        ctx.request_repaint();
        let result = match act {
            Act::Go(p) => {
                self.go(p);
                Ok(())
            }
            Act::GoWith(p, text) => {
                self.go(p);
                self.filter.text = text;
                Ok(())
            }
            Act::Start(what) => {
                apps::open(&what);
                Ok(())
            }
            Act::Back if self.page_of_web().is_some_and(|p| p.can_back()) => {
                self.page_of_web().into_iter().for_each(|p| p.back());
                Ok(())
            }
            Act::Forward if self.page_of_web().is_some_and(|p| p.can_forward()) => {
                self.page_of_web().into_iter().for_each(|p| p.forward());
                Ok(())
            }
            Act::Refresh | Act::Stop | Act::Search | Act::Print if self.web() => {
                if let Some(p) = self.page_of_web() {
                    match act {
                        Act::Refresh => p.reload(),
                        Act::Stop => p.stop(),
                        Act::Search => p.find(),
                        _ => p.print(),
                    }
                }
                Ok(())
            }
            Act::Stop => Ok(()),
            Act::Web(url) => {
                self.open_web(&url);
                Ok(())
            }
            Act::Back | Act::Forward => {
                let back = matches!(act, Act::Back);
                if let Some((p, scroll)) = if back { &mut self.back } else { &mut self.forward }.pop() {
                    let here = (self.place.clone(), self.scroll);
                    if back { &mut self.forward } else { &mut self.back }.push(here);
                    self.visit(p, scroll);
                    self.moves.back = back;
                }
                Ok(())
            }
            Act::Up => {
                let mut steps = self.steps();
                steps.pop();
                if let Some((_, p)) = steps.pop() {
                    let from = self.folder().cloned();
                    self.go(p);
                    self.moves.back = true;
                    // The folder one came from is chosen.
                    self.chosen.extend(from.clone());
                    self.last = from;
                }
                Ok(())
            }
            Act::Refresh => {
                self.read();
                if matches!(self.place, Place::Find(..)) {
                    self.entries.clear();
                    self.arrange();
                }
                Ok(())
            }
            Act::Open | Act::All | Act::Verb(_) if self.mail() => {
                self.mail_verb(&act);
                Ok(())
            }
            Act::Open | Act::Verb(_) if self.contacts() => {
                self.people_verb(&act);
                Ok(())
            }
            Act::Open if self.makes() => {
                if let Some(p) = self.last.clone() {
                    self.pics_act(ctx, albums::Do::Pick(p));
                }
                Ok(())
            }
            // While the user chooses pictures for an album, these keys must not do anything to the files.
            Act::Verb("delete" | "cut") | Act::Rename if self.makes() => Ok(()),
            Act::Pics(what) => {
                self.pics_act(ctx, what);
                Ok(())
            }
            Act::Send | Act::Print if self.pictures() && self.meant().is_empty() => {
                let hint = maybe("Choose the pictures first", false, Act::All);
                self.menu = Some(Menu { at: ctx.pointer_or(ctx.screen.center()), items: vec![hint], scroll: 0.0, new: true, since: ctx.time });
                Ok(())
            }
            Act::Open if self.by_album() => {
                if let Some(r) = self.roll() {
                    self.go(r.place.clone());
                }
                Ok(())
            }
            // The pictures can't be seen, so none of them must be chosen.
            Act::All if self.by_album() => Ok(()),
            Act::Open if self.pictures() => {
                self.open_pictures(ctx);
                Ok(())
            }
            Act::Open if self.music() => {
                self.music_act(music::Do::Play);
                Ok(())
            }
            Act::Open => {
                match &self.chosen()[..] {
                    [one] => self.open_path(one),
                    many => many.iter().for_each(|p| if p.is_dir() { show(Some(p)) } else { shell::launch(self.hwnd, p) }),
                }
                Ok(())
            }
            Act::NewFolder => {
                if let Some(f) = self.folder() {
                    self.work(Job::Make(f.clone(), shelf::free_name(f, "New Folder", "")));
                }
                Ok(())
            }
            Act::NewDocument => {
                self.new_document();
                Ok(())
            }
            Act::Send => {
                match if self.pictures() { self.meant() } else { self.chosen() } {
                    files if files.is_empty() => {}
                    // The page has what is needed to sign in.
                    _ if post::account().is_none() => self.go(Place::Mail),
                    files => write::with(&files),
                }
                Ok(())
            }
            Act::Rename => {
                if let [one] = &self.chosen()[..] {
                    self.fields += 1;
                    self.focus = Some("rename");
                    self.follow = true;
                    self.renames = Some((one.clone(), one.file_name().unwrap_or_default().to_string_lossy().into_owned()));
                }
                Ok(())
            }
            Act::Verb("delete") => {
                if !self.chosen.is_empty() {
                    self.work(Job::Delete(self.chosen()));
                }
                Ok(())
            }
            Act::Verb(v) => {
                let files = match (self.chosen.is_empty(), self.folder()) {
                    (false, _) => self.chosen(),
                    (true, Some(f)) if v == "properties" => vec![f.clone()],
                    _ => return,
                };
                if v == "properties" { properties::show(self.hwnd, &files) } else { shell::verb(self.hwnd, &files, v) }
            }
            Act::Paste => {
                if let Some(f) = self.folder() {
                    self.paste_into(f.clone());
                }
                Ok(())
            }
            Act::Undo => {
                let (h, past) = (self.hwnd, self.past.clone());
                shell::aside(move || {
                    if let Err(e) = shell::undo(h, &past) {
                        eprintln!("can't undo: {e}");
                    }
                });
                Ok(())
            }
            Act::To { copy } => {
                let (files, h, past) = (self.chosen(), self.hwnd, self.past.clone());
                shell::aside(move || {
                    let Some(to) = shell::pick_folder(h) else { return };
                    if let Err(e) = shell::work(h, &if copy { Job::Copy(files, to) } else { Job::Move(files, to) }, &past) {
                        eprintln!("can't copy or move: {e}");
                    }
                });
                Ok(())
            }
            Act::All => {
                self.chosen = self.order().into_iter().map(|i| self.entries[i].path.clone()).collect();
                Ok(())
            }
            Act::GroupBy(b) => {
                *(if self.documents() { &mut self.docs.group } else { &mut self.group }) = b;
                self.closed.clear();
                self.arrange();
                Ok(())
            }
            Act::SortBy(b) => {
                *(if self.documents() { &mut self.docs.sort } else { &mut self.sort }) = b;
                self.arrange();
                Ok(())
            }
            Act::Details(d) => {
                if self.music() {
                    self.tunes.lists[self.tunes.view.single() as usize] = d;
                } else {
                    self.details = d;
                }
                self.follow = true;
                Ok(())
            }
            Act::Tasks => {
                (self.tasks, self.folders) = (!(self.tasks || self.folders), false);
                Ok(())
            }
            Act::Folders => {
                self.folders = !self.folders;
                self.scroll_left = 0.0;
                Ok(())
            }
            Act::Preview => {
                let p = self.preview_on();
                *p = !*p;
                Ok(())
            }
            Act::Search => {
                self.focus = Some(if self.mail() && self.tasks { "filter" } else { "search" });
                Ok(())
            }
            Act::Address => {
                self.fields += 1;
                self.focus = Some("address");
                let shown = self.about();
                self.address = Some(self.url().or(shown.map(|f| f.to_string_lossy().into_owned())).unwrap_or_default());
                Ok(())
            }
            Act::NewWindow => {
                site::new_window(self.msn, None);
                Ok(())
            }
            Act::Favorite => {
                self.add_favorite();
                Ok(())
            }
            Act::Fav(what) => {
                self.favorite_act(what, ctx.time);
                Ok(())
            }
            Act::Filter(f) => {
                self.filter = f;
                self.scroll = 0.0;
                self.arrange();
                // What can't be seen must not be deleted.
                let seen: HashSet<&PathBuf> = self.groups.iter().flat_map(|g| &g.files).map(|i| &self.entries[*i].path).collect();
                self.chosen.retain(|p| seen.contains(p));
                Ok(())
            }
            Act::Menu(at, items) => {
                self.menu = Some(Menu { at, items, scroll: 0.0, new: true, since: ctx.time });
                Ok(())
            }
            Act::Explorer => {
                let here = self.about();
                let other = match self.place {
                    Place::Panel => "shell:ControlPanelFolder",
                    Place::Programs(_) => "shell:AppsFolder",
                    _ => "shell:MyComputerFolder",
                };
                crate::folders::in_explorer(here.as_ref().map_or(other.as_ref(), |f| f.as_os_str()));
                Ok(())
            }
            Act::Catch => crate::folders::turn(!crate::folders::on()).map_err(Into::into),
            Act::Login => {
                crate::login::show();
                Ok(())
            }
            Act::Show { plays } => {
                self.start_show(ctx, plays);
                Ok(())
            }
            Act::Print => {
                let files = self.to_print();
                if files.is_empty() { Ok(()) } else { shell::verb(self.hwnd, &files, "print") }
            }
            Act::Month(y, m) => {
                self.show_month(y, m);
                Ok(())
            }
            Act::Arrange(span, sort) => {
                self.pics.sort = sort;
                self.arrange_pictures(span);
                Ok(())
            }
            Act::Alike(what) => {
                self.alike_act(what);
                Ok(())
            }
            Act::Music(what) => {
                self.music_act(what);
                Ok(())
            }
            Act::Mail(what) => {
                self.mail_act(what);
                Ok(())
            }
            Act::People(what) => {
                self.people_act(what);
                Ok(())
            }
            Act::Programs(what) => {
                self.programs_act(what);
                Ok(())
            }
            Act::Close => {
                if self.keep_person() {
                    self.keep_note();
                    window::close(ctx, self.hwnd);
                }
                Ok(())
            }
        };
        if let Err(e) = result {
            eprintln!("Windows can't do this: {e}");
        }
    }

    /// Opens the menu of Windows and does what is picked there.
    fn popup(&mut self, ctx: &mut Context, at: (i32, i32)) {
        let folder = match self.about().or(self.known("my Files")) {
            Some(f) => f.clone(),
            None => return,
        };
        match shell::popup(self.hwnd, &folder, &self.chosen(), at, self.can_undo()) {
            Ok(Some("rename")) => self.act(ctx, Act::Rename),
            Ok(Some("delete")) => self.act(ctx, Act::Verb("delete")),
            Ok(Some("undo")) => self.act(ctx, Act::Undo),
            // Without a file, it is about the folder.
            Ok(Some("properties")) => {
                let files = if self.chosen.is_empty() { vec![folder] } else { self.chosen() };
                if let Err(e) = properties::show(self.hwnd, &files) {
                    eprintln!("can't show the properties: {e}");
                }
            }
            Ok(Some("paste")) if self.music() => self.paste_into(folder),
            Ok(Some("paste")) => self.paste_into(self.chosen().pop().unwrap_or(folder)),
            // The menu of Windows means the program for the file, and not the slide show.
            Ok(Some(_)) if self.pictures() => self.chosen().iter().for_each(|p| shell::launch(self.hwnd, p)),
            Ok(Some(_)) => self.act(ctx, Act::Open),
            Ok(None) => {}
            Err(e) => eprintln!("can't show the menu: {e}"),
        }
    }

    /// The folders in a place, for the arrow beside its name.
    fn inside(&self, place: &Place) -> Vec<Item> {
        let go = |name: &str, p: &Path| item(name, Act::Go(place_of(name, p)));
        match place {
            Place::Stuff => {
                let mut items: Vec<Item> = self.places.iter().map(|(p, name)| go(name, p)).collect();
                items.push(split());
                items.extend([item("my Programs", Act::Go(Place::Programs(None))), item("my Control Panel", Act::Go(Place::Panel)), split()]);
                items.extend(shell::drives().iter().map(|d| go(&d.name, &d.path)));
                items
            }
            Place::Folder(f) => {
                let all = shelf::read(f).unwrap_or_default();
                let folders = shelf::groups(&all, &Filter { kind: Some(Kind::Folder), ..Default::default() }, By::None, By::Name, 0);
                let items: Vec<Item> = folders.iter().flat_map(|g| &g.files).map(|i| go(&all[*i].name, &all[*i].path)).collect();
                if items.is_empty() { vec![maybe("no folders", false, Act::Up)] } else { items }
            }
            Place::Programs(None) => apps::KINDS.iter().enumerate().map(|(k, name)| item(name, Act::Go(Place::Programs(Some(k))))).collect(),
            Place::Find(..) | Place::Web(_) | Place::Search | Place::Panel | Place::Programs(_) | Place::Documents | Place::Pictures | Place::Shots(_) | Place::Albums(_) | Place::Music | Place::Soundslike | Place::Mail | Place::Contacts => Vec::new(),
        }
    }

    fn back_and_forward(&mut self, ui: &mut Ui, o: Vec2, acts: &mut Vec<Act>) {
        let at = |x: f32, y: f32, w: f32, h: f32| rect(o.x + x, o.y + y, w, h);
        for (label, b, can, act) in [
            ("Back", at(28.0, 38.0, 28.0, 28.0), !self.back.is_empty() || self.page_of_web().is_some_and(|p| p.can_back()), Act::Back),
            ("Forward", at(62.0, 43.0, 18.0, 18.0), !self.forward.is_empty() || self.page_of_web().is_some_and(|p| p.can_forward()), Act::Forward),
        ] {
            if can {
                let r = look::press(ui, Id::new(label), label, b);
                let level = self.level(ui.ctx, r.id, r.hovered as u8 as f32);
                ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.12) } else { Color::white(0.25 * level) });
                ui.focus_ring(r.id, b, Corner::Capsule);
                if r.clicked {
                    acts.push(act);
                }
            } else {
                ui.painter().fill(b.shrink(2.0), Corner::Capsule, Color::hex(0x6CA2E8).alpha(0.62));
            }
        }
    }

    /// Everything above the page: big buttons, menus, address and toolbar.
    fn bars(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Act>) {
        let (o, right) = (f.min, f.max.x - DESIGN.x);
        let at = |x: f32, y: f32, w: f32, h: f32| rect(o.x + x, o.y + y, w, h);
        self.back_and_forward(ui, o, acts);

        // The pages, the favorites that are pinned here, as far as there is room, and the star.
        let pinned: Vec<pins::Favorite> = self.favs.all.iter().filter(|f| f.bar).cloned().collect();
        let mut big = vec![
            ("Home", rect(4.0, 0.0, 36.0, 35.0), Act::Go(Place::Stuff), None),
            ("Search", rect(51.0, 0.0, 41.0, 37.0), Act::Go(Place::Search), None),
            ("Mail", rect(72.0, 56.0, 43.0, 37.0), Act::Go(Place::Mail), None),
            ("Contacts", rect(0.0, 0.0, 34.0, 37.0), Act::Go(Place::Contacts), None),
        ];
        big.extend(self.known("my Music").map(|m| ("my Music", rect(111.0, 0.0, 34.0, 37.0), Act::Go(place_of("my Music", m)), None)));
        big.retain(|b| !self.favs.off.contains(&b.0));
        big.extend(pinned.iter().map(|f| (&f.name[..], rect(0.0, 0.0, 38.0, 36.0), Act::Fav(favorites::Do::Open(f.to.clone())), Some(f))));
        let star = ("Favorites", rect(252.0, 0.0, 40.0, 36.0), Act::Fav(favorites::Do::List), None);
        let (style, below) = (self.label_style(), self.favs.below);
        // Below the icons, all of them stand as far apart as in the original, unless a name is long.
        let button = |x: f32, icon: f32, label: f32| {
            if below { rect(x, o.y + 31.0, label.max(56.0), 50.0) } else { rect(x, o.y + 34.0, icon + label + 4.0, 40.0) }
        };
        let last = button(0.0, star.1.width(), ui.layout_text(star.0, &style).size.x).width();
        let end = f.max.x - FAR;
        let mut x = o.x + 112.0;
        let mut full = false;
        for (label, from, act, own) in big.into_iter().chain([star]) {
            let l = look::fit(ui, label, &style, 96.0);
            let b = button(x, from.width(), l.size.x);
            let is_star = matches!(act, Act::Fav(favorites::Do::List));
            full |= b.max.x + 14.0 + last > end;
            if full && !is_star {
                continue;
            }
            let r = look::press(ui, Id::new(("big", own.map_or(label, |f| &f.to))), label, b);
            let level = self.level(ui.ctx, r.id, if r.held { 0.6 } else { r.hovered as u8 as f32 });
            look::glow(&mut ui.painter(), b.expand2(vec2(3.0, 1.0)), level);
            let (icon, at) = self.on_button(b, from.size(), l.size);
            if let Some(f) = own {
                let icon = if below { icon } else { rect(x, o.y + 38.0, 32.0, 30.0) };
                // As all icons up here, while the list has the colors.
                ui.blue = true;
                self.favorite_icon(ui, &f.to, icon);
                ui.blue = false;
            } else if label == "Contacts" {
                let b = if below { Rect::from_center_size(icon.center(), Vec2::splat(27.0)) } else { rect(x + 2.0, o.y + 40.0, 27.0, 27.0) };
                ui.painter().shadow(b.translate(vec2(0.0, 2.0)), 3.0, 4.0, Color::hex(0x00287A).alpha(0.45));
                look::buddy(&mut ui.painter(), b);
            } else if let Some(a) = self.art {
                let (sheet, whole) = if label == "Mail" { (a[8], mail::ICONS) } else { (a[3], OLD) };
                look::part(&mut ui.painter(), sheet, whole, from, icon);
            }
            look::shaded(&mut ui.painter(), &l, at, Color::WHITE, &ON_WINDOW);
            ui.focus_ring(r.id, b, 3.0);
            if is_star {
                self.favs.button = b;
            }
            if r.clicked {
                acts.push(act);
            } else if r.secondary_clicked {
                let mut items = Vec::new();
                if let Some(Act::Menu(_, own)) = own.map(|f| self.favorite_menu(ui.ctx, f)) {
                    items = own;
                    items.push(split());
                } else if let Some(name) = favorites::FIRST.into_iter().find(|n| *n == label) {
                    items = vec![item("Take off the bar", Act::Fav(favorites::Do::First(name))), split()];
                }
                items.extend(self.styles());
                acts.push(Act::Menu(ui.ctx.pointer_or(b.min), items));
            }
            x = b.max.x + 14.0;
        }

        self.menus(ui, o, acts);
        self.address_bar(ui, o, right, acts);

        // The toolbar.
        let open = self.tasks || self.folders;
        let mut tools = vec![
            (if open { "Hide Tasks" } else { "Show Tasks" }, 23.0, 47.0, Act::Tasks, false),
            ("Up a Folder", 216.0, 240.0, Act::Up, self.place != Place::Stuff),
            ("Folders", 317.0, 341.0, Act::Folders, true),
            ("New Folder", 399.0, 423.0, Act::NewFolder, self.folder().is_some()),
            ("Find", 500.0, 524.0, Act::Search, true),
            ("Preview", 568.0, 592.0, Act::Preview, self.place != Place::Stuff && !self.no_files()),
            ("Properties", 654.0, 678.0, Act::Verb("properties"), !self.chosen.is_empty() || self.folder().is_some()),
        ];
        if self.mail() {
            tools.truncate(1);
            self.mail_tools(ui, f, acts);
        } else if self.contacts() {
            tools.truncate(1);
            self.people_tools(ui, f, acts);
        }
        for (n, (label, icon, text, act, can)) in tools.drain(..).enumerate() {
            let l = ui.layout_text(label, &TextStyle::new(10.4).weight(Weight::Medium));
            let b = at(if n == 0 { icon - 5.0 } else { icon - 7.0 }, 118.0, text - icon + l.size.x + 14.0, 24.0);
            if b.max.x > f.max.x - FAR - 6.0 {
                break;
            }
            let on = (n == 2 && self.folders) || (n == 5 && *self.preview_on() && can);
            let can = can || n == 0;
            if can {
                let r = look::press(ui, Id::new(("tool", n)), label, b);
                let level = self.level(ui.ctx, r.id, if r.hovered && n > 0 { 1.0 } else if on { 0.55 } else { 0.0 });
                self.glow(ui, b, level);
                ui.focus_ring(r.id, b, 3.0);
                if r.clicked {
                    acts.push(act);
                }
            }
            let mut from = rect(icon, 118.0, 22.0, 24.0);
            if n == 0 && !open {
                // The arrow points up when the tasks are away.
                (from.min.y, from.max.y) = (from.max.y - 1.0, from.min.y - 1.0);
            }
            if let Some(a) = self.art {
                let uv = Rect { min: vec2(from.min.x / DESIGN.x, from.min.y / DESIGN.y), max: vec2(from.max.x / DESIGN.x, from.max.y / DESIGN.y) };
                ui.painter().image(at(icon, 118.0, 22.0, 24.0), 0.0, a[1], uv, Color::white(if can { 1.0 } else { 0.4 }));
            }
            let color = Color::white(if can { 1.0 } else { 0.5 });
            look::shaded(&mut ui.painter(), &l, vec2(o.x + text, (o.y + 130.0 - l.size.y / 2.0).round()), color, &ON_WINDOW);
        }
    }

    /// The words File, Edit, View and Help.
    fn menus(&mut self, ui: &mut Ui, o: Vec2, acts: &mut Vec<Act>) {
        for (label, x) in [("File", 24.0), ("Edit", 66.0), ("View", 116.0), ("Help", 160.0)] {
            let l = ui.layout_text(label, &TextStyle::new(10.6).weight(Weight::Medium));
            let b = rect(o.x + x - 6.0, o.y + 90.0, l.size.x + 12.0, 19.0);
            let r = look::press(ui, Id::new(("menu", label)), label, b);
            let color = if r.hovered { Color::WHITE } else { Color::hex(0x9BC5FF) };
            ui.painter().text(vec2(o.x + x - 0.5, (o.y + 99.0 - l.size.y / 2.0).round()), &l, color);
            ui.focus_ring(r.id, b, 3.0);
            if !r.clicked {
                continue;
            }
            let (some, one, here) = (!self.chosen.is_empty(), self.chosen.len() == 1, self.folder().is_some());
            let items = match label {
                "File" | "Edit" | "View" if self.web() => self.web_menu(label),
                "Help" if self.web() => [self.web_menu(label), vec![split(), item("my Login Screen", Act::Login)]].concat(),
                "File" => vec![
                    maybe("Open", some, Act::Open),
                    maybe("New Folder", here, Act::NewFolder),
                    split(),
                    maybe("Rename", one, Act::Rename),
                    maybe("Delete", some || self.can_delete() || (self.contacts() && self.people.chosen.is_some()), Act::Verb("delete")),
                    maybe("Properties", some || here, Act::Verb("properties")),
                    split(),
                    item("Close", Act::Close),
                ],
                "Edit" => vec![
                    maybe("Undo", self.can_undo(), Act::Undo),
                    split(),
                    maybe("Cut", some, Act::Verb("cut")),
                    maybe("Copy", some, Act::Verb("copy")),
                    maybe("Paste", here, Act::Paste),
                    split(),
                    maybe("Copy To Folder\u{2026}", some, Act::To { copy: true }),
                    maybe("Move To Folder\u{2026}", some, Act::To { copy: false }),
                    split(),
                    maybe("Select All", !self.entries.is_empty() || self.mail(), Act::All),
                ],
                "View" => [vec![
                    Item { on: !self.listed(), ..item("Pictures", Act::Details(false)) },
                    Item { on: self.listed(), ..item("Details", Act::Details(true)) },
                    split(),
                    Item { on: self.tasks, ..item("Tasks", Act::Tasks) },
                    Item { on: self.folders, ..item("Folders", Act::Folders) },
                    Item { on: *self.preview_on(), ..item("Preview", Act::Preview) },
                    split(),
                ], self.styles().into(), vec![
                    split(),
                    item("Refresh", Act::Refresh),
                ]].concat(),
                _ => vec![
                    item("Open this place in Windows Explorer", Act::Explorer),
                    Item { on: crate::folders::on(), ..item("Folders from all programs open here", Act::Catch) },
                    split(),
                    item("my Login Screen", Act::Login),
                ],
            };
            acts.push(Act::Menu(vec2(b.min.x, b.max.y + 1.0), items));
        }
    }

    fn address_bar(&mut self, ui: &mut Ui, o: Vec2, right: f32, acts: &mut Vec<Act>) {
        let row = |x: f32, wide: f32| rect(x, o.y + 92.0, wide, 15.0);
        let (left, end) = (o.x + 207.0, right + 686.0);
        let loads = self.page_of_web().is_some_and(|p| p.loads());
        let again = if loads { ("Stop", Some(Act::Stop)) } else { ("Refresh", Some(Act::Refresh)) };
        for (from, tip, act) in [(rect(690.0, 94.0, 14.0, 11.0), "Folders of this place", None), (rect(708.0, 91.0, 15.0, 16.0), again.0, again.1)] {
            let b = Rect::from_min_size(vec2(right + from.min.x, o.y + from.min.y), from.size());
            self.part(ui, from, b);
            let r = look::press(ui, Id::new(tip), tip, b);
            if r.hovered {
                ui.painter().fill(b, 3.0, LIGHT.alpha(0.2));
            }
            if r.clicked {
                acts.push(act.unwrap_or_else(|| Act::Menu(vec2(b.min.x - 100.0, o.y + 109.0), self.inside(&self.place))));
            }
        }
        self.part(ui, rect(731.0, 92.0, 1.5, 15.0), rect(right + 731.0, o.y + 92.0, 1.5, 15.0));
        let mut text = std::mem::take(&mut self.search);
        let title = self.title();
        let hint = if self.place == Place::Search { "Search".into() } else if self.web() { "Search the web".into() } else { format!("Search {}", if title.len() < 12 { &title } else { "this place" }) };
        let (enter, _) = self.edit(ui, "search", &mut text, &hint, row(right + 740.0, 122.0), 11.6, 0);
        if enter && (self.documents() || matches!(self.place, Place::Panel | Place::Programs(_)) || self.pictures() || self.music() || self.mail() || self.contacts()) {
            acts.push(Act::Filter(Filter { text: text.trim().into(), ..self.filter.clone() }));
        } else if enter && self.web() && !text.trim().is_empty() {
            acts.push(Act::Web(search::web(text.trim())));
        } else if enter && !text.trim().is_empty() {
            let root = match &self.place {
                Place::Folder(f) | Place::Find(Some(f), _) => Some(f.clone()),
                _ => None,
            };
            acts.push(Act::Go(Place::Find(root, Filter { text: text.trim().into(), ..Default::default() })));
        }
        self.search = text;

        if let Some(mut text) = self.address.take() {
            let len = text.len();
            let (enter, r) = self.edit(ui, "address", &mut text, "", row(left + 8.0, end - left - 8.0), 11.6, len);
            if enter {
                self.enter(&text, acts);
            } else if self.focus == Some("address") || ui.ctx.has_focus(r.id) {
                self.address = Some(text);
            }
            return;
        }

        // The steps from the outside, of which the first ones are left out if there is too little room.
        let steps = self.steps();
        let style = TextStyle::new(11.6).weight(Weight::Medium);
        let mut laid: Vec<_> = steps.iter().map(|(name, _)| look::fit(ui, name, &style, 200.0)).collect();
        let wide = |l: &[std::rc::Rc<rust_glass::text::TextLayout>]| l.iter().map(|l| l.size.x + 32.0).sum::<f32>() + 18.0;
        let mut skip = 0;
        while laid.len() > 1 && wide(&laid) > end - left - 24.0 {
            laid.remove(0);
            skip += 1;
        }
        let mut x = left;
        let last = laid.len() - 1;
        for (n, (l, (name, place))) in laid.iter().zip(&steps[skip..]).enumerate() {
            let lead = if n == 0 { 27.0 } else { 9.0 };
            let wide = (lead + l.size.x + 23.0).round();
            let b = row(x, wide);
            // The first one has a round end.
            let (from, keep) = if n == 0 { (207.0, 26.0) } else { (443.0, 1.0) };
            self.part(ui, rect(from, 92.0, keep, 15.0), rect(x, b.min.y, keep, 15.0));
            self.part(ui, rect(480.0, 92.0, 50.0, 15.0), Rect { min: vec2(x + keep, b.min.y), max: b.max });
            let arrow = rect(b.max.x - 16.0, b.min.y, 16.0, 15.0);
            let r = look::press(ui, Id::new(("step", n)), name, Rect { max: vec2(arrow.min.x, b.max.y), ..b });
            let more = look::press(ui, Id::new(("inside", n)), &format!("Folders in {name}"), arrow);
            for (r, b) in [(&r, Rect { min: vec2(x + if n == 0 { 8.0 } else { 0.0 }, b.min.y), max: vec2(arrow.min.x, b.max.y) }), (&more, arrow)] {
                let level = self.level(ui.ctx, r.id, r.hovered as u8 as f32);
                ui.painter().fill(b, 0.0, Color::white(0.2 * level));
                ui.focus_ring(r.id, b, 2.0);
            }
            self.part(ui, rect(538.0, 96.0, 13.0, 9.0), rect(b.max.x - 17.0, o.y + 96.0, 13.0, 9.0));
            look::shaded(&mut ui.painter(), l, vec2(x + lead, (o.y + 99.5 - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
            if n != last {
                self.part(ui, rect(442.0, 92.0, 1.0, 15.0), rect(b.max.x - 1.0, b.min.y, 1.0, 15.0));
            }
            if r.clicked {
                acts.push(if n == last { Act::Address } else { Act::Go(place.clone()) });
            }
            if more.clicked {
                acts.push(Act::Menu(vec2(arrow.min.x - 8.0, o.y + 109.0), self.inside(place)));
            }
            x += wide;
        }
        let free = row(x, end - x);
        self.running_light(ui, free);
        let r = ui.interact(Id::new("free"), free, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Text;
        }
        if r.clicked {
            acts.push(Act::Address);
        }
    }

    /// A white field with an arrow that opens a menu.
    fn dropdown(&self, ui: &mut Ui, label: &str, text: &str, x: f32, y: f32) -> Option<Vec2> {
        for (x0, x1, to0, to1) in [(24.0, 36.0, x - 1.0, x + 11.0), (40.0, 96.0, x + 11.0, x + 105.0), (96.0, 120.0, x + 105.0, x + 129.0)] {
            self.list_part(ui, Rect { min: vec2(x0, 622.0), max: vec2(x1, 644.0) }, Rect { min: vec2(to0, y - 1.0), max: vec2(to1, y + 21.0) });
        }
        let b = rect(x, y, 128.0, 20.0);
        let r = look::press(ui, Id::new(("drop", label)), label, b);
        look::line(ui, text, 10.8, Weight::Regular, if r.hovered { DEEP } else { GREY }, x + 9.0, y + 9.5);
        ui.focus_ring(r.id, b, Corner::Capsule);
        r.clicked.then_some(vec2(x + 4.0, y + 21.0))
    }

    /// The column at the left: tasks and filters, or the folders.
    fn left(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) {
        let (whole, opacity) = (ui.clip, ui.opacity);
        ui.clip = area.intersect(whole);
        let x = area.min.x;
        let top = area.min.y - self.scroll_left;
        let mut y = top + 22.0;
        ui.opacity *= self.fresh(ui.ctx, Id::new("left"), self.moves.folders);
        if self.moves.folders {
            if let Some(f) = self.unfold(ui, "all ", "folders", 16.5, x, &mut y) {
                y += 25.0;
                let steps = self.steps();
                let mut rows: Vec<(usize, String, Place, bool)> = steps.iter().enumerate().map(|(n, (name, p))| (n, name.clone(), p.clone(), *p == self.place)).collect();
                if self.place == Place::Stuff {
                    rows.extend(self.places.iter().map(|(p, name)| (1, name.to_string(), place_of(name, p), false)));
                    rows.extend(self.drives.iter().map(|d| (1, d.name.clone(), Place::Folder(d.path.clone()), false)));
                } else {
                    let folders = shelf::groups(&self.entries, &Filter { kind: Some(Kind::Folder), ..Default::default() }, By::None, By::Name, 0);
                    let folders = folders.iter().flat_map(|g| &g.files).map(|i| &self.entries[*i]);
                    rows.extend(folders.map(|e| (steps.len(), e.name.clone(), Place::Folder(e.path.clone()), false)));
                }
                for (n, (deep, name, place, here)) in rows.into_iter().enumerate() {
                    let b = rect(x, y - 9.0, area.width(), 18.0);
                    if b.intersects(&area) {
                        let r = look::press(ui, Id::new(("folder", n)), &name, b);
                        if r.hovered || here {
                            ui.painter().fill(b, 3.0, LIGHT.alpha(if here { 0.3 } else { 0.15 }));
                        }
                        let x = x + 3.0 + 9.0 * deep.min(8) as f32;
                        self.part(ui, rect(316.0, 119.0, 22.0, 22.0), rect(x, y - 8.0, 16.0, 16.0));
                        let l = look::fit(ui, &name, &TextStyle::new(10.8), area.max.x - x - 21.0);
                        ui.painter().text(vec2(x + 20.0, (y - l.size.y / 2.0).round()), &l, if here { DEEP } else { GREY });
                        if r.clicked && !here {
                            acts.push(Act::Go(place));
                        }
                    }
                    y += 19.0;
                }
                self.folded(ui, f, &mut y);
            }
        } else if self.documents() {
            y = self.left_of_documents(ui, x, y, acts);
        } else if self.pictures() || self.place == Place::Albums(None) {
            y = self.left_of_pictures(ui, x, y, acts);
        } else if self.music() {
            y = self.left_of_music(ui, x, y, acts);
        } else if self.mail() {
            y = self.left_of_mail(ui, x, y, acts);
        } else if self.contacts() {
            y = self.left_of_people(ui, x, y, acts);
        } else if self.place == Place::Panel {
            y = self.left_of_panel(ui, x, y, acts);
        } else if matches!(self.place, Place::Programs(_)) {
            y = self.left_of_programs(ui, x, y, acts);
        } else {
            if let Some(f) = self.unfold(ui, "view ", "tasks", 16.5, x, &mut y) {
                y += 23.0;
                let here = self.folder().is_some();
                let mut tasks: Vec<(&str, f32, Act)> = match self.chosen.len() {
                    0 if here => vec![
                        ("Make a new folder", 398.0, Act::NewFolder),
                        ("Paste what I copied", 0.0, Act::Paste),
                        ("Add to favorites", 0.0, Act::Favorite),
                        ("Undo", 0.0, Act::Undo),
                    ],
                    0 => {
                        let mut t = vec![("Search again", 499.0, Act::Refresh), ("Save as a favorite", 0.0, Act::Favorite)];
                        if let Place::Find(None, Filter { text, .. }) = &self.place
                            && !text.is_empty()
                        {
                            t.push(("Look in my Mail", 0.0, Act::GoWith(Place::Mail, text.clone())));
                            t.push(("Look in the internet", 0.0, Act::Web(search::web(text))));
                        }
                        t
                    }
                    n => {
                        let mut t = vec![("Open", 316.0, Act::Open), ("Copy to\u{2026}", 0.0, Act::To { copy: true }), ("Move to\u{2026}", 0.0, Act::To { copy: false }), ("Delete", 0.0, Act::Verb("delete"))];
                        if n == 1 {
                            t.insert(1, ("Rename", 0.0, Act::Rename));
                        }
                        t.push(("Properties", 653.0, Act::Verb("properties")));
                        t
                    }
                };
                tasks.retain(|t| !matches!(t.2, Act::Undo) || self.can_undo());
                if self.folder().is_some_and(|f| self.known("my Documents") == Some(f)) {
                    tasks.insert(0, ("View by project", 568.0, Act::Go(Place::Documents)));
                }
                if self.folder().is_some_and(|f| self.known("my Pictures") == Some(f)) {
                    tasks.insert(0, ("View by day", 568.0, Act::Go(Place::Pictures)));
                }
                if self.folder().is_some_and(|f| self.known("my Music") == Some(f)) {
                    tasks.insert(0, ("View as albums", 568.0, Act::Go(Place::Music)));
                }
                let before = ui.opacity;
                ui.opacity *= self.fresh(ui.ctx, Id::new("tasks"), self.chosen.len().min(2));
                for (name, icon, act) in tasks {
                    let l = ui.layout_text(name, &TextStyle::new(10.8));
                    let r = look::press(ui, Id::new(("task", name)), name, rect(x, y - 9.0, 24.0 + l.size.x, 18.0));
                    if icon > 0.0 {
                        self.part(ui, rect(icon, 118.0, 22.0, 24.0), rect(x - 1.0, y - 9.5, 17.4, 19.0));
                    }
                    ui.painter().text(vec2(x + 22.0, (y - l.size.y / 2.0).round()), &l, if r.hovered { DEEP } else { GREY });
                    ui.focus_ring(r.id, r.rect, 3.0);
                    if r.clicked {
                        acts.push(act);
                    }
                    y += 21.0;
                }
                ui.opacity = before;
                self.folded(ui, f, &mut y);
            }
            y += 14.0;
            if let Some(f) = self.unfold(ui, "filter ", "results", 16.5, x, &mut y) {
                y += 24.0;
                let grey = |ui: &mut Ui, text: &str, y: f32| look::line(ui, text, 10.8, Weight::Regular, GREY, x + 4.0, y);
                let filter = self.filter.clone();
                self.choose_kind(ui, x, y, &Kind::ALL, acts);
                y += 46.0;
                self.choose_date(ui, x, y, acts);
                y += 46.0;
                grey(ui, "File name:", y);
                y += 17.0;
                acts.extend(letters(ui, x + 4.0, y, filter.letters).map(|l| Act::Filter(Filter { letters: l, ..filter.clone() })));
                y += 22.0;
                grey(ui, "Results containing:", y);
                let r = self.field(ui, x, y + 11.0, 130.0);
                let mut text = filter.text.clone();
                self.edit(ui, "filter", &mut text, "type here", r, 10.8, 0);
                y += 46.0;
                if text != filter.text {
                    acts.push(Act::Filter(Filter { text, ..filter }));
                } else if filter != Filter::default() {
                    if link(ui, Id::new("everything"), "show ", "everything", x + 4.0, y, false).0 {
                        acts.push(Act::Filter(Filter::default()));
                    }
                    y += 18.0;
                }
                self.folded(ui, f, &mut y);
            }
        }
        (ui.clip, ui.opacity) = (whole, opacity);
        let most = (y - top - area.height()).max(0.0);
        let to = (self.scroll_left - ui.scroll_wheel(Id::new("wheel left"), area, false, true).y).clamp(0.0, most);
        if to != self.scroll_left {
            self.scroll_left = to;
            ui.ctx.request_repaint();
        }
    }

    /// The menu for the type of the files.
    fn choose_kind(&self, ui: &mut Ui, x: f32, y: f32, kinds: &[Kind], acts: &mut Vec<Act>) {
        let filter = self.filter.clone();
        look::line(ui, "Type:", 10.8, Weight::Regular, GREY, x + 4.0, y);
        if let Some(at) = self.dropdown(ui, "Type", filter.kind.map_or("any type", |k| k.word(2)), x, y + 10.0) {
            let one = |name: &str, kind: Option<Kind>| Item { on: filter.kind == kind, ..item(name, Act::Filter(Filter { kind, ..filter.clone() })) };
            let mut items = vec![one("any type", None), split()];
            items.extend(kinds.iter().map(|&k| one(k.word(2), Some(k))));
            acts.push(Act::Menu(at, items));
        }
    }

    /// The menu for when they changed.
    fn choose_date(&self, ui: &mut Ui, x: f32, y: f32, acts: &mut Vec<Act>) {
        let filter = self.filter.clone();
        look::line(ui, "Date:", 10.8, Weight::Regular, GREY, x + 4.0, y);
        if let Some(at) = self.dropdown(ui, "Date", &filter.when.word(), x, y + 10.0) {
            let one = |when: When| Item { on: filter.when == when, ..item(&when.word(), Act::Filter(Filter { when, ..filter.clone() })) };
            let year = shelf::date(shelf::now()).wYear;
            let mut items = vec![one(When::Any), split(), one(When::Days(1)), one(When::Days(7)), one(When::Days(30)), split()];
            items.extend((0..5).map(|n| one(When::Year(year - n))));
            acts.push(Act::Menu(at, items));
        }
    }

    /// Words with an arrow above the list, which open a menu.
    fn choice(&self, ui: &mut Ui, x: f32, y: f32, word: &str, value: &str) -> Option<Vec2> {
        let style = TextStyle::new(10.9);
        let (a, b) = (ui.layout_text(&format!("{word} "), &style), ui.layout_text(value, &style));
        let r = look::press(ui, Id::new(("choice", word)), &format!("{word} {value}"), rect(x - 3.0, y - 9.0, a.size.x + b.size.x + 18.0, 18.0));
        let top = (y - a.size.y / 2.0).round();
        ui.painter().text(vec2(x, top), &a, if r.hovered { DEEP } else { NAME });
        ui.painter().text(vec2(x + a.size.x, top), &b, Color::hex(0x549EF9));
        self.list_part(ui, rect(256.0, 365.0, 11.0, 10.0), rect(x + a.size.x + b.size.x + 3.0, y - 1.0, 11.0, 10.0));
        ui.focus_ring(r.id, r.rect, 3.0);
        r.clicked.then_some(vec2(x - 3.0, y + 10.0))
    }

    /// The line above the files: how they are grouped, sorted and shown.
    fn choices(&mut self, ui: &mut Ui, x: f32, y: f32, room: f32, acts: &mut Vec<Act>) {
        // Where the last two choices begin.
        let album = self.album().is_some();
        let (view, s) = if album { (x + 7.0, x - 208.0) } else if self.pictures() { (x + 247.0, x + 32.0) } else { (x + 210.0, x) };
        if album {
            // Its pictures are in the order that the user gave them.
        } else if self.pictures() {
            use rolls::Span;
            let sort = self.pics.sort;
            // One folder has no albums in it, and an album is made of single pictures.
            let whole = self.place == Place::Pictures && !self.makes();
            let span = if self.pics.span == Span::Album && !whole { Span::Day } else { self.pics.span };
            let word = |s: Span| match s {
                Span::Day => "by day",
                Span::Month => "by month",
                Span::Album => "by album",
            };
            if let Some(at) = self.choice(ui, x + 7.0, y, "Group", word(span)) {
                let all = [Span::Day, Span::Month, Span::Album].into_iter().filter(|s| whole || *s != Span::Album);
                acts.push(Act::Menu(at, all.map(|s| Item { on: s == span, ..item(word(s), Act::Arrange(s, sort)) }).collect()));
            }
            let name = |b: By| format!("by {}", if b == By::Date { "time taken" } else { b.word() });
            if let Some(at) = self.choice(ui, x + 108.0, y, "Arrange", &name(sort)) {
                acts.push(Act::Menu(at, [By::Date, By::Name, By::Size].map(|b| Item { on: b == sort, ..item(&name(b), Act::Arrange(span, b)) }).into()));
            }
        } else if self.music() {
            let (group, sort) = (self.tunes.group, self.tunes.sort);
            let name = |g: Option<songs::Order>| g.map_or("by none", songs::Order::word);
            if let Some(at) = self.choice(ui, x + 7.0, y, "Group", name(group)) {
                let all = [None, Some(songs::Order::Name), Some(songs::Order::Artist)];
                acts.push(Act::Menu(at, all.map(|g| Item { on: g == group, ..item(name(g), Act::Music(music::Do::Group(g))) }).into()));
            }
            // The others have an order of their own.
            if !matches!(self.tunes.view, songs::View::Added | songs::View::Played | songs::View::Often)
                && let Some(at) = self.choice(ui, x + 113.0, y, "Sort", sort.word())
            {
                acts.push(Act::Menu(at, songs::Order::ALL.map(|o| Item { on: o == sort, ..item(o.word(), Act::Music(music::Do::Sort(o))) }).into()));
            }
        } else {
            let documents = self.documents();
            let (group, sort) = if documents { (self.docs.group, self.docs.sort) } else { (self.group, self.sort) };
            let first = if documents { By::Folder } else { By::None };
            if let Some(at) = self.choice(ui, x + 7.0, y, "Group", &format!("by {}", group.word())) {
                acts.push(Act::Menu(at, By::ALL.map(|b| if b == By::None { first } else { b }).map(|b| Item { on: b == group, ..item(&format!("by {}", b.word()), Act::GroupBy(b)) }).into()));
            }
            if let Some(at) = self.choice(ui, x + 113.0, y, "Sort", &format!("by {}", sort.word())) {
                acts.push(Act::Menu(at, By::ALL[1..].iter().map(|b| Item { on: *b == sort, ..item(&format!("by {}", b.word()), Act::SortBy(*b)) }).collect()));
            }
        }
        if !self.by_album()
            && let Some(at) = self.choice(ui, view, y, "View", if self.listed() { "details" } else { "pictures" })
        {
            let one = |name: &str, d: bool| Item { on: d == self.listed(), ..item(name, Act::Details(d)) };
            acts.push(Act::Menu(at, vec![one("pictures", false), one("details", true)]));
        }
        let (x, room) = (s, room - (s - x));
        if room > 385.0 {
            look::line(ui, "Size", 10.9, Weight::Regular, NAME, x + 304.0, y - 1.0);
            self.list_part(ui, rect(503.0, 361.0, 49.0, 10.0), rect(x + 327.0, y - 6.0, 49.0, 10.0));
            let b = rect(x + 322.0, y - 9.0, 60.0, 19.0);
            let r = ui.interact(Id::new("size"), b, Sense::Drag);
            if let Some(n) = ui.access(r.id, Role::Slider, b) {
                n.label("Size");
            }
            if let Some(p) = r.pointer.filter(|_| r.held) {
                let to = SIZES.0 + ((p.x - x - 328.0) / 47.0).clamp(0.0, 1.0) * (SIZES.1 - SIZES.0);
                if to.round() != self.size {
                    self.size = to.round();
                    ui.ctx.request_repaint();
                }
            }
            let at = x + 328.0 + (self.size - SIZES.0) / (SIZES.1 - SIZES.0) * 47.0;
            self.list_part(ui, rect(521.5, 396.0, 18.0, 12.0), rect(at - 9.0, y - 1.0, 18.0, 12.0));
        }
    }

    /// The files in their groups.
    fn files(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        // Where everything goes, from the top of the list.
        let t = self.thumb();
        let icon = (t / 3.0).round().max(16.0);
        let listed = self.listed();
        let bare = self.pictures() && !listed;
        // The boxes around the groups of my Documents.
        let boxed = self.documents();
        let (wide, pitch) = if bare {
            (t + 12.0, vec2(t + 18.0, (t * 0.75).round() + 16.0))
        } else if listed { (area.width() - if boxed { 18.0 } else { 0.0 }, vec2(area.width(), icon + 6.0)) } else { (t.max(50.0) + 15.0, vec2(t.max(50.0) + 22.0, t + 47.0)) };
        let inset = if boxed { 7.0 } else { 0.0 };
        let columns = ((area.width() + 7.0 - 2.0 * inset) / pitch.x).floor().max(1.0) as usize;
        self.docs.row = if listed { 5 } else { columns };
        // One that was hidden and is now to be seen.
        if self.follow
            && boxed
            && let Some(g) = self.last.as_ref().and_then(|p| self.groups.iter().find(|g| g.files.iter().any(|i| self.entries[*i].path == *p)))
            && !self.seen(g).iter().any(|i| Some(&self.entries[*i].path) == self.last.as_ref())
        {
            self.closed.insert(g.what.clone());
        }
        // Where each begins, which it is, and how high its box is.
        let mut heads: Vec<(f32, usize, f32)> = Vec::new();
        let mut cells: Vec<(Rect, usize)> = Vec::new();
        let mut y = 0.0;
        for (g, group) in self.groups.iter().enumerate() {
            if group.what.is_empty() {
                y += 1.0;
            } else {
                heads.push((y, g, 0.0));
                y += 31.0;
            }
            let seen = self.seen(group);
            if !seen.is_empty() {
                for (n, i) in seen.iter().enumerate() {
                    let at = vec2(inset + (n % columns) as f32 * pitch.x, y + (n / columns) as f32 * pitch.y);
                    cells.push((Rect::from_min_size(at, vec2(wide, pitch.y - if listed { 0.0 } else if bare { 4.0 } else { 12.0 })), *i));
                }
                y += seen.len().div_ceil(columns) as f32 * pitch.y + 8.0;
            }
            if let (true, Some(h)) = (boxed, heads.last_mut()) {
                h.2 = y - h.0 - 6.0;
                y += 4.0;
            }
        }
        let height = y + 20.0;
        if let Some(s) = self.return_to.take_if(|_| !self.busy) {
            self.scroll = s;
        }

        self.move_by_keys(ui, &cells, columns);
        if std::mem::take(&mut self.follow)
            && let Some((r, _)) = self.last.as_ref().and_then(|p| cells.iter().find(|c| self.entries[c.1].path == *p))
        {
            self.scroll = self.scroll.min(r.min.y - 4.0).max(r.max.y + 4.0 - area.height()).max(0.0);
        }

        let (whole, opacity, time) = (ui.clip, ui.opacity, ui.ctx.time);
        ui.clip = area;
        let move_by = vec2(area.min.x, area.min.y - self.scroll);
        let names: Vec<&str> = heads.iter().map(|h| &self.groups[h.1].what[..]).collect();
        let numbers: Vec<usize> = cells.iter().map(|c| c.1).collect();
        let order = moves::hash((columns, listed, names, &numbers));
        self.moves.at = area.min;
        self.moves.follow(order, time, self.still, &self.entries, || numbers.iter().copied().collect());
        if self.moves.glides() {
            ui.ctx.request_repaint();
        }
        let row = |y: f32| (y - area.min.y) / area.height();
        let mods = ui.ctx.input.modifiers;
        let back = ui.interact(Id::new("back of list"), area, Sense::Drag);
        if back.pressed {
            if !mods.command && !mods.shift {
                self.chosen.clear();
            }
            self.lasso = Some(self.chosen.clone());
        }
        if back.secondary_clicked {
            self.chosen.clear();
            self.popup_at(ui.ctx);
        }

        // What is gone stays for a moment where it was.
        let rest = self.moves.rest(time);
        if rest > 0.0 {
            ui.ghost = true;
            for (path, i, (b, a)) in self.moves.gone.clone() {
                ui.opacity = opacity * a * rest;
                let b = b.translate(area.min);
                match i.filter(|i| self.entries.get(*i).is_some_and(|e| e.path == path)) {
                    Some(i) => _ = self.one(ui, b, i, icon, acts),
                    None => {
                        if let Some(changed) = self.images.get(&path).map(|s| s.changed) {
                            self.small(ui, &path, changed, if bare { b.shrink(6.0) } else { rect(b.center().x - t / 2.0, b.min.y + 6.0, t, t) });
                        }
                    }
                }
            }
            ui.ghost = false;
        }

        let mut drawn = HashMap::new();
        for (y, g, high) in heads {
            let to = rect(area.min.x, move_by.y + y, area.width() - 4.0, high.max(26.0));
            let (r, level) = self.moves.head(&self.groups[g].what, to, row(to.min.y), time);
            ui.opacity = opacity * level;
            let b = rect(r.min.x, r.min.y, to.width(), 26.0);
            let whole = rect(b.min.x + 0.5, b.min.y + 0.5, b.width() - 1.0, r.height());
            if boxed && whole.intersects(&area) {
                let mut p = ui.painter();
                p.gradient(whole, 6.0, Color::hex(0xC9DDF6).alpha(0.75), Color::hex(0xDCE8F7).alpha(0.35), vec2(0.0, 1.0));
                p.stroke(whole, 6.0, 1.0, Color::hex(0x8DB6E8).alpha(0.8));
            }
            if !b.intersects(&area) {
                continue;
            }
            let (what, n) = (self.groups[g].what.clone(), self.groups[g].files.len());
            drawn.insert(what.clone(), (r.translate(-area.min), level));
            let folded = self.closed.contains(&what);
            let r = look::press(ui, Id::new(("group", g)), &format!("{n} {what}"), b);
            let c = b.min.y + 12.0;
            let mut p = ui.painter();
            if !boxed {
                p.gradient(b, 5.0, Color::white(0.75), Color::white(0.0), vec2(0.0, 1.0));
                p.fill(rect(b.min.x + 5.0, b.min.y, b.width() - 10.0, 1.0), 0.0, LIGHT.alpha(if r.hovered { 0.9 } else { 0.5 }));
            }
            // A group with one row has nothing more to show.
            let more = !boxed || n > self.docs.row;
            if boxed {
                let words = if !more { "" } else if folded { "show less" } else { "show all" };
                let l = ui.layout_text(words, &TextStyle::new(9.8));
                ui.painter().text(vec2(b.max.x - 30.0 - l.size.x, (c - l.size.y / 2.0).round()), &l, if r.hovered { DEEP } else { GREY });
                if self.docs.group == By::Folder {
                    let l = look::fit(ui, &what, &TextStyle::new(12.6), b.width() - 190.0);
                    ui.painter().text(vec2(b.min.x + 11.0, (c - l.size.y / 2.0).round()), &l, NAME);
                    let words = format!("{n} {}", if n == 1 { "document" } else { "documents" });
                    look::line(ui, &words, 9.8, Weight::Regular, LIGHT, b.min.x + 19.0 + l.size.x, c + 1.0);
                } else {
                    two(ui, &format!("{n} "), &what, 12.6, b.min.x + 11.0, c);
                }
            } else if self.pictures() {
                // The day in front, then the folder.
                let (day, folder) = what.split_once(" | ").unwrap_or((&what, ""));
                let w = look::line(ui, day, 12.0, Weight::Medium, DEEP, b.min.x + 8.0, c);
                let more = if folder.is_empty() { format!("  |  {n} {}", if n == 1 { "item" } else { "items" }) } else { format!("  |  {folder}") };
                let l = look::fit(ui, &more, &TextStyle::new(12.0), b.width() - w - 44.0);
                ui.painter().text(vec2(b.min.x + 8.0 + w, (c - l.size.y / 2.0).round()), &l, LIGHT);
            } else {
                two(ui, &format!("{n} "), &what, 15.5, b.min.x + 8.0, c);
            }
            let mut from = rect(23.0, 120.0, 21.0, 21.0);
            if folded {
                (from.min.y, from.max.y) = (from.max.y - 1.0, from.min.y - 1.0);
            }
            if more {
                self.part(ui, from, rect(b.max.x - 24.0, c - 8.0, 17.0, 17.0));
            }
            ui.focus_ring(r.id, b, 5.0);
            if r.clicked && more && !self.closed.remove(&what) {
                self.closed.insert(what);
            }
        }
        (self.moves.heads, ui.opacity) = (drawn, opacity);

        let frame = self.lasso.as_ref().filter(|_| back.held).and(back.pointer).map(|p| {
            let a = ui.ctx.input.press_origin;
            Rect { min: a.min(p), max: a.max(p) }
        });
        if !back.held {
            self.lasso = None;
        }
        if let (Some(f), Some(before)) = (frame.filter(|f| f.width() + f.height() > 6.0), &self.lasso) {
            let caught = cells.iter().filter(|c| c.0.translate(move_by).intersects(&f)).map(|c| self.entries[c.1].path.clone());
            self.chosen = before.iter().cloned().chain(caught).collect();
        }

        let (mut clicked, mut under, mut drawn) = (None, None, HashMap::new());
        for (cell, i) in &cells {
            let to = cell.translate(move_by);
            let path = &self.entries[*i].path;
            if !to.intersects(&area) && !self.moves.was(path) {
                continue;
            }
            let (mut b, level) = self.moves.file(path, to, row(to.min.y), time);
            if !bare {
                b.max = b.min + to.size();
            }
            if b.intersects(&area) {
                drawn.insert(path.clone(), (b.translate(-area.min), level));
                ui.opacity = opacity * level;
                let r = self.one(ui, b, *i, icon, acts);
                if r.hovered {
                    under = Some((*i, b));
                }
                if r.clicked || r.secondary_clicked {
                    clicked = Some((*i, r));
                }
            }
        }
        (self.moves.files, ui.opacity) = (drawn, opacity);
        if let Some((i, r)) = clicked {
            if r.secondary_clicked {
                if !self.chosen.contains(&self.entries[i].path) {
                    self.choose_only(self.entries[i].path.clone());
                }
                self.popup_at(ui.ctx);
            } else if self.makes() {
                acts.push(Act::Pics(albums::Do::Pick(self.entries[i].path.clone())));
            } else if r.double_clicked && !mods.command && !mods.shift {
                acts.push(Act::Open);
            } else {
                self.choose(i, mods.shift, mods.command);
            }
            ui.ctx.request_repaint();
        }
        if let Some(f) = frame.filter(|f| f.width() + f.height() > 6.0) {
            ui.painter().fill(f, 0.0, LIGHT.alpha(0.2));
            ui.painter().stroke(f, 0.0, 1.0, LIGHT.alpha(0.8));
        }

        let message = match (&self.error, self.busy) {
            (Some(e), _) => Some(e.clone()),
            (_, true) if self.groups.is_empty() => Some("Looking\u{2026}".into()),
            _ if self.groups.is_empty() && self.filter != Filter::default() => Some("Nothing here fits the filter.".into()),
            _ if self.groups.is_empty() && matches!(self.place, Place::Find(..)) => Some("No files were found.".into()),
            _ if self.groups.is_empty() && self.documents() => Some("Documents that you keep in my Documents are shown here. \u{201c}New Document\u{201d} makes one.".into()),
            _ if self.groups.is_empty() && self.album().is_some() => Some("The pictures of this album are not in my Pictures or my Videos any more.".into()),
            _ if self.groups.is_empty() && self.pictures() => Some("Pictures and videos that you keep in my Pictures and my Videos are shown here.".into()),
            _ if self.groups.is_empty() && self.music() => Some(self.no_music().into()),
            _ if self.groups.is_empty() => Some("This folder is empty.".into()),
            _ => None,
        };
        if let Some(m) = message {
            let l = ui.layout_text(&m, &TextStyle::new(12.0).wrap(area.width() - 20.0));
            ui.painter().text(area.min + vec2(8.0, 12.0), &l, GREY);
        }
        ui.clip = whole;
        if let Some(a) = self.art {
            window::bar(ui, a[4], 0, bar, area, (area.min.y + 4.0, area.max.y - 40.0), height, &mut self.scroll);
        }
        let small = bare && self.pics.span == rolls::Span::Month && !self.makes() && self.menu.is_none() && self.lasso.is_none() && !self.moves.glides();
        self.larger(ui, area, under.filter(|_| small));
    }

    fn popup_at(&mut self, ctx: &mut Context) {
        let p = ctx.pointer_or(Vec2::ZERO) * desk::scale();
        self.popup = Some((p.x as i32, p.y as i32));
        ctx.request_repaint();
    }

    /// One file of the list.
    fn one(&mut self, ui: &mut Ui, b: Rect, i: usize, icon: f32, acts: &mut Vec<Act>) -> Response {
        let Entry { path, name, changed, kind, size, .. } = self.entries[i].clone();
        let r = ui.interact(Id::new(("file", &path)), b, Sense::Press);
        if let Some(n) = ui.access(r.id, Role::Button, b) {
            n.label(&name);
        }
        let chosen = self.chosen.contains(&path);
        let level = self.level(ui.ctx, r.id, if chosen { 1.0 } else if r.hovered { 0.4 } else { 0.0 });
        if level > 0.0 && self.listed() {
            ui.painter().gradient(b, 2.5, Color::hex(0x8FC4E8).alpha(0.75 * level), Color::hex(0x8FC4E8).alpha(0.2 * level), vec2(0.0, 1.0));
            ui.painter().stroke(b.shrink(0.5), 2.5, 1.0, Color::hex(0x3271A1).alpha(0.55 * level));
        } else if level > 0.0 {
            let Some(a) = self.art else { return r };
            // The corners and the shine keep their size, as far as there is room.
            let cut = vec2(8.0f32.min(b.width() / 2.0), 8.0f32.min(b.height() / 2.0));
            let (from, tint) = (rect(176.0, 379.0, 66.0, 86.0), Color::white(level));
            for (x0, x1, u0, u1) in [(b.min.x, b.min.x + cut.x, 0.0, 8.0), (b.min.x + cut.x, b.max.x - cut.x, 8.0, 58.0), (b.max.x - cut.x, b.max.x, 58.0, 66.0)] {
                for (y0, y1, v0, v1) in [(b.min.y, b.min.y + cut.y, 0.0, 8.0), (b.min.y + cut.y, b.max.y - cut.y, 8.0, 78.0), (b.max.y - cut.y, b.max.y, 78.0, 86.0)] {
                    let at = |x: f32, y: f32| vec2((from.min.x + x) / LIST.x, (from.min.y + y) / LIST.y);
                    ui.painter().image(Rect { min: vec2(x0, y0), max: vec2(x1, y1) }, 0.0, a[2], Rect { min: at(u0, v0), max: at(u1, v1) }, tint);
                }
            }
        }
        let renames = self.renames.as_ref().is_some_and(|r| r.0 == path);
        let place = if self.listed() {
            let c = b.center().y;
            let to = rect(b.min.x + 6.0, c - icon / 2.0, icon, icon);
            if self.music() {
                self.small_cover(ui, i, to);
            } else {
                self.small(ui, &path, changed, to);
                self.tick_of(ui, &path, vec2(b.min.x + 1.0, c - 7.0), r.hovered);
            }
            // The name gets what the other columns leave.
            let x = b.min.x + icon + 13.0;
            let columns = if b.width() > 430.0 { 330.0 } else { 0.0 };
            let l = look::fit(ui, &name, &TextStyle::new(10.9), b.max.x - columns - x - 6.0);
            if !renames {
                ui.painter().text(vec2(x, (c - l.size.y / 2.0).round()), &l, if self.plays_now(&path) { LIGHT } else { Color::BLACK });
            }
            if columns > 0.0 && self.music() {
                for (text, (at, room)) in self.columns(i).into_iter().zip([(324.0, 140.0), (178.0, 126.0), (46.0, 40.0)]) {
                    let l = look::fit(ui, &text, &TextStyle::new(10.5), room);
                    ui.painter().text(vec2(b.max.x - at, (c - l.size.y / 2.0).round()), &l, GREY);
                }
            } else if columns > 0.0 {
                let ending = if kind == Kind::Folder { "/".into() } else { name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase()) };
                let known = self.types.entry(ending).or_insert_with(|| shell::type_name(&name, kind == Kind::Folder)).clone();
                let size = if kind == Kind::Folder { String::new() } else { shelf::size(size) };
                for (text, at, room) in [(when(changed), 324.0, 118.0), (known, 200.0, 126.0), (size, 68.0, 62.0)] {
                    let l = look::fit(ui, &text, &TextStyle::new(10.5), room);
                    ui.painter().text(vec2(b.max.x - at, (c - l.size.y / 2.0).round()), &l, GREY);
                }
            }
            rect(x - 5.0, c - 9.0, b.max.x - columns - x, 18.0)
        } else if self.pictures() {
            let drawn = self.small(ui, &path, changed, b.shrink(6.0));
            if let (Kind::Video, Some(r)) = (kind, drawn) {
                pictures::film(ui, r);
            }
            self.tick_of(ui, &path, drawn.map_or(b.min + Vec2::splat(6.0), |d| d.min), r.hovered);
            rect(b.min.x, b.max.y - 19.0, b.width().max(150.0), 18.0)
        } else {
            let t = self.thumb();
            let to = rect(b.center().x - t / 2.0, b.min.y + 6.0, t, t);
            if self.music() {
                let cover = self.small_cover(ui, i, to);
                self.plate(ui, cover, size as usize);
            } else if self.documents() {
                let e = self.entries[i].clone();
                self.sheet(ui, &e, to);
            } else {
                self.small(ui, &path, changed, to);
            }
            let style = TextStyle::new(10.6).wrap(b.width() - 4.0).align(rust_glass::text::TextAlign::Center);
            // The covers of the design have names of three lines.
            let lines = if self.music() { 4.0 } else { 3.0 };
            let l = look::shorten(ui, &name, &style, |l| l.size.y < 10.6 * lines);
            if !renames {
                ui.painter().text(vec2(b.min.x + 2.0, b.min.y + t + 7.0), &l, NAME);
            }
            rect(b.min.x - 3.0, b.min.y + t + 6.0, b.width() + 6.0, 18.0)
        };
        if renames && let Some((path, mut text)) = self.renames.take() {
            ui.painter().fill(place, 2.0, Color::WHITE);
            ui.painter().stroke(place, 2.0, 1.0, LIGHT);
            let stem = if kind == Kind::Folder { text.len() } else { text.rfind('.').filter(|i| *i > 0).unwrap_or(text.len()) };
            let escape = ui.ctx.input.keys.iter().any(|k| k.0 == Key::Escape);
            let (enter, r) = self.edit(ui, "rename", &mut text, "", place.shrink2(vec2(2.0, 0.0)), 10.6, stem);
            let has = self.focus == Some("rename") || ui.ctx.has_focus(r.id);
            if has && !enter && !escape {
                self.renames = Some((path, text));
            } else if !escape && path.file_name().is_none_or(|n| *n != *text) {
                // A click elsewhere keeps the new name, as in Windows.
                if shelf::allowed(&text) {
                    let to = path.with_file_name(&text);
                    self.moves.renamed = Some((path.clone(), to.clone()));
                    self.work(Job::Rename(path, text));
                    self.chosen = [to.clone()].into();
                    self.last = Some(to);
                } else {
                    self.renames = Some((path, text));
                    self.focus = Some("rename");
                    acts.push(Act::Menu(place.min + vec2(0.0, 20.0), vec![maybe("A name can't be empty or have \\ / : * ? \" < > |", false, Act::Up)]));
                }
            }
        }
        r
    }

    /// Arrow keys and letters choose files.
    fn move_by_keys(&mut self, ui: &mut Ui, cells: &[(Rect, usize)], columns: usize) {
        if self.typing || self.menu.is_some() || cells.is_empty() {
            return;
        }
        let at = self.last.as_ref().and_then(|p| cells.iter().position(|c| self.entries[c.1].path == *p));
        let mods = ui.ctx.input.modifiers;
        let mut to = None;
        for (key, _) in &ui.ctx.input.keys {
            if mods.alt {
                continue;
            }
            // To the nearest file in the next row, for groups end in the middle of one.
            let row = |down: bool| {
                let from = at.map(|i| cells[i].0)?;
                let beyond = |r: &Rect| if down { r.min.y > from.min.y + 1.0 } else { r.min.y < from.min.y - 1.0 };
                let far = |r: &Rect| ((r.min.y - from.min.y).abs() * 100.0 + (r.min.x - from.min.x).abs()) as i64;
                (0..cells.len()).filter(|i| beyond(&cells[*i].0)).min_by_key(|i| far(&cells[*i].0)).or(at)
            };
            let last = cells.len() - 1;
            to = match key {
                Key::Left => Some(at.map_or(0, |i| i.saturating_sub(1))),
                Key::Right => Some(at.map_or(0, |i| (i + 1).min(last))),
                Key::Up => row(false).or(Some(0)),
                Key::Down => row(true).or(Some(0)),
                Key::PageUp => Some(at.unwrap_or(0).saturating_sub(columns * 4)),
                Key::PageDown => Some((at.unwrap_or(0) + columns * 4).min(last)),
                Key::Home => Some(0),
                Key::End => Some(last),
                _ => to,
            };
        }
        let text = std::mem::take(&mut ui.ctx.input.text);
        if !text.trim().is_empty() || (!text.is_empty() && !self.typed.0.is_empty()) {
            if ui.ctx.time - self.typed.1 > 1.0 {
                self.typed.0.clear();
            }
            self.typed.0 += &text.to_lowercase();
            self.typed.1 = ui.ctx.time;
            let starts = |c: &(Rect, usize)| self.entries[c.1].name.to_lowercase().starts_with(&self.typed.0);
            to = cells.iter().position(starts).or(to);
        }
        if let Some(i) = to {
            self.choose(cells[i].1, mods.shift, false);
            self.follow = true;
            ui.ctx.request_repaint();
        }
    }

    /// What is chosen, large.
    fn preview_pane(&mut self, ui: &mut Ui, area: Rect) {
        ui.painter().fill(rect(area.min.x, area.min.y + 8.0, 1.0, area.height() - 40.0), 0.0, LIGHT.alpha(0.4));
        let x = area.min.x + 14.0;
        let room = area.width() - 24.0;
        let chosen: Vec<Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).cloned().collect();
        ui.opacity *= self.fresh(ui.ctx, Id::new("preview"), (chosen.len(), chosen.first().map(|e| &e.path)));
        let mut y = area.min.y + 16.0;
        let lines = match &chosen[..] {
            [] => vec![("Choose a file to see it here.".into(), GREY, 10.8)],
            [e] => {
                self.small(ui, &e.path, e.changed, rect(x, y, room, room));
                y += room + 14.0;
                let folder = e.kind == Kind::Folder;
                let mut all = vec![(e.name.clone(), DEEP, 13.0), (shell::type_name(&e.name, folder), GREY, 10.8)];
                if !folder {
                    all.push((shelf::size(e.size), GREY, 10.8));
                }
                all.push((format!("Changed {}", when(e.changed)), GREY, 10.8));
                if matches!(self.place, Place::Find(..)) {
                    all.push((format!("In {}", e.path.parent().unwrap_or(&e.path).display()), GREY, 10.8));
                }
                all
            }
            many => {
                let all: u64 = many.iter().map(|e| e.size).sum();
                vec![(format!("{} items", many.len()), DEEP, 13.0), (format!("{} without what is in folders", shelf::size(all)), GREY, 10.8)]
            }
        };
        for (text, color, size) in lines {
            let l = ui.layout_text(&text, &TextStyle::new(size).weight(Weight::Medium).wrap(room));
            ui.painter().text(vec2(x, y), &l, color);
            y += l.size.y + 5.0;
        }
    }

    /// The page "my Stuff".
    fn stuff(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        let whole = ui.clip;
        ui.clip = area;
        let top = area.min.y - self.scroll;
        // As the page opens, the laptop glides in, and the groups follow one after another.
        let (off, opacity) = (std::cell::Cell::new(Vec2::ZERO), ui.opacity);
        let come = |s: &mut Self, ui: &mut Ui, later: f64, from: Vec2| {
            let t = s.arrives(ui.ctx, later);
            off.set(from * (1.0 - t));
            ui.opacity = opacity * t;
        };
        // The places are those of the original, whose page starts at 106.
        let at = |x: f32, y: f32| vec2(area.min.x + x - 22.0, top + y - 106.0) + off.get();
        let grey = |ui: &mut Ui, text: &str, x: f32, y: f32| look::line(ui, text, 10.8, Weight::Regular, GREY, at(x, y).x, at(x, y).y);
        let find = |filter: Filter| Act::Go(Place::Find(None, filter));

        come(self, ui, 0.06, vec2(-18.0, 0.0));
        let h = at(49.0, 147.0);
        let w = two(ui, "find all ", "your files", 16.5, h.x, h.y);
        look::line(ui, " by:", 16.5, Weight::Regular, LIGHT, h.x + w, h.y);
        grey(ui, "Type of file:", 73.0, 182.0);
        for (n, (light, deep, kind)) in [
            ("all ", "Documents", Kind::Document),
            ("all ", "Spreadsheets", Kind::Spreadsheet),
            ("all ", "Presentations", Kind::Presentation),
            ("all ", "Pictures", Kind::Picture),
            ("all ", "Music", Kind::Music),
            ("all ", "Videos", Kind::Video),
        ]
        .into_iter()
        .enumerate()
        {
            let p = at(73.0, 199.0 + 16.0 * n as f32);
            if link(ui, Id::new(("kind", n)), light, deep, p.x, p.y, false).0 {
                acts.push(find(Filter { kind: Some(kind), ..Default::default() }));
            }
        }
        grey(ui, "File name starting with:", 73.0, 305.0);
        let p = at(73.0, 322.0);
        acts.extend(letters(ui, p.x, p.y, None).map(|l| find(Filter { letters: l, ..Default::default() })));
        grey(ui, "Date:", 73.0, 347.0);
        let year = shelf::date(shelf::now()).wYear;
        let mut x = 73.0;
        for y in year - 4..=year {
            let p = at(x, 364.0);
            let (clicked, w) = link(ui, Id::new(("year", y)), "", &y.to_string(), p.x, p.y, false);
            if clicked {
                acts.push(find(Filter { when: When::Year(y), ..Default::default() }));
            }
            x += w + 6.0;
            if y != year {
                x += grey(ui, "|", x, 364.0) + 6.0;
            }
        }
        grey(ui, "Search for a file called:", 73.0, 389.0);
        let p = at(73.0, 399.0);
        let r = self.field(ui, p.x, p.y, 152.0);
        let mut text = std::mem::take(&mut self.stuff_search);
        let (enter, _) = self.edit(ui, "stuff", &mut text, "", r, 10.8, 0);
        let go = look::press(ui, Id::new("search all"), "Search", rect(p.x + 157.0, p.y, 14.0, 19.0));
        // The small arrow of the original.
        for n in 0..5 {
            ui.painter().fill(rect(p.x + 161.0 + n as f32, p.y + 5.0 + n as f32, 1.0, 9.0 - 2.0 * n as f32), 0.0, if go.hovered { DEEP } else { LIGHT });
        }
        if (enter || go.clicked) && !text.trim().is_empty() {
            acts.push(find(Filter { text: text.trim().into(), ..Default::default() }));
        }
        self.stuff_search = text;

        come(self, ui, 0.0, vec2(70.0, 0.0));
        let h = at(342.0, 147.0);
        two(ui, "my ", "Computer", 16.5, h.x, h.y);
        self.old(ui, rect(0.0, 64.0, 190.0, 180.0), at(420.0, 172.0));
        for (n, (label, from, x, middle)) in [
            ("my Documents", rect(192.0, 64.0, 84.0, 78.0), 376.0, 421.0),
            ("my Pictures", rect(280.0, 64.0, 80.0, 78.0), 480.0, 521.0),
            ("my Music", rect(364.0, 64.0, 80.0, 78.0), 572.0, 612.0),
        ]
        .into_iter()
        .enumerate()
        {
            come(self, ui, 0.09 + 0.03 * n as f64, vec2(0.0, 18.0));
            let (to, middle) = (at(x, 362.0), at(middle, 449.0));
            let l = ui.layout_text(label, &TextStyle::new(10.8));
            let b = Rect { min: to, max: vec2(to.x + from.width(), middle.y + 9.0) };
            let r = look::press(ui, Id::new(("stack", label)), label, b);
            self.old(ui, from, to);
            ui.painter().text(vec2((middle.x - l.size.x / 2.0).round(), (middle.y - l.size.y / 2.0).round()), &l, if r.hovered { DEEP } else { GREY });
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.extend(self.known(label).map(|p| Act::Go(place_of(label, p))));
            }
        }

        come(self, ui, 0.17, vec2(0.0, 18.0));
        let h = at(342.0, 503.0);
        let w = look::line(ui, "Other ", 16.5, Weight::Regular, LIGHT, h.x, h.y);
        let w = w + look::line(ui, "places", 16.5, Weight::Medium, DEEP, h.x + w, h.y);
        look::line(ui, " you keep your files:", 16.5, Weight::Regular, LIGHT, h.x + w, h.y);
        let mut others: Vec<(String, String, PathBuf, Option<Sort>)> = Vec::new();
        for d in &self.drives {
            let free = d.free.map_or(String::new(), |f| format!("{} free", shelf::size(f)));
            others.push((d.name.clone(), free, d.path.clone(), Some(d.sort)));
        }
        for name in ["my Downloads", "my Videos", "my Desktop"] {
            others.extend(self.known(name).map(|p| (name.into(), String::new(), p.clone(), None)));
        }
        off.set(Vec2::ZERO);
        let start = at(346.0, 526.0);
        let columns = ((area.max.x - start.x) / 112.0).floor().max(1.0) as usize;
        let rows = others.len().div_ceil(columns);
        for (n, (name, note, path, sort)) in others.into_iter().enumerate() {
            come(self, ui, 0.18 + 0.01 * n.min(6) as f64, vec2(0.0, 18.0));
            let b = rect(start.x + (n % columns) as f32 * 112.0, start.y + (n / columns) as f32 * 92.0, 104.0, 84.0).translate(off.get());
            let r = look::press(ui, Id::new(("other", &path)), &name, b);
            let c = vec2(b.center().x, b.min.y + 25.0);
            match sort {
                Some(Sort::Disk | Sort::Removable) => self.list_part(ui, rect(612.0, 229.0, 48.0, 48.0), rect(c.x - 24.0, c.y - 24.0, 48.0, 48.0)),
                Some(Sort::Disc) => self.old(ui, rect(360.0, 150.0, 42.0, 40.0), c - vec2(21.0, 20.0)),
                Some(Sort::Network) => self.old(ui, rect(296.0, 150.0, 60.0, 62.0), c - vec2(30.0, 27.0)),
                None => _ = self.small(ui, &path, 0, rect(c.x - 20.0, c.y - 20.0, 40.0, 40.0)),
            }
            let l = look::fit(ui, &name, &TextStyle::new(10.8), 104.0);
            ui.painter().text(vec2((c.x - l.size.x / 2.0).round(), b.min.y + 51.0), &l, if r.hovered { DEEP } else { GREY });
            let l = ui.layout_text(&note, &TextStyle::new(10.0));
            ui.painter().text(vec2((c.x - l.size.x / 2.0).round(), b.min.y + 65.0), &l, LIGHT);
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(Act::Go(Place::Folder(path)));
            }
        }
        (ui.clip, ui.opacity) = (whole, opacity);
        let height = 526.0 - 106.0 + rows as f32 * 92.0 + 6.0;
        if height > area.height()
            && let Some(a) = self.art
        {
            window::bar(ui, a[4], 0, bar, area, (area.min.y + 38.0, area.max.y - 40.0), height, &mut self.scroll);
        } else {
            self.scroll = 0.0;
        }
    }

    /// The open menu, above everything else.
    fn menu(&mut self, ctx: &mut Context, screen: Rect, acts: &mut Vec<Act>) {
        let old = self.old_menu.take().filter(|m| !self.still && ctx.time < m.4 + 0.1);
        if let (Some((b, rows, chosen, scroll, since)), Some(paper)) = (old, self.paper) {
            let id = Id::new("the old menu");
            let layer = ctx.layer(id, Order::Popup);
            let mut ui = Ui::new(ctx, layer, id, screen);
            ui.opacity = 1.0 - ((ui.ctx.time - since) / 0.1) as f32;
            menus::draw(&mut ui, b, &rows, chosen, scroll, paper, None);
            ctx.request_repaint();
            self.old_menu = Some((b, rows, chosen, scroll, since));
        }
        let Some(mut m) = self.menu.take() else { return };
        let id = Id::new("the menu");
        let layer = ctx.layer(id, Order::Popup);
        let come = if self.still { 1.0 } else { ((ctx.time - m.since) / 0.12).clamp(0.0, 1.0) as f32 };
        if come < 1.0 {
            ctx.request_repaint();
        }
        let mut ui = Ui::new(ctx, layer, id, screen);
        ui.opacity = come;
        let rows: Vec<Row> = m.items.iter().map(|i| Row { text: i.text.clone(), line: i.text.is_empty(), on: i.on, off: i.act.is_none(), ..Default::default() }).collect();
        let want = menus::size(&mut ui, &rows);
        let at = vec2(m.at.x.min(screen.max.x - FAR - want.x - 4.0).max(screen.min.x), m.at.y);
        let b = Rect::from_min_size(at - vec2(0.0, 6.0 * (1.0 - come) * (1.0 - come)), vec2(want.x, want.y.min(screen.max.y - FAR - at.y - 4.0).max(60.0)));
        let _ = ui.interact(id.with("back"), b, Sense::Hover);
        m.scroll = (m.scroll - ui.scroll_wheel(id.with("wheel"), b, false, true).y).clamp(0.0, (want.y - b.height()).max(0.0));
        let (whole, mut chosen, mut focus) = (ui.clip, None, None);
        ui.clip = b;
        let mut picked = false;
        for (n, y, tall) in menus::places(&rows) {
            let Some(act) = &m.items[n].act else { continue };
            let r = rect(b.min.x, b.min.y + y - m.scroll, want.x, tall);
            let res = look::press(&mut ui, id.with(n), &rows[n].text, r);
            if res.hovered {
                chosen = Some(n);
            }
            if ui.ctx.shows_focus(res.id) {
                focus = Some((res.id, r));
            }
            if res.clicked {
                acts.push(act.clone());
                picked = true;
            }
        }
        ui.clip = whole;
        if let Some(paper) = self.paper {
            menus::draw(&mut ui, b, &rows, chosen, m.scroll, paper, None);
        }
        if let Some((id, r)) = focus {
            ui.focus_ring(id, r.shrink(2.0), 3.0);
        }
        let gone = (!m.new && ctx.pressed_outside(b)) || ctx.input.take_key(Key::Escape);
        if !picked && !gone {
            m.new = false;
            self.menu = Some(m);
        } else {
            self.old_menu = Some((b, rows, chosen, m.scroll, ctx.time));
            ctx.request_repaint();
        }
    }

    /// Keys that work everywhere in the window, unless one is typing.
    fn keys(&mut self, ctx: &mut Context, acts: &mut Vec<Act>) {
        let keys = ctx.input.keys.clone();
        for (key, m) in keys {
            let act = match key {
                Key::Escape if self.typing => {
                    ctx.set_focus(None);
                    continue;
                }
                Key::F(5) => Act::Refresh,
                Key::F(3) => Act::Search,
                Key::Char('f') if m.command => Act::Search,
                Key::Char('l') if m.command => Act::Address,
                Key::Char('w') if m.command => Act::Close,
                Key::Char('n') if m.command => {
                    if m.shift {
                        Act::NewFolder
                    } else {
                        if self.web() {
                            Act::NewWindow
                        } else {
                            show(self.folder().map(|f| f.as_path()));
                            continue;
                        }
                    }
                }
                Key::Left if m.alt => Act::Back,
                Key::Right if m.alt => Act::Forward,
                Key::Up if m.alt => Act::Up,
                _ if self.typing => continue,
                Key::Enter if m.alt => Act::Verb("properties"),
                Key::Enter => Act::Open,
                Key::Backspace => Act::Back,
                Key::Escape => {
                    self.chosen.clear();
                    if self.pictures() && !self.makes() {
                        // The banner comes back.
                        self.last = None;
                        self.pics.roll = None;
                    }
                    self.post.chosen.clear();
                    continue;
                }
                Key::F(2) => Act::Rename,
                Key::Delete => Act::Verb("delete"),
                Key::Char('a') if m.command => Act::All,
                Key::Char('c') if m.command => Act::Verb("copy"),
                Key::Char('x') if m.command => Act::Verb("cut"),
                Key::Char('z') if m.command => Act::Undo,
                _ => continue,
            };
            acts.push(act);
        }
    }

    /// All there is on the page below the bars.
    fn page(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Act>) {
        if self.place == Place::Search {
            self.search_back(ui, f);
        }
        let (o, end) = (f.min, vec2(f.max.x - FAR, f.max.y - FAR));
        let bar = end.x - 22.0;
        // The five dots in the corner, by which the window is sized.
        for (x, y) in [(8.5, 26.5), (17.5, 17.5), (8.5, 17.5), (17.5, 8.5), (26.5, 8.5)] {
            let c = vec2(end.x - x, end.y - y);
            ui.painter().fill(Rect::from_center_size(c + vec2(0.0, 0.5), Vec2::splat(6.5)), Corner::Capsule, Color::black(0.22));
            ui.painter().fill(Rect::from_center_size(c, Vec2::splat(5.0)), Corner::Capsule, Color::WHITE);
        }
        let mut page = Rect { min: vec2(o.x + 14.0, o.y + if self.msn { msn::BELOW } else { TOP }), max: vec2(bar - 2.0, end.y - 2.0) };
        let (whole, opacity) = (ui.clip, ui.opacity);
        let open = self.folders || (self.tasks && !matches!(self.place, Place::Stuff | Place::Search | Place::Web(_)));
        if open {
            self.moves.folders = self.folders;
        }
        let t = self.opens(ui.ctx, Part::Left, open);
        if t > 0.0 {
            ui.clip = Rect { min: vec2(o.x + window::NEAR, page.min.y), max: end }.intersect(whole);
            ui.opacity *= t;
            let area = Rect { min: vec2(o.x + 25.0, page.min.y), max: vec2(o.x + 172.0, page.max.y - 6.0) };
            self.left(ui, area.translate(vec2(-162.0 * (1.0 - t), 0.0)), acts);
            (ui.clip, ui.opacity) = (whole, opacity);
            page.min.x += 162.0 * t;
        }
        // Another page comes from the side to which one goes.
        if opacity < 1.0 {
            page = page.translate(vec2((1.0 - opacity).powi(2) * if self.moves.back { -26.0 } else { 26.0 }, 0.0));
        }
        if self.place == Place::Search {
            return self.search_page(ui, page, bar, acts);
        }
        if self.web() {
            return self.web_page(ui, Rect { min: page.min - vec2(2.0, 1.0), max: vec2(end.x - 4.0, end.y - 4.0) });
        }
        if self.place == Place::Panel {
            return self.panel_page(ui, page, bar, acts);
        }
        if matches!(self.place, Place::Programs(_)) {
            return self.programs_page(ui, page, bar, acts);
        }
        if self.place == Place::Albums(None) {
            return self.albums_page(ui, page, bar, acts);
        }
        if self.place == Place::Stuff {
            page.min.x -= if self.folders { 0.0 } else { 3.0 };
            return self.stuff(ui, page, bar, acts);
        }
        if self.mail() {
            return self.mail_page(ui, page, bar, acts);
        }
        if self.contacts() {
            return self.people_page(ui, page, acts);
        }
        if self.alike() {
            return self.alike_page(ui, page, acts);
        }
        let (documents, pictures, music) = (self.documents(), self.pictures(), self.music());
        let on = (documents && self.docs.preview) || (pictures && self.pics.preview && !self.makes() && (page.height() > 330.0 || self.last.is_some() || self.roll().is_some())) || (music && self.tunes.banner);
        let t = self.opens(ui.ctx, Part::Top, on);
        if t > 0.0 && (documents || pictures || music) {
            if t < 1.0 {
                ui.clip = Rect { min: whole.min, max: vec2(whole.max.x, page.min.y + self.moves.high * t) };
                ui.opacity *= t;
            }
            self.moves.high = if documents {
                self.top_of_documents(ui, page)
            } else if self.roll().is_some() {
                self.roll_preview(ui, page, acts)
            } else if pictures && (self.last.is_none() || self.shown().is_none()) {
                self.pictures_banner(ui, page, acts)
            } else if pictures {
                self.large_preview(ui, page, acts)
            } else {
                self.banner(ui, page, acts)
            };
            (ui.clip, ui.opacity) = (whole, opacity);
            page.min.y += (self.moves.high * t).round();
        }
        let t = self.opens(ui.ctx, Part::Pane, self.preview && !documents && !pictures && !music && page.width() > 420.0);
        if t > 0.0 {
            ui.clip = page.intersect(whole);
            ui.opacity *= t;
            page.max.x -= 206.0 * t;
            self.preview_pane(ui, Rect { min: vec2(page.max.x, page.min.y), max: vec2(page.max.x + 204.0, page.max.y) });
            (ui.clip, ui.opacity) = (whole, opacity);
        }
        if self.makes() {
            page = self.your_list(ui, page, acts);
        }
        self.choices(ui, page.min.x, page.min.y + 18.0, page.width(), acts);
        page.min.y += 34.0;
        page.min.y += self.found_people(ui, page, acts);
        if self.by_album() {
            return self.rolls_page(ui, page, bar, acts);
        }
        let bar = if self.makes() { page.max.x + 4.0 } else { bar };
        self.files(ui, page, bar, acts);
    }
}

/// First letters of files. Returns the ones that were clicked, or none if they already were `on`.
fn letters(ui: &mut Ui, x: f32, y: f32, on: Option<(char, char)>) -> Option<Option<(char, char)>> {
    let mut x = x;
    let mut picked = None;
    for (n, (a, z)) in [('A', 'G'), ('H', 'M'), ('N', 'T'), ('U', 'Z')].into_iter().enumerate() {
        if n > 0 {
            x += look::line(ui, "|", 10.8, Weight::Regular, GREY, x, y) + 4.0;
        }
        let this = on == Some((a, z));
        let (clicked, w) = link(ui, Id::new(("letters", a)), "", &format!("{a}\u{2013}{z}"), x, y, this);
        if clicked {
            picked = Some((!this).then_some((a, z)));
        }
        x += w + 4.0;
    }
    picked
}

impl App for Files {
    fn window_created(&mut self, _: &mut Context, window: &Host) {
        // Several windows don't cover each other.
        let moved = (std::process::id() / 4 % 5) as f32 * 24.0 - 48.0;
        let size = if self.msn { msn::SIZE } else { vec2(DESIGN.x, 735.0) };
        self.hwnd = window::dress(window, size, true, moved).unwrap_or_default();
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.load_art(ctx);
        self.still = shell::still();
        self.waker = ctx.waker();
        let waker = self.waker.clone();
        let wake = move || {
            if let Some(w) = &waker {
                w.wake();
            }
        };
        shell::previews(self.wanted.clone(), self.small.0.clone(), wake.clone());
        shell::previews(self.pics.wanted.clone(), self.pics.news.0.clone(), wake);
        self.read();
    }

    fn file_dropped(&mut self, ctx: &mut Context, path: &Path) {
        self.dropped.push(path.into());
        ctx.request_repaint();
    }

    fn window_event(&mut self, ctx: &mut Context, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Focused(on) => {
                self.tunes.cube.away = !on;
                // Another window can't be seen behind the slide show.
                if !on {
                    self.end_show();
                } else if self.pictures() && !self.typing {
                    self.read_book();
                    self.arrange();
                } else if self.contacts() && self.people.edits.is_none() {
                    // Another window may have changed them.
                    self.read_people();
                }
                ctx.request_repaint();
            }
            // The library types the text on the clipboard, but this may be files.
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && !self.typing && ctx.input.modifiers.command => {
                if matches!(&event.logical_key, WinKey::Character(c) if c.eq_ignore_ascii_case("v")) {
                    self.paste = true;
                    ctx.request_repaint();
                    return true;
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.page_of_web().into_iter().for_each(|p| p.unfocus());
                self.right_down = *state == ElementState::Pressed;
                ctx.request_repaint();
                // The library draws no frame for a release, but the menu waits for one.
                return !self.right_down;
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } if matches!(button, MouseButton::Back | MouseButton::Forward) => {
                self.pushed.push(if *button == MouseButton::Back { Act::Back } else { Act::Forward });
                ctx.request_repaint();
                return true;
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => self.page_of_web().into_iter().for_each(|p| p.unfocus()),
            _ => {}
        }
        false
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if !self.keep_person() {
            window::ask(self.hwnd);
            ctx.request_repaint();
            return false;
        }
        self.keep_note();
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.frame += 1;
        window::moves(ctx, self.hwnd);
        self.take_news(ctx);
        self.follow_player();
        if self.pics.show.is_some() {
            return self.draw_show(ctx);
        }
        if let Some(at) = self.popup.take_if(|_| !self.right_down) {
            self.popup(ctx, at);
        }
        let mut acts = std::mem::take(&mut self.pushed);
        if std::mem::take(&mut self.paste) {
            acts.push(Act::Paste);
        }
        if self.follow_web(ctx, &mut acts) {
            return;
        }
        let dropped = std::mem::take(&mut self.dropped);
        if let (false, Some(f)) = (dropped.is_empty(), self.folder()) {
            self.work(Job::Copy(dropped, f.clone()));
        }
        let (f, zoomed) = window::place(ctx, self.hwnd);
        let screen = ctx.screen;
        region(ctx, "files", screen, |ui| {
            let Some([frame, _, _, _, parts, ..]) = self.art else { return };
            window::frame(ui, frame, DESIGN, f, [230.0, 150.0, 60.0, 60.0]);
            if self.msn {
                // Its bar is lower, so the frame is drawn once more where that one ends.
                let whole = ui.clip;
                let up = TOP - msn::BELOW;
                ui.clip = Rect { min: vec2(f.min.x, f.min.y + msn::BELOW - 1.0), max: f.max }.intersect(whole);
                window::frame(ui, frame, DESIGN, Rect { min: f.min - vec2(0.0, up), max: f.max }, [230.0, 150.0, 60.0, 60.0]);
                ui.clip = whole;
            }
            let title = self.title();
            if self.msn {
                self.msn_bars(ui, f, &mut acts);
                // As short as in 2002, for it stands between the icons.
                let short = self.url().map_or("msn.com".into(), |u| site::host(&u));
                window::title(ui, parts, self.hwnd, f, zoomed, &short, false);
            } else {
                let icon = window::title(ui, parts, self.hwnd, f, zoomed, &title, true);
                self.part(ui, rect(316.0, 119.0, 22.0, 22.0), icon.expand(1.0));
                self.bars(ui, f, &mut acts);
            }
            // Another place fades in below the bars.
            let time = ui.ctx.time;
            let new = self.came.as_ref().is_none_or(|c| c.0 != self.place);
            if new {
                self.moves.turn_page(self.came.is_none());
                self.pics.turned = Default::default();
                self.came = Some((self.place.clone(), if self.came.is_some() { time } else { f64::MIN }));
            }
            let since = self.came.as_ref().map_or(f64::MIN, |c| c.1);
            ui.opacity = if self.still { 1.0 } else { ((time - since) / 0.22).clamp(0.0, 1.0) as f32 };
            if ui.opacity < 1.0 {
                ui.ctx.request_repaint();
            }
            self.page(ui, f, &mut acts);
        });
        self.favorites_list(ctx, f, &mut acts);
        let asked = self.covered();
        self.favorite_window(ctx, f);
        self.list_window(ctx, f);
        self.edit_window(ctx, f);
        self.import_window(ctx, f);
        if !asked {
            self.keys(ctx, &mut acts);
        }
        self.menu(ctx, f, &mut acts);
        self.typing = std::mem::take(&mut self.typing_now);
        for a in acts {
            self.act(ctx, a);
        }
    }
}
