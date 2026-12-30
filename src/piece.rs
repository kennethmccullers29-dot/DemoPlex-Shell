//! What the windows of all pieces have in common: no frame, always in front, and messages between them.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};

use rust_glass::context::Waker;
use rust_glass::prelude::*;
use rust_glass::winit::platform::windows::{CornerPreference, WindowExtWindows};
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{GetCurrentProcess, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, TerminateProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, s, w};

/// Titles of the windows, by which the pieces find each other.
pub const PARENT: &str = "LongDays Parent";
pub const BAR: &str = "LongDays Taskbar";
pub const START: &str = "LongDays Start";
pub const SIDE: &str = "LongDays Sidebar";
pub const MUSIC: &str = "LongDays Music";
pub const MENUS: &str = "LongDays Menus";
pub const BALLOONS: &str = "LongDays Balloons";
/// The preview of a window over its button.
pub const PREVIEW: &str = "LongDays Preview";
pub const TILES: &str = "Add or Remove Bar Tiles";
/// What the taskbar leaves at our own windows: where their button begins, and its width, in pixels.
pub const BUTTON: PCWSTR = w!("LongDays Button");

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(usize)]
pub enum Message {
    ToggleStart = 1,
    Quit = 2,
    CloseStart = 3,
    /// To the taskbar, which hides the sidebar or brings it back.
    ToggleSide = 4,
    /// To the sidebar, which reads the pins again.
    PinsChanged = 5,
    /// To the sidebar, which slides out and hides, or comes back.
    HideSide = 6,
    ShowSide = 7,
    /// To the list of music, which comes out of the sidebar, or goes back. With it comes the height of the tile.
    ToggleMusic = 8,
    CloseMusic = 9,
    /// To the same window, for the card of a contact. With it comes the height, and above 16 bits, who it is.
    ToggleCard = 10,
    /// To the preview. With the first one comes what `preview::pack` makes.
    ShowPreview = 11,
    HidePreview = 12,
    /// To the preview before `ShowPreview`, for each window of the group: the window and its number, from 0.
    InPreview = 13,
}

/// The number that Windows gave our message.
pub fn number() -> u32 {
    static NUMBER: OnceLock<u32> = OnceLock::new();
    // SAFETY: the name is static.
    *NUMBER.get_or_init(|| unsafe { RegisterWindowMessageW(w!("LongDays")) })
}

pub fn find(title: &str) -> Option<HWND> {
    // SAFETY: the title lives until the call returns.
    unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(title)).ok() }
}

pub fn send(to: &str, message: Message) {
    send_with(to, message, 0);
}

/// With a number, which the other one finds in `GIVEN`.
pub fn send_with(to: &str, message: Message, number_for_it: isize) {
    if let Some(h) = find(to) {
        // SAFETY: posting shares no memory.
        let _ = unsafe { PostMessageW(Some(h), number(), WPARAM(message as usize), LPARAM(number_for_it)) };
    }
}

static WAKER: OnceLock<Waker> = OnceLock::new();
/// The last number that came with a message.
pub static GIVEN: AtomicIsize = AtomicIsize::new(0);
/// The windows that came with `InPreview`.
pub static GROUP: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static INBOX: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Asks for a call of `App::woken`.
pub fn wake() {
    if let Some(w) = WAKER.get() {
        w.wake();
    }
}

/// Whether `message` came in since the last call.
pub fn received(message: Message) -> bool {
    let mut inbox = INBOX.lock().unwrap();
    let before = inbox.len();
    inbox.retain(|m| *m != message as usize);
    before != inbox.len()
}

/// Ends the program when all is done. Leaving in the usual way unloads the graphics drivers, which crash at that and keep
/// the program for seconds, until Windows has reported it.
pub fn end() -> ! {
    // SAFETY: ends this process only. Nothing of it runs after that.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::exit(0)
}

/// Ends this process with the parent, after it has put back what it changed.
pub fn end_with(parent: u32, restore: Option<fn()>) {
    // SAFETY: the handle is only used in the thread, which waits for as long as the process runs.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, parent) }.map(|h| h.0 as isize);
    std::thread::spawn(move || {
        if let Ok(h) = handle {
            unsafe { WaitForSingleObject(windows::Win32::Foundation::HANDLE(h as _), INFINITE) };
        }
        if let Some(restore) = restore {
            restore();
        }
        end();
    });
}

pub fn options(title: &str) -> Options {
    Options {
        title: title.into(),
        size: (100.0, 30.0),
        min_size: (1.0, 1.0),
        transparent: true,
        title_bar_follows_theme: false,
        ..Default::default()
    }
}

