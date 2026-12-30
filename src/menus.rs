//! Menus in the user's design. The file window draws its own ones with `draw`. Those of Windows get the same look in all
//! programs, the way WacOS does it, with nothing put into those programs: Windows tells when one of its menus opens, which then
//! becomes invisible while a copy is shown. The mouse belongs to the copy, and what is chosen there is chosen in the
//! real one, so that the program gets its command as always. The keyboard stays with the real menu.
//! Programs that draw menus themselves (browsers, the new menus of Windows 11) keep theirs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PtInRect};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

use crate::picture::{self, Picture};
use crate::{desk, folders, look, piece, properties, shell};

const ROW: f32 = 23.0;
/// Where the words begin, and where lines and arrows end.
const LEFT: f32 = 19.5;
const SIDE: f32 = 8.0;
const TEXT: f32 = 10.75;
const INK: Color = Color::hex(0xD6ECFF);
/// How long menus take to come and go.
const FADE: f64 = 0.12;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Row {
    pub text: String,
    /// The keys that do the same.
    pub keys: String,
    /// A line between two parts of the menu.
    pub line: bool,
    pub on: bool,
    /// Can't be chosen now.
    pub off: bool,
    /// Opens another menu.
    pub sub: bool,
    /// Its number in the menu of Windows.
    pub pos: u32,
    /// What the program knows it by.
    pub id: u32,
}

impl Row {
    fn height(&self) -> f32 {
        if self.line { 1.0 } else { ROW }
    }
}

/// The paper of the design, which gets lighter and lets more through at the lower right.
pub fn paper() -> Picture {
    let stops = [(0.0, 0x67A4E7, 1.0), (0.25, 0x5897DE, 1.0), (0.5, 0x5086C7, 1.0), (0.75, 0x5C89C2, 0.85), (0.875, 0x7398C7, 0.8), (1.0, 0x86A5CC, 0.65)];
    let (width, height, along) = (148u32, 236u32, vec2(150.4, 168.4));
    let mut rgba = Vec::new();
    for i in 0..width * height {
        let at = vec2((i % width) as f32 + 0.5, (i / width) as f32 + 0.5 - 65.4);
        let t = ((at.x * along.x + at.y * along.y) / (along.x * along.x + along.y * along.y)).clamp(0.0, 1.0);
        let n = stops.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(stops.len() - 2);
        let ((from, a, solid), (to, b, less)) = (stops[n], stops[n + 1]);
        let mix = |a: f32, b: f32| a + (b - a) * (t - from) / (to - from);
        rgba.extend([16, 8, 0].map(|s| mix((a >> s & 255) as f32, (b >> s & 255) as f32).round() as u8));
        rgba.push((255.0 * mix(solid, less)).round() as u8);
    }
    Picture { width, height, rgba }
}

/// The size that a menu wants. It may get less height and then scrolls.
pub fn size(ui: &mut Ui, rows: &[Row]) -> Vec2 {
    let style = TextStyle::new(TEXT);
    let mut wide = 148.0f32;
    for r in rows {
        let keys = if r.keys.is_empty() { 0.0 } else { ui.layout_text(&r.keys, &style).size.x + 24.0 };
        wide = wide.max(LEFT + ui.layout_text(&r.text, &style).size.x + keys + 22.0);
    }
    vec2(wide.min(420.0).ceil(), 2.0 + rows.iter().map(Row::height).sum::<f32>())
}

/// Each row with its place, from the top of the menu and not scrolled.
pub fn places(rows: &[Row]) -> impl Iterator<Item = (usize, f32, f32)> {
    rows.iter().enumerate().scan(1.0, |y, (n, r)| {
        *y += r.height();
        Some((n, *y - r.height(), r.height()))
    })
}

/// How far a menu scrolls so that a row is seen.
fn reveal(rows: &[Row], n: usize, scroll: f32, height: f32) -> f32 {
    let (y, tall) = places(rows).nth(n).map_or((0.0, 0.0), |p| (p.1, p.2));
    scroll.clamp((y + tall + 1.0 - height).max(0.0), (y - 1.0).max(0.0).max((y + tall + 1.0 - height).max(0.0)))
}

