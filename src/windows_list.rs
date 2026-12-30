//! The windows that belong in the taskbar.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWM_CLOAKED_APP, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::SIIGBF_ICONONLY;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

use crate::picture::{self, Picture};

/// What decides whether a window gets a button.
#[derive(Clone, Default)]
pub struct Facts {
    pub title: String,
    pub visible: bool,
    /// Kept hidden by Windows, such as a window on another desktop or a suspended app.
    pub cloaked: bool,
    pub owned: bool,
    pub tool: bool,
    /// Asks for a button in any case.
    pub app: bool,
}

pub fn belongs_in_bar(w: &Facts) -> bool {
    w.visible && !w.cloaked && !w.title.trim().is_empty() && (w.app || !w.owned && !w.tool)
}

#[derive(Clone, PartialEq, Debug)]
pub struct Win {
    /// The handle as a number.
    pub handle: isize,
    pub title: String,
    /// Its file, or empty if not known yet. Windows of the same one share a group.
    pub program: String,
}

pub fn hwnd(handle: isize) -> HWND {
    HWND(handle as _)
}

pub fn title(h: HWND) -> String {
    let mut title = [0u16; 256];
    // SAFETY: a plain call. The buffer knows its length.
    let n = unsafe { GetWindowTextW(h, &mut title) };
    String::from_utf16_lossy(&title[..n.max(0) as usize])
}

fn facts(h: HWND) -> Facts {
    // SAFETY: plain calls that fill in what they get, whose size is given.
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        Facts {
            title: title(h),
            visible: IsWindowVisible(h).as_bool(),
            // Ours do that themselves for a moment on their way out of the taskbar.
            cloaked: cloaked != 0 && (cloaked != DWM_CLOAKED_APP || GetPropW(h, crate::piece::BUTTON).is_invalid()),
            owned: GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()),
            tool: style.contains(WS_EX_TOOLWINDOW),
            app: style.contains(WS_EX_APPWINDOW),
        }
    }
}

/// All windows with a button, in no fixed order.
pub fn list() -> Vec<Win> {
    unsafe extern "system" fn add(h: HWND, to: LPARAM) -> BOOL {
        let f = facts(h);
        if belongs_in_bar(&f) && !crate::folders::unseen(h) {
            // SAFETY: `list` passes a vector that outlives the enumeration.
            unsafe { &mut *(to.0 as *mut Vec<Win>) }.push(Win { handle: h.0 as isize, title: f.title, program: String::new() });
        }
        true.into()
    }
    let mut found = Vec::new();
    // SAFETY: `found` outlives the call, which runs `add` on this thread.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut found as isize)) };
    found
}

/// Keeps the buttons where they are: windows that were there stay in order, new ones go to the end.
pub fn merge(old: &[Win], mut new: Vec<Win>) -> Vec<Win> {
    let mut all = Vec::with_capacity(new.len());
    for o in old {
        if let Some(i) = new.iter().position(|n| n.handle == o.handle) {
            all.push(Win { program: o.program.clone(), ..new.swap_remove(i) });
        }
    }
    new.sort_by_key(|w| w.handle);
    all.extend(new);
    all
}

pub fn icon(handle: isize) -> Option<Picture> {
    let h = hwnd(handle);
    // SAFETY: plain calls. The icon stays with the window, `from_icon` copies it.
    unsafe {
        for kind in [ICON_SMALL2, ICON_SMALL, ICON_BIG] {
            let mut icon = 0;
            // A window that hangs must not hang the taskbar.
            SendMessageTimeoutW(h, WM_GETICON, WPARAM(kind as usize), LPARAM(0), SMTO_ABORTIFHUNG, 50, Some(&mut icon));
            if icon != 0 {
                return picture::from_icon(HICON(icon as _));
            }
        }
        let icon = GetClassLongPtrW(h, GCLP_HICONSM);
        if icon != 0 {
            return picture::from_icon(HICON(icon as _));
        }
        picture::from_path(program(handle)?.as_ref(), 32, SIIGBF_ICONONLY)
    }
}

/// The file of the program that the window belongs to.
fn program(handle: isize) -> Option<String> {
    // SAFETY: plain calls. The handle of the process is closed, and `n` is the size of the buffer.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(handle), Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut path, mut n) = ([0u16; 1024], 1024);
        let known = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n);
        let _ = CloseHandle(process);
        known.ok()?;
        Some(String::from_utf16_lossy(&path[..n as usize]))
    }
}

/// Fills in the programs of new windows.
pub fn name_programs(windows: &mut [Win]) {
    for w in windows.iter_mut().filter(|w| w.program.is_empty()) {
        w.program = match program(w.handle) {
            // This one shows the windows of all apps from the Store.
            Some(p) if !p.to_lowercase().ends_with("\\applicationframehost.exe") => p,
            _ => format!("window {}", w.handle),
        };
    }
}