/// Turns the window into a piece of the desktop at `rect`, in pixels. With `quiet`, a click on it leaves
/// the keyboard with the window that has it.
pub fn dress(ctx: &Context, window: &Host, rect: RECT, quiet: bool) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else { return None };
    let hwnd = HWND(handle.hwnd.get() as _);
    if let Some(w) = ctx.waker() {
        let _ = WAKER.set(w);
    }
    // SAFETY: the window is alive and belongs to this thread, and `piece_proc` keeps no data.
    let _ = unsafe { SetWindowSubclass(hwnd, Some(piece_proc), 1, quiet as usize) };
    // These also make winit write the styles, which `piece_proc` completes.
    window.set_decorations(false);
    window.set_resizable(false);
    window.set_corner_preference(CornerPreference::DoNotRound);
    window.set_border_color(None);
    if quiet {
        blur(hwnd, true);
    }
    place(hwnd, rect);
    Some(hwnd)
}

/// Whether the window of this process has the blur.
static BLURRED: AtomicBool = AtomicBool::new(false);

/// Lets Windows blur what is behind the window. The documented ways only do that for the window in front.
pub fn blur(hwnd: HWND, on: bool) {
    BLURRED.store(on, Ordering::Relaxed);
    #[repr(C)]
    struct Accent(u32, u32, u32, u32);
    #[repr(C)]
    struct Attribute(u32, *mut Accent, usize);
    type Set = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;
    // SAFETY: the function has had this form since Windows 7, and what it gets lives until it returns. Without it, nothing is blurred.
    unsafe {
        let Some(f) = GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, s!("SetWindowCompositionAttribute"))) else { return };
        let set: Set = std::mem::transmute(f);
        // 3: blur behind, 19: the accent.
        let mut accent = Accent(if on { 3 } else { 0 }, 0, 0, 0);
        let _ = set(hwnd, &mut Attribute(19, &mut accent, size_of::<Accent>()));
    }
}

/// Blurs the new wallpaper when it changes. Windows keeps the old one in the blur, sometimes for a minute, until that is set again.
pub fn follow_wallpaper(hwnd: isize) {
    std::thread::spawn(move || {
        let Some(themes) = std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join(r"Microsoft\Windows\Themes")) else { return };
        crate::shell::watch(&themes, false, |changed| {
            // More than once, for the new one may still be fading in.
            for _ in 0..if changed { 5 } else { 0 } {
                if BLURRED.load(Ordering::Relaxed) {
                    blur(HWND(hwnd as _), false);
                    blur(HWND(hwnd as _), true);
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            true
        });
    });
}

pub fn place(hwnd: HWND, r: RECT) {
    // SAFETY: a plain call. A stale handle only makes it fail.
    let _ = unsafe {
        SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_FRAMECHANGED)
    };
}

/// After the screen changed its size.
pub fn place_if_moved(hwnd: isize, to: RECT) {
    let (h, mut r) = (HWND(hwnd as _), RECT::default());
    // SAFETY: fills in `r`.
    if unsafe { GetWindowRect(h, &mut r) }.is_ok() && r != to {
        place(h, to);
    }
}

unsafe extern "system" fn piece_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, quiet: usize) -> LRESULT {
    let quiet = quiet != 0;
    // SAFETY: Windows calls this with the arguments that belong to the message.
    unsafe {
        match m {
            // winit writes all styles whenever one changes, so ours are added each time.
            WM_STYLECHANGING if w.0 as i32 == GWL_EXSTYLE.0 => {
                let r = DefSubclassProc(h, m, w, l);
                let s = &mut *(l.0 as *mut STYLESTRUCT);
                s.styleNew = (s.styleNew | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
                if quiet {
                    s.styleNew |= WS_EX_NOACTIVATE.0;
                }
                return r;
            }
            WM_MOUSEACTIVATE if quiet => return LRESULT(MA_NOACTIVATE as isize),
            // Closing is up to the parent.
            WM_CLOSE => return LRESULT(0),
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => wake(),
            _ if m == number() && w.0 == Message::InPreview as usize => {
                let (handle, n, _) = crate::preview::unpack(l.0);
                let mut group = GROUP.lock().unwrap();
                group.truncate(n as usize);
                group.push(handle);
                return LRESULT(0);
            }
            _ if m == number() => {
                if l.0 != 0 {
                    GIVEN.store(l.0, Ordering::Relaxed);
                }
                INBOX.lock().unwrap().push(w.0);
                wake();
                return LRESULT(0);
            }
            _ => {}
        }
        DefSubclassProc(h, m, w, l)
    }
}