/// `behind` is a picture of what the menu covers. Without it, that is in the same window.
pub fn draw(ui: &mut Ui, b: Rect, rows: &[Row], chosen: Option<usize>, scroll: f32, paper: ImageId, behind: Option<ImageId>) {
    let all = rect(0.0, 0.0, 1.0, 1.0);
    let mut p = ui.painter();
    // The paper lets things through, but not its own shadow.
    let around = p.add_mask(b, 2.0, true, Feather::default());
    p.with_mask(around, |p| p.shadow(b.translate(vec2(1.0, 1.5)), 2.0, 3.5, Color::black(0.3)));
    match behind {
        Some(image) => p.image(b, 2.0, image, all, Color::WHITE),
        None => p.blur(b, 2.0, 2.0),
    }
    p.image(b, 2.0, paper, all, Color::WHITE);
    p.stroke(b.shrink(0.5), 1.5, 1.0, Color::white(0.3));
    drop(p);
    let (whole, style) = (ui.clip, TextStyle::new(TEXT));
    ui.clip = whole.intersect(b.shrink(1.0));
    for (n, y, tall) in places(rows) {
        let (r, y) = (&rows[n], b.min.y + y - scroll);
        if y + tall < b.min.y || y > b.max.y {
            continue;
        }
        if r.line {
            ui.painter().fill(rect(b.min.x + SIDE, y, b.width() - 2.0 * SIDE, 1.0), 0.0, Color::hex(0x8DAACC));
            continue;
        }
        let lit = chosen == Some(n) && !r.off;
        if chosen == Some(n) {
            let mut p = ui.painter();
            let light = rect(b.min.x + 2.0, y + 0.5, b.width() - 4.0, 22.0);
            // The keyboard also stops at what can't be chosen.
            let strong = if r.off { 0.3 } else { 1.0 };
            let soft = p.add_mask(light, 0.0, false, Feather { left: 3.0, top: 3.0, right: 3.0, bottom: 3.0 });
            p.with_mask(soft, |p| p.gradient(light, 0.0, Color::hex(0x85C4FF).alpha(strong), Color::hex(0x91D7FF).alpha(0.3 * strong), vec2(1.0, 0.0)));
        }
        let (color, shade) = if lit { (Color::WHITE, &look::ON_LIGHT) } else { (INK.alpha(if r.off { 0.5 } else { 1.0 }), &look::ON_MENU) };
        let (middle, end) = (y + 12.0, b.max.x - SIDE);
        let mut room = b.width() - LEFT - if r.sub { 18.0 } else { 6.0 };
        if !r.keys.is_empty() {
            let l = ui.layout_text(&r.keys, &style);
            look::shaded(&mut ui.painter(), &l, vec2(end - l.size.x, (middle - l.size.y / 2.0).round()), color, shade);
            room -= l.size.x + 14.0;
        }
        look::faded(ui, &r.text, style, color, b.min.x + LEFT, middle, room, shade);
        let mut p = ui.painter();
        if r.on {
            p.fill(Rect::from_center_size(vec2(b.min.x + 11.0, middle), vec2(5.0, 5.0)), Corner::Capsule, color);
        }
        if r.sub {
            // A triangle, column by column.
            for i in 0..3 {
                let i = i as f32;
                p.fill(rect(end - 3.0 + i, middle.round() - 2.0 + i, 1.0, 5.0 - 2.0 * i), 0.0, color);
            }
        }
    }
    ui.clip = whole;
    // More than fits: the edge where it goes on gets the color of the paper.
    let more = 2.0 + rows.iter().map(Row::height).sum::<f32>() - b.height() - scroll;
    let mut p = ui.painter();
    for (there, y, from, to) in [(scroll > 0.5, b.min.y + 1.0, 0.95, 0.0), (more > 0.5, b.max.y - 17.0, 0.0, 0.95)] {
        if there {
            let blue = Color::hex(0x5086C7);
            p.gradient(rect(b.min.x + 1.0, y, b.width() - 2.0, 16.0), 0.0, blue.alpha(from), blue.alpha(to), vec2(0.0, 1.0));
        }
    }
}