/// Numbers of the windows, those of one program together, in the order in which the programs came.
pub fn groups(windows: &[Win]) -> Vec<Vec<usize>> {
    let mut all: Vec<Vec<usize>> = Vec::new();
    for (i, w) in windows.iter().enumerate() {
        match all.iter_mut().find(|g| windows[g[0]].program == w.program) {
            Some(g) => g.push(i),
            None => all.push(vec![i]),
        }
    }
    all
}

pub fn front() -> isize {
    // SAFETY: a plain call.
    unsafe { GetForegroundWindow().0 as isize }
}

/// What a click on the button does.
pub fn switch(handle: isize, is_front: bool) {
    let h = hwnd(handle);
    // SAFETY: plain calls. A stale handle only makes them fail.
    unsafe {
        if is_front {
            return resize(handle, SC_MINIMIZE, SW_MINIMIZE);
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

/// Another size for a window. Ours take a command, which they do with an animation. With other programs that never
/// arrives in newer versions of Windows, not even the one to close.
fn resize(handle: isize, ours: u32, others: SHOW_WINDOW_CMD) {
    let h = hwnd(handle);
    // SAFETY: plain calls, and posting shares no memory. A stale handle only makes them fail.
    unsafe {
        if GetPropW(h, crate::piece::BUTTON).is_invalid() {
            let _ = ShowWindowAsync(h, others);
        } else {
            let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(ours as usize), LPARAM(0));
        }
    }
}

/// Asks the window to close, as its own cross does. It may still ask the user whether to save something.
pub fn close(handle: isize) {
    // SAFETY: posting shares no memory.
    let _ = unsafe { PostMessageW(Some(hwnd(handle)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Restore,
    Minimize,
    Maximize,
    Close,
    CloseAll,
}

/// The size of a window now, and which ones it can have.
#[derive(Clone, Copy, Default)]
pub struct Sizes {
    pub minimized: bool,
    pub maximized: bool,
    pub can_minimize: bool,
    pub can_maximize: bool,
}

pub fn sizes(handle: isize) -> Sizes {
    let h = hwnd(handle);
    // SAFETY: plain calls.
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        Sizes { minimized: IsIconic(h).as_bool(), maximized: IsZoomed(h).as_bool(), can_minimize: style.contains(WS_MINIMIZEBOX), can_maximize: style.contains(WS_MAXIMIZEBOX) }
    }
}

/// The menu of a button in a group of `count`, where `None` is a line.
pub fn menu(s: Sizes, count: usize) -> Vec<Option<(String, Do)>> {
    let mut all = Vec::new();
    let mut add = |there: bool, name: &str, what: Do| all.extend(there.then(|| Some((name.to_string(), what))));
    add(s.minimized || s.maximized, "Restore", Do::Restore);
    add(!s.minimized && s.can_minimize, "Minimize", Do::Minimize);
    add(!s.minimized && !s.maximized && s.can_maximize, "Maximize", Do::Maximize);
    if !all.is_empty() {
        all.push(None);
    }
    all.push(Some(("Close".into(), Do::Close)));
    if count > 1 {
        all.push(Some((format!("Close all {count} windows"), Do::CloseAll)));
    }
    all
}

/// Shows the menu of a button at the mouse, over our window `own`, and does what is chosen. `group` has the window too.
pub fn ask(own: isize, handle: isize, group: &[isize]) {
    let before = front();
    let items = menu(sizes(handle), group.len());
    let names: Vec<(&str, bool)> = items.iter().map(|i| (i.as_ref().map_or("", |i| &i.0[..]), false)).collect();
    let what = crate::shell::choose(own, &names).and_then(|n| items[n].as_ref()).map(|i| i.1);
    // The menu took the keyboard.
    // SAFETY: a plain call. A stale handle only makes it fail.
    let _ = unsafe { SetForegroundWindow(hwnd(before)) };
    if let Some(what) = what {
        act(handle, what, group);
    }
}

pub fn act(handle: isize, what: Do, group: &[isize]) {
    match what {
        Do::Restore if sizes(handle).minimized => switch(handle, false),
        Do::Restore => resize(handle, SC_RESTORE, SW_RESTORE),
        Do::Minimize => switch(handle, true),
        Do::Maximize => {
            switch(handle, false);
            resize(handle, SC_MAXIMIZE, SW_MAXIMIZE);
        }
        Do::Close => close(handle),
        Do::CloseAll => group.iter().for_each(|w| close(*w)),
    }
}

/// Whether the window in front covers the whole main screen, such as a game or a video.
pub fn is_full_screen(handle: isize) -> bool {
    let h = hwnd(handle);
    let (mut r, s) = (Default::default(), crate::desk::screen());
    let mut class = [0u16; 32];
    // SAFETY: plain calls that fill in what they get.
    unsafe {
        if handle == 0 || !IsWindowVisible(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let n = GetClassNameW(h, &mut class);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        // The desktop itself also has that size.
        r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom && class != "Progman" && class != "WorkerW"
    }
}
