//! What programs announce, in the balloons of the user's design. Windows still decides what is announced and when, so
//! "Do not disturb", full screen and the settings of each program work as always: a balloon only comes when Windows shows
//! its own pop-up, which is then moved off the screen. What waits for an answer (calls, alarms, reminders) stays with Windows,
//! for only its own buttons work. Nothing of the messages is written anywhere.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rust_glass::context::Order;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::winit::window::Window as Host;
use windows::UI::Notifications::Management::UserNotificationListener;
use windows::UI::Notifications::{NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::{SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BSTR, Result, w};

use crate::menus::{self, Row};
use crate::picture::{self, Picture};
use crate::{apps, desk, fluxer, look, mail, piece, pins, shell};

/// The window: three balloons, and above them room for a menu.
pub const SIZE: Vec2 = vec2(300.0, 350.0);
/// A balloon in the design, which is 300 x 69 with its shadow.
const BODY: Rect = Rect { min: vec2(2.0, 1.0), max: vec2(281.0, 62.0) };
/// From one balloon to the next.
const STEP: f32 = 68.0;
const MOST: usize = 3;
/// How long one stays, comes and goes, in seconds.
const STAY: f64 = 6.0;
const COME: f64 = 0.35;
const GO: f64 = 0.25;
const SIGN: Color = Color::hex(0xD3DEF9);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    /// The program, as Windows calls it.
    pub id: String,
    pub app: String,
    pub title: String,
    pub text: String,
    /// The channel of Fluxer that it came from.
    pub to: u64,
}

impl Message {
    /// Someone wrote it, and the title says who.
    fn from_someone(&self) -> bool {
        let id = self.id.to_lowercase();
        let chats = ["discord", "whatsapp", "telegram", "signal", "slack", "teams", "skype", "messenger", "viber", "yourphone", "my fluxer"];
        !self.title.is_empty() && !self.text.is_empty() && (mail::is_mail(&id, None) || chats.iter().any(|c| id.contains(c)))
    }

    /// The first line, whose name is bold, and what is below it.
    pub fn lines(&self) -> ([(String, bool); 2], String) {
        if self.from_someone() {
            return ([("You have received a message from ".into(), false), (self.title.clone(), true)], self.text.clone());
        }
        let text = [&self.title, &self.text].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join("\n");
        ([(self.app.clone(), true), (" has a message for you".into(), false)], text)
    }
}

// ---- The pop-up of Windows ----

/// Where it is out of sight. Windows puts it back by itself each time it opens.
const AWAY: i32 = 20000;
/// The window with the pop-ups of Windows, while it is known.
static POPUP: AtomicIsize = AtomicIsize::new(0);
/// Where Windows wanted it.
static WANTED: Mutex<(i32, i32)> = Mutex::new((0, 0));
/// Whether we may move it: not without being able to show the message, nor if it waits for an answer.
static OURS: AtomicBool = AtomicBool::new(false);
static OPENED: OnceLock<Sender<()>> = OnceLock::new();
static NEWS: Mutex<Vec<Message>> = Mutex::new(Vec::new());

fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}

/// shortcut: knows the window by its English title. With Windows in another language, it keeps its pop-ups and no balloons come.
fn find_popup() -> Option<HWND> {
    // SAFETY: the names are static.
    unsafe { FindWindowExW(None, None, w!("Windows.UI.Core.CoreWindow"), w!("New notification")).ok() }
}

fn is_up(h: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: fills in `cloaked`, whose size it is told.
    unsafe {
        let known = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).is_ok();
        known && cloaked == 0 && IsWindowVisible(h).as_bool()
    }
}