/// An open menu of Windows.
#[derive(Clone, Debug)]
struct Level {
    id: u32,
    native: isize,
    rows: Vec<Row>,
    chosen: Option<usize>,
    scroll: f32,
    /// Where Windows wanted it, and where the mouse was.
    wanted: RECT,
    mouse: POINT,
    /// Where the copy is, in pixels, and how large those are, once it was drawn.
    at: Option<(RECT, f32)>,
    since: Instant,
}

/// From the first to the last one that opened from it. The thread that listens writes it, and the window draws it.
static OPEN: Mutex<Vec<Level>> = Mutex::new(Vec::new());

impl Level {
    /// The row at a point of the screen.
    fn row(&self, p: POINT) -> Option<usize> {
        let (r, scale) = self.at?;
        let y = (p.y - r.top) as f32 / scale + self.scroll;
        places(&self.rows).find(|(n, top, tall)| y >= *top && y < top + tall && !self.rows[*n].line).map(|p| p.0)
    }

    fn holds(&self, p: POINT) -> bool {
        // SAFETY: a plain call.
        self.at.is_some_and(|(r, _)| unsafe { PtInRect(&r, p) }.as_bool())
    }
}

/// Where a menu goes: from the mouse, or beside `parent`, the menu before it with the top of its row.
pub fn place(wanted: RECT, mouse: POINT, parent: Option<(RECT, i32)>, (w, h): (i32, i32), free: RECT) -> RECT {
    let (mut x, mut y) = (wanted.left, wanted.top);
    if let Some((p, top)) = parent {
        (x, y) = (p.right - 3, top - 1);
        if x + w > free.right {
            x = p.left - w + 3;
        }
    } else {
        // Windows had to open it to the left or upwards. Its own size is another one.
        if (wanted.right - mouse.x).abs() <= 3 {
            x = wanted.right - w;
        }
        if (wanted.bottom - mouse.y).abs() <= 3 {
            y = wanted.bottom - h;
        }
    }
    let (x, y) = (x.min(free.right - w).max(free.left), y.min(free.bottom - h).max(free.top));
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// The words without the marks for the keyboard, and the keys after them.
pub fn words(text: &str) -> (String, String) {
    let (text, keys) = text.split_once('\t').unwrap_or((text, ""));
    (text.replace("&&", "\0").replace('&', "").replace('\0', "&"), keys.into())
}

/// What Windows has in this menu, or `None` if there is something in it that only the program can draw.
fn read(menu: HMENU) -> Option<Vec<Row>> {
    let mut rows: Vec<Row> = Vec::new();
    // SAFETY: the text has the length that is told, and a menu that is gone only ends this.
    unsafe {
        for pos in 0..GetMenuItemCount(Some(menu)).max(0) as u32 {
            let mut text = [0u16; 512];
            let mut i = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID | MIIM_FTYPE | MIIM_STATE | MIIM_SUBMENU | MIIM_STRING,
                dwTypeData: PWSTR(text.as_mut_ptr()),
                cch: text.len() as u32,
                ..Default::default()
            };
            GetMenuItemInfoW(menu, pos, true, &mut i).ok()?;
            if i.fType.contains(MFT_SEPARATOR) {
                if rows.last().is_some_and(|r| !r.line) {
                    rows.push(Row { line: true, pos, ..Default::default() });
                }
                continue;
            }
            let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            let (text, keys) = words(&String::from_utf16_lossy(&text[..end]));
            if text.trim().is_empty() {
                return None;
            }
            rows.push(Row { text, keys, line: false, on: i.fState.contains(MFS_CHECKED), off: i.fState.0 & MFS_DISABLED.0 != 0, sub: !i.hSubMenu.is_invalid(), pos, id: i.wID });
        }
    }
    rows.pop_if(|r| r.line);
    (!rows.is_empty()).then_some(rows)
}

/// Whether this row of the menu for icons on the desktop is "Properties", in any language: it is the last one, and the Explorer
/// adds this number to its first one.
pub fn is_properties(rows: &[Row], row: usize) -> bool {
    row + 1 == rows.len() && !rows[row].sub && rows[row].id & 0xff == 0x14
}

/// The files that the open menu of the desktop, with this number, is for. Only those that our window can show.
static FILES: Mutex<(u32, Vec<PathBuf>)> = Mutex::new((0, Vec::new()));

/// Asks the desktop, which may take a moment, in a thread of its own.
fn ask_desktop(menu: isize, id: u32) {
    // SAFETY: plain calls.
    let thread = |h| unsafe { GetWindowThreadProcessId(h, None) };
    if thread(hwnd(menu)) != thread(unsafe { GetShellWindow() }) {
        return;
    }
    std::thread::spawn(move || {
        // SAFETY: once on this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if let Ok(all) = folders::on_desktop()
            && properties::ours(&all)
        {
            *FILES.lock().unwrap() = (id, all);
        }
    });
}

/// The menu window that is asked, the row to choose in it, and to open a menu from it. Windows documents only the first.
const MN_GETHMENU: u32 = 0x01E1;
const MN_OPENHIERARCHY: u32 = 0x01E3;
const MN_SELECTITEM: u32 = 0x01E5;
const MN_BUTTONDOWN: u32 = 0x01ED;
const MN_BUTTONUP: u32 = 0x01EF;

enum Event {
    Opened(isize),
    Closed(isize),
    /// All of them.
    Over,
    /// The keyboard went to this row, counted from 1.
    Keys(isize, i32),
    Move(POINT),
    /// A button went down or up.
    Button(POINT, bool),
    Wheel(POINT, f32),
}

/// Something to do after a while, in the menu with this number.
enum Later {
    OpenRow(u32, usize),
    /// Whether that worked, and how often it was tried.
    HasOpened(u32, usize, u32),
    WasChosen(u32, usize, u32),
}

thread_local! {
    /// What Windows told since the last round.
    static NEWS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

fn note(e: Event) {
    NEWS.with_borrow_mut(|n| n.push(e));
}

fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}

fn is_menu(h: HWND) -> bool {
    let mut name = [0u16; 8];
    // SAFETY: the buffer knows its length.
    let n = unsafe { GetClassNameW(h, &mut name) } as usize;
    String::from_utf16_lossy(&name[..n]) == "#32768"
}

/// Hides a menu of Windows, which stays open, or shows it.
fn veil(h: HWND, hide: bool) {
    // SAFETY: plain calls. They fail for programs that run as administrator, whose menus stay as they are.
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if style & WS_EX_LAYERED.0 as isize == 0 {
            SetWindowLongPtrW(h, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), if hide { 0 } else { 255 }, LWA_ALPHA);
    }
}

unsafe extern "system" fn told(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    match event {
        // Before it is shown, or it would flash.
        EVENT_OBJECT_CREATE if object == OBJID_WINDOW.0 && is_menu(h) => veil(h, true),
        EVENT_OBJECT_FOCUS if object == OBJID_CLIENT.0 && child > 0 => note(Event::Keys(h.0 as isize, child)),
        EVENT_SYSTEM_MENUPOPUPSTART if is_menu(h) => note(Event::Opened(h.0 as isize)),
        EVENT_SYSTEM_MENUPOPUPEND => note(Event::Closed(h.0 as isize)),
        EVENT_SYSTEM_MENUEND => note(Event::Over),
        _ => {}
    }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: Windows passes this structure for HC_ACTION.
        let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        let over = OPEN.lock().unwrap().iter().any(|o| o.holds(m.pt));
        match w.0 as u32 {
            WM_MOUSEMOVE => note(Event::Move(m.pt)),
            // The real menu must not see these. Others close it.
            WM_MOUSEWHEEL if over => {
                note(Event::Wheel(m.pt, (m.mouseData >> 16) as i16 as f32 / 120.0));
                return LRESULT(1);
            }
            what if over => {
                match what {
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN => note(Event::Button(m.pt, true)),
                    WM_LBUTTONUP | WM_RBUTTONUP => note(Event::Button(m.pt, false)),
                    _ => {}
                }
                return LRESULT(1);
            }
            _ => {}
        }
    }
    // SAFETY: the arguments are passed on.
    unsafe { CallNextHookEx(None, code, w, l) }
}