fn move_popup(h: HWND, (x, y): (i32, i32)) {
    // SAFETY: a plain call. A stale handle only makes it fail.
    let _ = unsafe { SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Takes it off the screen, and remembers where it was.
fn put_away(h: HWND) {
    let mut r = RECT::default();
    // SAFETY: fills in `r`.
    if unsafe { GetWindowRect(h, &mut r) }.is_ok() && r.left < AWAY / 2 {
        *WANTED.lock().unwrap() = (r.left, r.top);
        if OURS.load(Ordering::SeqCst) {
            move_popup(h, (AWAY, r.top));
        }
    }
}

fn give_back(h: HWND) {
    OURS.store(false, Ordering::SeqCst);
    move_popup(h, *WANTED.lock().unwrap());
}

unsafe extern "system" fn told(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || h.is_invalid() {
        return;
    }
    if POPUP.load(Ordering::SeqCst) != h.0 as isize {
        // Only these tell about windows of all programs.
        if event == EVENT_OBJECT_LOCATIONCHANGE || find_popup() != Some(h) {
            return;
        }
        POPUP.store(h.0 as isize, Ordering::SeqCst);
        follow(h);
    }
    if is_up(h) {
        put_away(h);
        if event != EVENT_OBJECT_LOCATIONCHANGE
            && let Some(to) = OPENED.get()
        {
            let _ = to.send(());
        }
    }
}

/// Hears whenever Windows moves it, which it does while it opens.
fn follow(h: HWND) {
    let mut process = 0;
    // SAFETY: plain calls, and `told` is a plain function. The hook of a process that ended does nothing.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut process));
        let what = EVENT_OBJECT_LOCATIONCHANGE;
        let _ = SetWinEventHook(what, what, None, Some(told), process, 0, WINEVENT_OUTOFCONTEXT);
    }
}

/// Moves the pop-up of Windows away as soon as it opens, on a thread that does nothing else.
fn watch_popup() {
    if let Some(h) = find_popup() {
        POPUP.store(h.0 as isize, Ordering::SeqCst);
        follow(h);
    }
    // SAFETY: the hooks stay until the process ends, and this is the plain message loop of this thread.
    unsafe {
        for (from, to) in [(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
            if SetWinEventHook(from, to, None, Some(told), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS).is_invalid() {
                eprintln!("Windows doesn't tell about its pop-ups");
            }
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
}

// ---- What is in it ----

fn read(n: &UserNotification) -> Result<Message> {
    let info = n.AppInfo()?;
    let mut texts = mail::texts(n)?.into_iter();
    let title = texts.next().unwrap_or_default();
    Ok(Message {
        id: info.AppUserModelId()?.to_string(),
        app: info.DisplayInfo()?.DisplayName()?.to_string(),
        title,
        text: texts.filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" "),
        to: 0,
    })
}

/// Those that weren't there before.
fn fresh(listener: &UserNotificationListener, seen: &mut HashSet<u32>) -> Result<Vec<UserNotification>> {
    let all: Vec<UserNotification> = listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?.into_iter().collect();
    let new: Vec<UserNotification> = all.iter().filter(|n| n.Id().is_ok_and(|id| !seen.contains(&id))).cloned().collect();
    *seen = all.iter().filter_map(|n| n.Id().ok()).collect();
    Ok(new)
}

fn part(all: &IUIAutomation, inside: &IUIAutomationElement, id: &str) -> Result<IUIAutomationElementArray> {
    // SAFETY: plain calls of COM objects that live.
    unsafe {
        let is = all.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BSTR::from(id)))?;
        inside.FindAll(TreeScope_Descendants, &is)
    }
}

/// Whether one of them waits for an answer, or `None` while Windows still fills its pop-up.
fn waits(all: &IUIAutomation, popup: HWND) -> Result<Option<bool>> {
    // SAFETY: as in `part`.
    unsafe {
        let inside = all.ElementFromHandle(popup)?;
        let count = |id| part(all, &inside, id)?.Length();
        Ok(if count("PriorityToastView")? > 0 { Some(true) } else { (count("NormalToastView")? > 0).then_some(false) })
    }
}

/// Opens a message as a click on the pop-up of Windows would, so that the program shows this very message.
/// `false` if that pop-up is gone.
fn open_in_popup(title: &str) -> Result<bool> {
    let Some(popup) = find_popup().filter(|h| is_up(*h)) else { return Ok(false) };
    // SAFETY: as in `part`.
    unsafe {
        let all: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let views = part(&all, &all.ElementFromHandle(popup)?, "NormalToastView")?;
        for n in 0..views.Length()? {
            let view = views.GetElement(n)?;
            let titles = part(&all, &view, "Title")?;
            if titles.Length()? > 0 && mail::tidy(&titles.GetElement(0)?.CurrentName()?.to_string()) == title {
                view.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke()?;
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Reads what is announced whenever Windows opens its pop-up.
/// shortcut: while that is open, a message that its program only wants in the list of Windows gets a balloon too.
fn read_news(opened: Receiver<()>) {
    // SAFETY: once, before anything of COM is used on this thread.
    let all: Result<IUIAutomation> = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
    };
    let (Ok(all), Some(listener)) = (all, mail::listener()) else {
        return eprintln!("Windows doesn't let us see the messages, so it shows them itself");
    };
    let mut seen = HashSet::new();
    if let Err(e) = fresh(&listener, &mut seen) {
        return eprintln!("can't read the messages: {e}");
    }
    OURS.store(true, Ordering::SeqCst);
    while opened.recv().is_ok() {
        let Some(popup) = find_popup() else { continue };
        let (began, mut found) = (Instant::now(), false);
        while is_up(popup) {
            let late = began.elapsed() > Duration::from_millis(1200);
            if OURS.load(Ordering::SeqCst) {
                match waits(&all, popup) {
                    Ok(Some(false)) => {}
                    Ok(None) if !late => {
                        std::thread::sleep(Duration::from_millis(30));
                        continue;
                    }
                    _ => give_back(popup),
                }
            }
            match fresh(&listener, &mut seen) {
                Ok(new) => {
                    found |= !new.is_empty();
                    // What Windows shows needs no balloon.
                    if OURS.load(Ordering::SeqCst) {
                        let quiet = pins::load().unwrap_or_default();
                        let new = new.iter().filter_map(|n| read(n).ok()).filter(|m| !quiet.is_quiet(&m.id));
                        NEWS.lock().unwrap().extend(new);
                        piece::wake();
                    }
                }
                Err(e) => eprintln!("can't read the messages: {e}"),
            }
            // Never hide what can't be shown.
            if !found && late && OURS.load(Ordering::SeqCst) {
                give_back(popup);
            }
            // A reminder may stay for hours.
            std::thread::sleep(Duration::from_millis(if OURS.load(Ordering::SeqCst) { 150 } else { 500 }));
        }
        OURS.store(true, Ordering::SeqCst);
    }
}

// ---- The balloons ----

struct Balloon {
    n: u64,
    message: Message,
    picture: Option<ImageId>,
    since: f64,
    /// When it goes, unless the mouse is on it.
    until: f64,
    gone: Option<f64>,
}

struct Menu {
    /// The balloon it belongs to.
    n: u64,
    at: Vec2,
    /// The click that opened it must not close it.
    new: bool,
}

#[derive(Clone)]
enum Act {
    Open,
    CloseAll,
    Quiet,
    Loud(String),
}

pub struct Balloons {
    hwnd: isize,
    all: Vec<Balloon>,
    count: u64,
    pictures: (Sender<(u64, Picture)>, Receiver<(u64, Picture)>),
    /// What the screen shows behind the window, blurred.
    behind: Option<ImageId>,
    glass: Option<ImageId>,
    paper: Option<ImageId>,
    menu: Option<Menu>,
    /// The parts of the window that take clicks.
    solid: Vec<RECT>,
    /// What opens a message. The tests put something else here.
    pub open: fn(Message),
}

impl Default for Balloons {
    fn default() -> Self {
        Balloons { hwnd: 0, all: Vec::new(), count: 0, pictures: channel(), behind: None, glass: None, paper: None, menu: None, solid: Vec::new(), open }
    }
}

pub fn run() -> std::result::Result<(), String> {
    rust_glass::run(Options { visible: false, ..piece::options(piece::BALLOONS) }, Balloons::default())
}

/// The color of a balloon from left to right, lighter in the middle.
fn glass() -> Picture {
    let width = 2 * BODY.width() as u32;
    let color = |x: u32| {
        let light = 1.0 - (2.0 * (x as f32 + 0.5) / width as f32 - 1.0).abs();
        let [r, g, b] = [(0x66, 0x8F), (0xA1, 0xCD), (0xF5, 0xFF)].map(|(a, b)| (a as f32 + (b - a) as f32 * light).round() as u8);
        [r, g, b, 255]
    };
    Picture { width, height: 1, rgba: (0..width).flat_map(color).collect() }
}

fn open(m: Message) {
    if m.to != 0 {
        return fluxer::show(m.to);
    }
    shell::aside(move || {
        let done = open_in_popup(&m.title).unwrap_or_else(|e| {
            eprintln!("can't open the message: {e}");
            false
        });
        if !done {
            apps::start(&apps::App { name: m.app, id: m.id });
        }
    });
}

/// Above the taskbar and beside the sidebar, if that is shown.
fn place() -> RECT {
    let (free, px) = (desk::area(), |v: f32| (v * desk::scale()).round() as i32);
    RECT { left: free.right - px(SIZE.x), right: free.right, top: free.bottom - px(SIZE.y), bottom: free.bottom }
}

impl Balloons {
    fn show(&self, on: bool) {
        // SAFETY: a plain call for our own window, which never takes the keyboard.
        let _ = unsafe { ShowWindow(hwnd(self.hwnd), if on { SW_SHOWNA } else { SW_HIDE }) };
    }

    #[cfg(test)]
    pub fn shown(&self) -> usize {
        self.all.len()
    }

    /// The newest is at the bottom, and at most three are shown.
    pub fn add(&mut self, time: f64, m: Message) {
        self.count += 1;
        let n = self.count;
        let person = pins::load().and_then(|p| p.people().find(|p| !p.picture.is_empty() && p.name.eq_ignore_ascii_case(&m.title)).cloned());
        let (to, id, someone) = (self.pictures.0.clone(), m.id.clone(), m.from_someone());
        shell::aside(move || {
            let own = person.filter(|_| someone).and_then(|p| picture::from_path(p.picture.as_ref(), 96, SIIGBF_THUMBNAILONLY));
            let icon = || picture::from_path(format!("shell:AppsFolder\\{id}").as_ref(), 48, SIIGBF_ICONONLY);
            if let Some(p) = own.or_else(icon).filter(|p| p.width.min(p.height) > 0) {
                let _ = to.send((n, p.square(50)));
                piece::wake();
            }
        });
        self.all.push(Balloon { n, message: m, picture: None, since: time, until: time + STAY, gone: None });
        for old in self.all.iter_mut().rev().filter(|b| b.gone.is_none()).skip(MOST) {
            old.gone = Some(time);
        }
    }

    /// Lets the mouse through where no balloon is.
    fn set_solid(&mut self, parts: &[Rect], scale: f32) {
        let px = |v: f32| (v * scale).round() as i32;
        let parts: Vec<RECT> = parts.iter().map(|r| RECT { left: px(r.min.x), top: px(r.min.y), right: px(r.max.x), bottom: px(r.max.y) }).collect();
        if self.hwnd == 0 || parts == self.solid {
            return;
        }
        // SAFETY: the parts are freed here, and the whole belongs to the window from then on.
        unsafe {
            let whole = CreateRectRgn(0, 0, 0, 0);
            for r in &parts {
                let one = CreateRectRgn(r.left, r.top, r.right, r.bottom);
                CombineRgn(Some(whole), Some(whole), Some(one), RGN_OR);
                let _ = DeleteObject(one.into());
            }
            if SetWindowRgn(hwnd(self.hwnd), Some(whole), true) == 0 {
                let _ = DeleteObject(whole.into());
            }
        }
        self.solid = parts;
    }

    fn act(&mut self, n: u64, act: Act, time: f64) {
        let Some(m) = self.all.iter().find(|b| b.n == n).map(|b| b.message.clone()) else { return };
        let (id, app) = (m.id.clone(), m.app.clone());
        match act {
            Act::Open => (self.open)(m),
            Act::Quiet | Act::Loud(_) => {
                let change = |p: &mut pins::Pins| match &act {
                    Act::Loud(id) => p.set_quiet(id, None),
                    _ => p.set_quiet(&id, Some(&app)),
                };
                if let Err(e) = pins::edit(change) {
                    eprintln!("can't keep that: {e}");
                }
            }
            Act::CloseAll => {}
        }
        for b in &mut self.all {
            let goes = match &act {
                Act::Open => b.n == n,
                Act::CloseAll => true,
                Act::Quiet => b.message.id == id,
                Act::Loud(_) => false,
            };
            if goes {
                b.gone.get_or_insert(time);
            }
        }
    }

    /// The menu of the arrow. Returns where it is.
    fn draw_menu(&mut self, ctx: &mut Context, screen: Rect) -> Option<Rect> {
        let mut menu = self.menu.take()?;
        let b = self.all.iter().find(|b| b.n == menu.n && b.gone.is_none())?;
        let app = if b.message.app.is_empty() { "this program" } else { &b.message.app };
        let mut items = vec![(format!("Open {app}"), Some(Act::Open)), ("Close all".into(), Some(Act::CloseAll)), (String::new(), None)];
        items.push((format!("No more balloons from {app}"), Some(Act::Quiet)));
        let pins = pins::load().unwrap_or_default();
        items.extend(pins.quiet().map(|(id, name)| (format!("Balloons from {name} again"), Some(Act::Loud(id.into())))));
        let rows: Vec<Row> = items.iter().map(|i| Row { text: i.0.clone(), line: i.1.is_none(), ..Default::default() }).collect();
        let id = Id::new("the menu");
        let layer = ctx.layer(id, Order::Popup);
        let mut ui = Ui::new(ctx, layer, id, screen);
        let want = menus::size(&mut ui, &rows).min(screen.size() - Vec2::splat(12.0));
        let at = vec2(menu.at.x.min(BODY.max.x - want.x), menu.at.y.min(screen.max.y - want.y - 8.0));
        let r = Rect::from_min_size(at, want);
        let _ = ui.interact(id.with("back"), r, Sense::Hover);
        let (mut chosen, mut picked) = (None, None);
        for (n, y, tall) in menus::places(&rows) {
            let Some(act) = &items[n].1 else { continue };
            let res = look::press(&mut ui, id.with(n), &rows[n].text, rect(r.min.x, r.min.y + y, want.x, tall));
            if res.hovered {
                chosen = Some(n);
            }
            if res.clicked {
                picked = Some(act.clone());
            }
        }
        if let Some(paper) = self.paper {
            menus::draw(&mut ui, r, &rows, chosen, 0.0, paper, None);
        }
        let time = ctx.time;
        match picked {
            Some(act) => self.act(menu.n, act, time),
            None if !menu.new && ctx.pressed_outside(r) => {}
            None => {
                menu.new = false;
                self.menu = Some(menu);
            }
        }
        ctx.request_repaint();
        self.menu.as_ref().map(|_| r)
    }

    /// One balloon with the corner of its design at `o`. Returns what was clicked: itself, the arrow or the cross.
    fn draw(&self, ui: &mut Ui, b: &Balloon, o: Vec2) -> [bool; 3] {
        let (body, white) = (BODY.translate(o), Color::WHITE);
        let (first, text) = b.message.lines();
        let id = Id::new(("balloon", b.n));
        let whole = look::press(ui, id, &format!("{}{}. {text}", first[0].0, first[1].0), body);
        let cross = look::press(ui, id.with("close"), "Close", rect(o.x + 262.0, o.y + 2.0, 17.0, 15.0));
        let arrow = look::press(ui, id.with("menu"), "Choices", rect(o.x + 247.0, o.y + 2.0, 15.0, 15.0));
        let mut p = ui.painter();
        // The body lets things through, but not its own shadow.
        let around = p.add_mask(body, 9.0, true, Feather::default());
        p.with_mask(around, |p| p.shadow(body.translate(vec2(2.0, 3.0)), 9.0, 4.0, Color::hex(0x062453).alpha(0.5)));
        if let Some(i) = self.behind {
            let at = |v: Vec2| vec2(v.x / SIZE.x, v.y / SIZE.y);
            p.image(body, 9.0, i, Rect { min: at(body.min), max: at(body.max) }, white);
        }
        if let Some(i) = self.glass {
            p.image(body, 9.0, i, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE.alpha(0.8));
        }
        let soft = p.add_mask(rect(body.min.x, o.y + 6.0, body.width(), 51.0), 0.0, false, Feather { top: 6.0, bottom: 6.0, ..Default::default() });
        p.with_mask(soft, |p| {
            for x in [body.min.x, body.max.x - 6.0] {
                let (none, light) = (Color::white(0.0), Color::white(0.42));
                p.gradient(rect(x, o.y + 6.0, 3.0, 51.0), 0.0, none, light, vec2(1.0, 0.0));
                p.gradient(rect(x + 3.0, o.y + 6.0, 3.0, 51.0), 0.0, light, none, vec2(1.0, 0.0));
            }
        });
        p.stroke(body.shrink(0.5), 8.5, 1.0, Color::hex(0xCBEEFF).alpha(0.55));
        let mut sign = |r: &Response, rows: &[(f32, f32, f32)]| {
            for (x, y, wide) in rows {
                let one = rect(o.x + x, o.y + y, *wide, 1.0);
                p.shadow(one, 0.0, 1.5, Color::hex(0x000F82).alpha(0.3));
            }
            for (x, y, wide) in rows {
                p.fill(rect(o.x + x, o.y + y, *wide, 1.0), 0.0, if r.hovered { white } else { SIGN.alpha(0.63) });
            }
        };
        sign(&arrow, &[(252.0, 8.0, 7.0), (253.0, 9.0, 5.0), (254.0, 10.0, 3.0), (255.0, 11.0, 1.0)]);
        let half = [(267.0, 5.0, 1.0), (266.0, 6.0, 3.0), (267.0, 7.0, 3.0), (267.0, 11.0, 3.0), (266.0, 12.0, 3.0), (266.0, 13.0, 2.0)];
        let mut rows = vec![(268.0, 8.0, 5.0), (269.0, 9.0, 3.0), (268.0, 10.0, 5.0)];
        rows.extend(half.iter().flat_map(|(x, y, wide)| [(*x, *y, *wide), (541.0 - x - wide, *y, *wide)]));
        sign(&cross, &rows);
        drop(p);
        // The name gets the room that the rest leaves.
        let style = |bold: bool| TextStyle::new(9.0).weight(if bold { Weight::Semibold } else { Weight::Regular });
        let rest: f32 = first.iter().filter(|t| !t.1).map(|t| ui.layout_text(&t.0, &style(false)).size.x).sum();
        let mut x = o.x + 14.0;
        for (words, bold) in &first {
            let room = if *bold { 230.0 - rest } else { 230.0 };
            look::faded(ui, words, style(*bold), white, x, o.y + 9.0, room, &look::ON_START);
            x += ui.layout_text(words, &style(*bold)).size.x.min(room);
        }
        let to = rect(o.x + 14.0, o.y + 24.5, 25.0, 25.0);
        if let Some(i) = b.picture {
            ui.painter().image(to, 0.0, i, rect(0.0, 0.0, 1.0, 1.0), white);
        }
        let l = look::shorten(ui, &text, &TextStyle::new(10.75).wrap(206.0), |l| l.size.y < 34.0);
        // One line is beside the middle of the picture.
        look::shaded(&mut ui.painter(), &l, vec2(o.x + 48.0, (to.center().y + 1.5 - l.size.y / 2.0).round()), white, &look::ON_START);
        let small = cross.hovered || arrow.hovered;
        [whole.clicked && !small, arrow.clicked, cross.clicked]
    }
}

impl App for Balloons {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        if let Some(h) = piece::dress(ctx, window, place(), true) {
            // That would also blur what is between the balloons.
            piece::blur(h, false);
            self.hwnd = h.0 as isize;
        }
        ctx.empty = true;
        let (to, opened) = channel();
        let _ = OPENED.set(to);
        std::thread::spawn(watch_popup);
        std::thread::spawn(move || read_news(opened));
        std::thread::spawn(|| {
            fluxer::ring::watch(|m| {
                NEWS.lock().unwrap().push(m);
                piece::wake();
            })
        });
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.glass = Some(glass().upload(ctx));
        self.paper = Some(menus::paper().upload(ctx));
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        let news = std::mem::take(&mut *NEWS.lock().unwrap());
        if self.all.is_empty() && !news.is_empty() {
            let r = place();
            piece::place(hwnd(self.hwnd), r);
            // shortcut: the picture behind stays while balloons are there, for a later one would show them too.
            if let Some(p) = picture::from_screen(r)
                && let Some(old) = self.behind.replace(p.blurred(1).upload(ctx))
            {
                ctx.remove_image(old);
            }
            self.show(true);
            ctx.empty = false;
        }
        for m in news {
            // The clock of the context stands still while nothing is drawn, so the balloon begins with its first frame.
            self.add(f64::NAN, m);
        }
        !self.all.is_empty()
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let (time, still, scale) = (ctx.time, shell::still(), ctx.pixels_per_point);
        for (n, p) in self.pictures.1.try_iter().collect::<Vec<_>>() {
            if let Some(b) = self.all.iter_mut().find(|b| b.n == n) {
                b.picture = Some(p.upload(ctx));
            }
        }
        for b in self.all.iter_mut() {
            if b.since.is_nan() {
                (b.since, b.until) = (time, time + STAY);
            }
            b.gone = b.gone.map(|g| if g.is_nan() { time } else { g });
        }
        let screen = Rect::from_min_size(Vec2::ZERO, SIZE);
        let menu = self.draw_menu(ctx, screen);
        let mut solid: Vec<Rect> = menu.into_iter().map(|r| r.expand(5.0)).collect();
        let on_menu = menu.is_some_and(|r| ctx.input.pointer.is_some_and(|p| r.contains(p)));
        let mut clicks = Vec::new();
        region(ctx, "balloons", screen, |ui| {
            let mut place = 0;
            for b in self.all.iter().rev() {
                let y = ui.ctx.animate(Id::new(("place", b.n)), SIZE.y - 69.0 - place as f32 * STEP, Tuning::SMOOTH);
                place += b.gone.is_none() as usize;
                let part = |since: f64, long: f64| if still { 1.0 } else { ((time - since) / long).clamp(0.0, 1.0) as f32 };
                let (come, go) = (part(b.since, COME), b.gone.map_or(0.0, |g| part(g, GO)));
                if come < 1.0 || b.gone.is_some() {
                    ui.ctx.request_repaint();
                }
                // Out of the sidebar.
                let o = vec2((1.0 - come).powi(3) * SIZE.x, y.round());
                ui.opacity = come * (1.0 - go);
                let clicked = self.draw(ui, b, o);
                if b.gone.is_none() {
                    solid.push(rect(0.0, y.round(), SIZE.x, 69.0));
                    clicks.push((b.n, clicked, o));
                }
            }
            ui.opacity = 1.0;
        });
        for (n, [whole, arrow, cross], o) in clicks {
            if whole {
                self.act(n, Act::Open, time);
            } else if cross && let Some(b) = self.all.iter_mut().find(|b| b.n == n) {
                b.gone = Some(time);
            } else if arrow {
                self.menu = Some(Menu { n, at: o + vec2(200.0, 16.0), new: true });
                ctx.request_repaint();
            }
        }
        // All wait while the mouse is on one of them.
        let held = on_menu || ctx.input.pointer.is_some_and(|p| solid.iter().any(|r| r.contains(p)));
        for b in self.all.iter_mut().filter(|b| b.gone.is_none()) {
            if held {
                b.until = b.until.max(time + 2.0);
            } else if time >= b.until {
                b.gone = Some(time);
                ctx.request_repaint();
            }
        }
        if let Some(next) = self.all.iter().filter(|b| b.gone.is_none()).map(|b| b.until).reduce(f64::min) {
            ctx.request_repaint_after(Duration::from_secs_f64((next - time).max(0.0)));
        }
        for b in self.all.extract_if(.., |b| b.gone.is_some_and(|g| still || time - g >= GO)) {
            b.picture.into_iter().for_each(|i| ctx.remove_image(i));
        }
        self.set_solid(&solid, scale);
        if self.all.is_empty() {
            self.menu = None;
            ctx.empty = true;
            self.show(false);
        }
    }
}