fn post(h: isize, message: u32, w: usize) {
    // SAFETY: posting shares no memory.
    let _ = unsafe { PostMessageW(Some(hwnd(h)), message, WPARAM(w), LPARAM(0)) };
}

/// A key for the real menu, which needn't have the keyboard for it.
fn key(h: isize, key: VIRTUAL_KEY) {
    // SAFETY: plain calls.
    unsafe {
        let mut l = 1 | (MapVirtualKeyW(key.0 as u32, MAPVK_VK_TO_VSC) as isize) << 16;
        if key == VK_LEFT || key == VK_RIGHT {
            l |= 1 << 24;
        }
        let _ = PostMessageW(Some(hwnd(h)), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(l));
        let _ = PostMessageW(Some(hwnd(h)), WM_KEYUP, WPARAM(key.0 as usize), LPARAM(l | 3 << 30));
    }
}

/// Closes it, with nothing chosen.
fn cancel(h: isize) {
    key(h, VK_ESCAPE);
    post(h, WM_CANCELMODE, 0);
}

/// The thread that listens and passes on what is chosen.
#[derive(Default)]
struct Ear {
    mouse: Option<HHOOK>,
    later: Option<(Instant, Later)>,
    /// The mouse moved last at this time, which also moves the choice in the real menu.
    moved: Option<Instant>,
    pressed: bool,
}

impl Ear {
    fn wait(&mut self, ms: u64, what: Later) {
        self.later = Some((Instant::now() + Duration::from_millis(ms), what));
    }

    /// Reads a menu that just opened and hides it, or leaves it to Windows.
    fn opened(&mut self, h: isize) {
        let (mut wanted, mut mouse, mut menu) = (RECT::default(), POINT::default(), 0usize);
        self.closed(h);
        // SAFETY: plain calls that fill in these, and that end if the program doesn't answer.
        let rows = unsafe {
            let _ = GetCursorPos(&mut mouse);
            let away = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            if GetWindowRect(hwnd(h), &mut wanted).is_err() || SetWindowPos(hwnd(h), None, -32000, -32000, 0, 0, away).is_err() {
                return veil(hwnd(h), false);
            }
            SendMessageTimeoutW(hwnd(h), MN_GETHMENU, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 250, Some(&mut menu));
            veil(hwnd(h), true);
            let rows = read(HMENU(menu as _));
            if rows.is_none() {
                // Beside its parent, which is not where Windows believes it to be.
                let (w, t) = (wanted.right - wanted.left, wanted.bottom - wanted.top);
                let r = OPEN.lock().unwrap().last().and_then(beside).map_or(wanted, |p| place(wanted, mouse, Some(p), (w, t), monitor(mouse).1));
                let _ = SetWindowPos(hwnd(h), Some(HWND_TOPMOST), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                veil(hwnd(h), false);
            }
            rows
        };
        let Some(rows) = rows else { return };
        static LAST: AtomicU32 = AtomicU32::new(1);
        let id = LAST.fetch_add(1, Ordering::Relaxed);
        if OPEN.lock().unwrap().is_empty() {
            ask_desktop(h, id);
        }
        OPEN.lock().unwrap().push(Level { id, native: h, rows, chosen: None, scroll: 0.0, wanted, mouse, at: None, since: Instant::now() });
        if self.mouse.is_none() {
            self.pressed = false;
            // SAFETY: `on_mouse` is a plain function, and `quiet` ends this.
            self.mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0) }.map_err(|e| eprintln!("no mouse for menus: {e}")).ok();
        }
    }

    fn closed(&mut self, h: isize) {
        let mut open = OPEN.lock().unwrap();
        if let Some(n) = open.iter().position(|o| o.native == h) {
            open.truncate(n);
        }
    }

    /// Chooses a row in the real menu too. What had opened from another row closes.
    fn choose(&mut self, n: usize, row: Option<usize>) {
        let mut open = OPEN.lock().unwrap();
        open[n + 1..].iter().rev().for_each(|o| key(o.native, VK_LEFT));
        open.truncate(n + 1);
        let o = &mut open[n];
        o.chosen = row;
        post(o.native, MN_SELECTITEM, row.map_or(usize::MAX, |r| o.rows[r].pos as usize));
    }

    /// Does what the row says.
    fn press(&mut self, n: usize, row: usize) {
        let (id, native, r, last) = {
            let o = &OPEN.lock().unwrap()[n];
            (o.id, o.native, o.rows[row].clone(), is_properties(&o.rows, row))
        };
        let is_open = r.sub && OPEN.lock().unwrap().get(n + 1).is_some() && OPEN.lock().unwrap()[n].chosen == Some(row);
        if r.off || is_open {
            return;
        }
        self.choose(n, Some(row));
        if r.sub {
            key(native, VK_RIGHT);
            self.wait(250, Later::HasOpened(id, row, 0));
        } else if last && let (of, files) = &mut *FILES.lock().unwrap() && *of == id {
            let files = std::mem::take(files);
            *of = 0;
            cancel(native);
            std::thread::spawn(move || {
                // SAFETY: a plain call.
                let front = unsafe { GetForegroundWindow() };
                if let Some(ours) = properties::start(&files) {
                    folders::bring(ours, front);
                }
            });
        } else {
            key(native, VK_RETURN);
            self.wait(250, Later::WasChosen(id, row, 0));
        }
    }

    fn hear(&mut self, e: Event) {
        let under = |p| OPEN.lock().unwrap().iter().enumerate().rev().find(|(_, o)| o.holds(p)).map(|(n, o)| (n, o.row(p), o.chosen, o.id, o.since));
        match e {
            Event::Opened(h) => self.opened(h),
            Event::Closed(h) => self.closed(h),
            Event::Over => OPEN.lock().unwrap().clear(),
            Event::Keys(h, child) => {
                if self.moved.is_some_and(|m| m.elapsed() < Duration::from_millis(400)) {
                    return;
                }
                if let Some(o) = OPEN.lock().unwrap().iter_mut().find(|o| o.native == h) {
                    o.chosen = o.rows.iter().position(|r| r.pos == child as u32 - 1);
                    if let (Some(n), Some((r, scale))) = (o.chosen, o.at) {
                        o.scroll = reveal(&o.rows, n, o.scroll, (r.bottom - r.top) as f32 / scale);
                    }
                }
            }
            Event::Move(p) => {
                self.moved = Some(Instant::now());
                let Some((n, row, chosen, id, _)) = under(p) else {
                    // Only a row whose menu is open stays lit.
                    if let Some(o) = OPEN.lock().unwrap().last_mut() {
                        o.chosen = o.chosen.filter(|c| o.rows[*c].sub);
                    }
                    return;
                };
                if row != chosen {
                    self.choose(n, row);
                    self.later = None;
                    let opens = |r: &usize| OPEN.lock().unwrap().get(n).is_some_and(|o| o.rows[*r].sub && !o.rows[*r].off);
                    if let Some(row) = row.filter(opens) {
                        self.wait(200, Later::OpenRow(id, row));
                    }
                }
            }
            Event::Button(_, true) => self.pressed = true,
            Event::Button(p, false) => {
                // The button that opened the menu may only go up now.
                if let Some((n, Some(row), .., since)) = under(p)
                    && (std::mem::take(&mut self.pressed) || since.elapsed() > Duration::from_millis(400))
                {
                    self.press(n, row);
                }
            }
            Event::Wheel(p, by) => {
                if let Some(o) = OPEN.lock().unwrap().iter_mut().find(|o| o.holds(p))
                    && let Some((r, scale)) = o.at
                {
                    let more = 2.0 + o.rows.iter().map(Row::height).sum::<f32>() - (r.bottom - r.top) as f32 / scale;
                    o.scroll = (o.scroll - by * 3.0 * ROW).clamp(0.0, more.max(0.0));
                }
                self.hear(Event::Move(p));
            }
        }
    }

    /// What is due. Some programs don't take keys for their menus, so there are other ways too.
    fn due(&mut self, what: Later) {
        let find = |id: u32| {
            let open = OPEN.lock().unwrap();
            let n = open.iter().position(|o| o.id == id)?;
            Some((n, open.len(), open[n].native, open[n].chosen, open[n].rows.iter().map(|r| r.pos as usize).collect::<Vec<_>>()))
        };
        match what {
            Later::OpenRow(id, row) => {
                if let Some((n, _, _, Some(c), _)) = find(id).filter(|f| f.3 == Some(row)) {
                    self.press(n, c);
                }
            }
            Later::HasOpened(id, row, 0) => {
                if let Some((n, all, native, chosen, pos)) = find(id)
                    && n + 1 == all
                    && chosen == Some(row)
                {
                    post(native, MN_SELECTITEM, pos[row]);
                    post(native, MN_OPENHIERARCHY, 0);
                }
            }
            Later::HasOpened(..) => {}
            Later::WasChosen(id, row, tries) => {
                let Some((_, _, native, chosen, pos)) = find(id) else { return };
                if tries == 0 && chosen == Some(row) {
                    for m in [MN_SELECTITEM, MN_BUTTONDOWN, MN_BUTTONUP] {
                        post(native, m, pos[row]);
                    }
                    self.wait(250, Later::WasChosen(id, row, 1));
                } else if tries > 0 {
                    // It must not keep the mouse of the whole screen.
                    cancel(native);
                }
            }
        }
    }

    fn run(mut self) {
        // SAFETY: the hooks stay until the process ends, and `told` is a plain function.
        unsafe {
            for (from, to) in [(EVENT_SYSTEM_MENUEND, EVENT_SYSTEM_MENUPOPUPEND), (EVENT_OBJECT_CREATE, EVENT_OBJECT_CREATE), (EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS)] {
                if SetWinEventHook(from, to, None, Some(told), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS).is_invalid() {
                    eprintln!("Windows doesn't tell about menus");
                }
            }
        }
        loop {
            let now = Instant::now();
            let until = self.later.as_ref().map(|l| l.0.saturating_duration_since(now).as_millis() as u32);
            let look = if self.mouse.is_some() { 300 } else { u32::MAX };
            // SAFETY: the plain message loop of this thread, which calls `told` and `on_mouse`.
            unsafe {
                MsgWaitForMultipleObjects(None, false, until.unwrap_or(look).min(look), QS_ALLINPUT);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            let news = NEWS.take();
            let was_quiet = news.is_empty() && self.mouse.is_none();
            news.into_iter().for_each(|e| self.hear(e));
            if let Some((_, what)) = self.later.take_if(|l| l.0 <= Instant::now()) {
                self.due(what);
            }
            // A program that ended can't tell that its menus are gone.
            let mut open = OPEN.lock().unwrap();
            // SAFETY: a plain call.
            let gone = |o: &Level| o.since.elapsed() > Duration::from_millis(300) && !unsafe { IsWindowVisible(hwnd(o.native)) }.as_bool();
            if let Some(n) = open.iter().position(gone) {
                open.truncate(n);
            }
            let over = open.is_empty();
            drop(open);
            if over && let Some(h) = self.mouse.take() {
                self.later = None;
                // SAFETY: the hook was made by this thread.
                let _ = unsafe { UnhookWindowsHookEx(h) };
            }
            if !was_quiet {
                piece::wake();
            }
        }
    }
}

/// The screen with this point, and what the pieces leave of it.
fn monitor(p: POINT) -> (RECT, RECT) {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: fills in `m`, which knows its size.
    let ok = unsafe { GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool();
    if ok { (m.rcMonitor, m.rcWork) } else { (desk::screen(), desk::screen()) }
}

/// Where the next menu begins: beside the row that is chosen in this one.
fn beside(o: &Level) -> Option<(RECT, i32)> {
    let (r, scale) = o.at?;
    let y = o.chosen.and_then(|c| places(&o.rows).nth(c)).map_or(1.0, |p| p.1) - o.scroll;
    Some((r, r.top + (y * scale).round() as i32))
}

/// A menu on the screen, which may be on its way out.
struct Shown {
    level: Level,
    at: Rect,
    behind: Option<ImageId>,
    since: f64,
    gone: Option<f64>,
}

#[derive(Default)]
pub struct Menus {
    hwnd: isize,
    paper: Option<ImageId>,
    shown: Vec<Shown>,
    /// The screen that the window covers.
    screen: RECT,
}

pub fn run() -> Result<(), String> {
    rust_glass::run(Options { visible: false, ..piece::options(piece::MENUS) }, Menus::default())
}

impl Menus {
    fn show(&mut self, on: bool) {
        // SAFETY: a plain call for our own window, which must never be the one in front: that would close the menu.
        let _ = unsafe { ShowWindow(hwnd(self.hwnd), if on { SW_SHOWNA } else { SW_HIDE }) };
    }

    /// Takes over what opened, moved or closed.
    fn follow(&mut self, ui: &mut Ui) {
        let (time, scale) = (ui.ctx.time, ui.ctx.pixels_per_point);
        let mut open = OPEN.lock().unwrap();
        for s in &mut self.shown {
            match open.iter().find(|o| o.id == s.level.id) {
                Some(o) => s.level = o.clone(),
                None => _ = s.gone.get_or_insert(time),
            }
        }
        for n in 0..open.len() {
            if open[n].at.is_some() {
                continue;
            }
            let parent = n.checked_sub(1).and_then(|p| beside(&open[p]));
            let free = monitor(parent.map_or(open[n].mouse, |p| POINT { x: p.0.left, y: p.0.top })).1;
            let want = size(ui, &open[n].rows);
            let px = |v: f32| (v * scale).round() as i32;
            let r = place(open[n].wanted, open[n].mouse, parent, (px(want.x), px(want.y).min(free.bottom - free.top)), free);
            open[n].at = Some((r, scale));
            let point = |x: i32, y: i32| vec2((x - self.screen.left) as f32, (y - self.screen.top) as f32) / scale;
            let behind = picture::from_screen(r).map(|p| p.blurred(1).upload(ui.ctx));
            let at = Rect { min: point(r.left, r.top), max: point(r.right, r.bottom) };
            self.shown.push(Shown { level: open[n].clone(), at, behind, since: time, gone: None });
        }
    }
}

impl App for Menus {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        self.screen = desk::screen();
        // Clicks go through it. `Ear` has the mouse.
        let _ = window.set_cursor_hittest(false);
        if let Some(h) = piece::dress(ctx, window, self.screen, true) {
            piece::blur(h, false);
            self.hwnd = h.0 as isize;
        }
        ctx.empty = true;
        std::thread::spawn(|| Ear::default().run());
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.paper = Some(paper().upload(ctx));
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        let first = OPEN.lock().unwrap().first().map(|o| o.mouse);
        if let (true, Some(p)) = (self.shown.is_empty(), first) {
            self.screen = monitor(p).0;
            piece::place(hwnd(self.hwnd), self.screen);
            self.show(true);
            ctx.empty = false;
        }
        first.is_some() || !self.shown.is_empty()
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        region(ctx, "menus", screen, |ui| {
            self.follow(ui);
            let (time, still, Some(paper)) = (ui.ctx.time, shell::still(), self.paper) else { return };
            for s in &self.shown {
                let part = |since: f64| if still { 1.0 } else { ((time - since) / FADE).clamp(0.0, 1.0) as f32 };
                ui.opacity = part(s.since) * (1.0 - s.gone.map_or(0.0, part));
                if ui.opacity < 1.0 || s.gone.is_some() {
                    ui.ctx.request_repaint();
                }
                draw(ui, s.at, &s.level.rows, s.level.chosen, s.level.scroll, paper, s.behind);
            }
            let over = |s: &Shown| s.gone.is_some_and(|g| still || time - g >= FADE);
            for s in self.shown.extract_if(.., |s| over(s)) {
                s.behind.into_iter().for_each(|i| ui.ctx.remove_image(i));
            }
        });
        if self.shown.is_empty() {
            ctx.empty = true;
            self.show(false);
        }
    }
}
