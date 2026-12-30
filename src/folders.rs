//! Folders that any program opens come up in our file window. While the shell runs, Windows has us as the program for folders and drives,
//! so the Explorer isn't started for them. "Show in folder" and a few others ask the Explorer itself: for those, this waits for its new
//! window, which nobody gets to see, reads what it shows, and opens that place here instead. When the shell ends, all is as before.
//! Shift held down, or "Open this place in Windows Explorer", keeps the window of Windows. So does everything that is no folder.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::Registry::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};

use crate::{files, windows_list};

/// "This PC", "Home" and "Quick access". All of them are "my Stuff" here.
const STUFF: [&str; 3] = ["::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}", "::{679F85CB-0220-4080-B29B-5540CC05AAB6}"];

/// What a window of the Explorer shows.
#[derive(Debug, PartialEq)]
pub enum Shows {
    Stuff,
    /// A folder, and what is chosen in it.
    Folder(PathBuf, Option<PathBuf>),
    /// The Recycle Bin, a phone, an archive, or an item of the control panel.
    Other,
}

/// Whether the user turned this off. The file is beside the pins.
fn off_file() -> PathBuf {
    crate::pins::file().with_file_name("folders-in-explorer")
}

pub fn on() -> bool {
    !off_file().exists()
}

pub fn turn(on: bool) -> std::io::Result<()> {
    if on { std::fs::remove_file(off_file()) } else { std::fs::write(off_file(), "") }?;
    if on { ask_us() } else { restore() }
    Ok(())
}

/// Where Windows looks up, for the user, how folders, drives and the window of Windows key + E open.
const CLASSES: [&str; 3] = [r"Directory\shell", r"Drive\shell", r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell"];

fn verb(class: &str) -> &'static str {
    if class.starts_with("CLSID") { "opennewwindow" } else { "open" }
}

fn key(class: &str) -> HSTRING {
    HSTRING::from(format!(r"Software\Classes\{class}"))
}

/// What the user's part of the registry has there, without that of the whole computer.
fn value(key: &HSTRING, name: PCWSTR) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the buffer has the size that the call is told.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]))
}

fn set(key: &HSTRING, name: PCWSTR, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the text has the size that the call is told.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(wide.as_ptr().cast()), wide.len() as u32 * 2) }.ok()
}

/// How Windows shall start us, and whether something there is of us.
fn command() -> Option<String> {
    Some(format!("\"{}\" folder", std::env::current_exe().ok()?.display()))
}

/// Makes us the program for folders. What another program has set stays, and then only its window of the Explorer is waited for.
pub fn ask_us() {
    let Some(ours) = command() else { return };
    let mut changed = false;
    for class in CLASSES {
        let (shell, command) = (key(class), key(&format!(r"{class}\{}\command", verb(class))));
        let files = verb(class) == "open";
        let now = value(&command, PCWSTR::null());
        let default = value(&shell, PCWSTR::null()).filter(|d| !d.is_empty());
        if now.as_ref().is_some_and(|n| !n.starts_with(&ours)) || files && default.is_some_and(|d| d != "open") {
            continue;
        }
        let wanted = if files { format!("{ours} \"%1\"") } else { ours.clone() };
        if now.as_ref() == Some(&wanted) {
            continue;
        }
        changed = true;
        // Empty, or that of the whole computer would win, which starts the Explorer.
        let done = set(&command, w!("DelegateExecute"), "").and_then(|_| set(&command, PCWSTR::null(), &wanted));
        // Without it, a double click would do nothing but what the class of all folders says.
        if let Err(e) = done.and_then(|_| if files { set(&shell, PCWSTR::null(), "open") } else { Ok(()) }) {
            eprintln!("can't become the program for folders: {e}");
        }
    }
    tell(changed);
}

/// Folders open in the Explorer again. Only what is of us is taken away.
pub fn restore() {
    let Some(ours) = command() else { return };
    let mut changed = false;
    for class in CLASSES {
        let verb = verb(class);
        if value(&key(&format!(r"{class}\{verb}\command")), PCWSTR::null()).is_some_and(|n| n.starts_with(&ours)) {
            changed = true;
            // SAFETY: plain calls.
            unsafe {
                if verb == "open" {
                    let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key(class), PCWSTR::null());
                }
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &key(&format!(r"{class}\{verb}")));
            }
        }
    }
    tell(changed);
    // Those that nobody was to see, also the one that Windows keeps ready.
    // SAFETY: a plain call, and `show` is only called before it returns.
    unsafe {
        unsafe extern "system" fn show(h: HWND, _: LPARAM) -> BOOL {
            if unseen(h) {
                see_through(h, false);
            }
            true.into()
        }
        let _ = EnumWindows(Some(show), LPARAM(0));
    }
}

fn tell(changed: bool) {
    if changed {
        // SAFETY: a plain call.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// Windows writes a drive as "C:\", whose last sign then belongs to the text.
pub fn asked(text: &str) -> String {
    let text = text.trim_end_matches('"');
    if text.ends_with(':') { format!("{text}\\") } else { text.into() }
}

/// Windows was asked to open this. With Shift, the Explorer does it.
pub fn open(folder: Option<PathBuf>) -> std::result::Result<(), String> {
    // SAFETY: a plain call.
    if unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0 {
        in_explorer(folder.as_deref().map_or("shell:MyComputerFolder".as_ref(), |f| f.as_os_str()));
        return Ok(());
    }
    // Windows doesn't always let a new program come to the front. If the user has gone to another window meanwhile, ours stays behind that.
    // SAFETY: a plain call.
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    std::thread::spawn(move || {
        let ours = window_of(std::process::id(), || true);
        // SAFETY: a plain call.
        if let Some(ours) = ours.filter(|_| unsafe { GetForegroundWindow() }.0 as isize == front) {
            to_front(ours, HWND(front as _));
        }
    });
    files::run(folder, None)
}

/// Shows it in a window of the Explorer, which stays.
pub fn in_explorer(what: &std::ffi::OsStr) {
    let_next();
    if let Err(e) = Command::new("explorer.exe").arg(what).spawn() {
        eprintln!("can't start the Explorer: {e}");
    }
}

/// The next window of the Explorer stays, for the user asked for it.
pub fn let_next() {
    // SAFETY: the handle is closed. Without the piece that waits there is no such event, and nothing to tell.
    unsafe {
        if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\LongDays Explorer")) {
            let _ = SetEvent(e);
            let _ = CloseHandle(e);
        }
    }
}

pub fn is_explorer(h: HWND) -> bool {
    let mut name = [0; 32];
    // SAFETY: writes into the buffer.
    let n = unsafe { GetClassNameW(h, &mut name) } as usize;
    String::from_utf16_lossy(&name[..n]) == "CabinetWClass"
}

/// The view inside a window of the Explorer, once there is one.
fn view(h: HWND) -> Result<IFolderView2> {
    // SAFETY: plain calls of COM.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        for n in 0..all.Count()? {
            // One that is just closing is there without anything behind it.
            let Ok(one) = all.Item(&n.into()).and_then(|i| i.cast::<IWebBrowserApp>()) else { continue };
            if one.HWND().is_ok_and(|o| o.0 == h.0 as isize) {
                let browser: IShellBrowser = one.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
                return browser.QueryActiveShellView()?.cast();
            }
        }
    }
    Err(E_FAIL.into())
}

fn name(item: &IShellItem, form: SIGDN) -> Option<String> {
    // SAFETY: the text is copied and then freed.
    unsafe {
        let p = item.GetDisplayName(form).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn read(v: &IFolderView2) -> Result<Shows> {
    // SAFETY: plain calls of COM.
    unsafe {
        let here: IShellItem = v.GetFolder()?;
        if name(&here, SIGDN_DESKTOPABSOLUTEPARSING).is_some_and(|n| STUFF.iter().any(|s| s.eq_ignore_ascii_case(&n))) {
            return Ok(Shows::Stuff);
        }
        let Some(folder) = name(&here, SIGDN_FILESYSPATH).map(PathBuf::from).filter(|f| f.is_dir()) else { return Ok(Shows::Other) };
        let chosen = v.GetSelection(false).and_then(|s| s.GetItemAt(0)).ok();
        Ok(Shows::Folder(folder, chosen.and_then(|i| name(&i, SIGDN_FILESYSPATH)).map(PathBuf::from)))
    }
}

/// Waits until the window shows something. "Show in folder" chooses the file only after that, so there is a moment more for it.
pub fn look(h: HWND) -> Shows {
    let since = Instant::now();
    let mut shown: Option<Instant> = None;
    while since.elapsed() < Duration::from_secs(4) {
        match view(h).and_then(|v| read(&v)) {
            Ok(Shows::Folder(f, None)) => {
                if shown.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(250) {
                    return Shows::Folder(f, None);
                }
            }
            Ok(s) => return s,
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Shows::Other
}

/// Makes the window see-through, or shows it again. A hidden one would give the keyboard to some other window.
fn see_through(h: HWND, on: bool) {
    // SAFETY: plain calls. A stale handle only makes them fail.
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if on {
            SetWindowLongPtrW(h, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), if on { 0 } else { 255 }, LWA_ALPHA);
        if !on {
            SetWindowLongPtrW(h, GWL_EXSTYLE, style & !(WS_EX_LAYERED.0 as isize));
        }
    }
}

/// Whether this is a window that was made see-through here.
pub fn unseen(h: HWND) -> bool {
    let mut alpha = 255;
    // SAFETY: fills in `alpha`.
    is_explorer(h) && unsafe { GetLayeredWindowAttributes(h, None, Some(&mut alpha), None) }.is_ok() && alpha == 0
}

/// The window of this program, as soon as it can be seen.
fn window_of(program: u32, mut runs: impl FnMut() -> bool) -> Option<HWND> {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(6) && runs() {
        for w in windows_list::list() {
            let (h, mut id) = (HWND(w.handle as _), 0);
            // SAFETY: fills in `id`.
            unsafe { GetWindowThreadProcessId(h, Some(&mut id)) };
            if id == program {
                return Some(h);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    None
}

/// Brings our window to the front, in place of the one that is there.
fn to_front(ours: HWND, front: HWND) {
    // SAFETY: plain calls, and the threads are separated again.
    unsafe {
        // Only the one in front may bring another one there.
        let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        let joined = AttachThreadInput(me, other, true).as_bool();
        let _ = SetForegroundWindow(ours);
        if joined {
            let _ = AttachThreadInput(me, other, false);
        }
    }
}

/// Waits for the window of this program and brings it to the front, if `front` still is there.
pub fn bring(mut ours: Child, front: HWND) {
    if let Some(ours) = window_of(ours.id(), || matches!(ours.try_wait(), Ok(None)))
        // SAFETY: a plain call.
        && unsafe { GetForegroundWindow() } == front
    {
        to_front(ours, front);
    }
}

/// What is chosen on the desktop. Without a file behind it, as for the Recycle Bin, the path is empty.
pub fn on_desktop() -> Result<Vec<PathBuf>> {
    // SAFETY: plain calls of COM.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let (here, none, mut h) = (VARIANT::from(CSIDL_DESKTOP as i32), VARIANT::default(), 0);
        let one = all.FindWindowSW(&here, &none, SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = one.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let chosen = browser.QueryActiveShellView()?.cast::<IFolderView2>()?.GetSelection(false)?;
        (0..chosen.GetCount()?).map(|n| Ok(name(&chosen.GetItemAt(n)?, SIGDN_FILESYSPATH).unwrap_or_default().into())).collect()
    }
}

/// Opens in our window what this one shows, and closes it. Returns `false` if it stays.
pub fn take(h: HWND, open: impl Fn(Option<&Path>, Option<&Path>) -> Option<Child>) -> bool {
    see_through(h, true);
    let what = look(h);
    // SAFETY: plain calls.
    unsafe {
        if what == Shows::Other {
            see_through(h, false);
            return false;
        }
        let ours = match &what {
            Shows::Folder(f, chosen) => open(Some(f), chosen.as_deref()),
            _ => open(None, None),
        };
        // The Explorer stays in front until there is our window: some other one would come to the front meanwhile, and keep ours
        // behind it. If the user has gone to another window, ours stays behind that.
        if let Some(ours) = ours {
            bring(ours, h);
        }
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    true
}

thread_local!(static NEWS: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) });

unsafe extern "system" fn told(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        NEWS.with_borrow_mut(|n| n.push((event, h.0 as isize)));
    }
}

unsafe extern "system" fn each(h: HWND, seen: LPARAM) -> BOOL {
    // Windows keeps a hidden one ready, which is the next to be shown.
    // SAFETY: a plain call.
    if is_explorer(h) && unsafe { IsWindowVisible(h) }.as_bool() {
        // SAFETY: `run` passes its set, which outlives the call.
        unsafe { &mut *(seen.0 as *mut HashSet<isize>) }.insert(h.0 as isize);
    }
    true.into()
}

pub fn run() -> std::result::Result<(), String> {
    // Windows that were there before stay.
    let mut seen = HashSet::new();
    // SAFETY: once, before anything of COM is used on this thread. The hook stays until the process ends, `told` is a plain function,
    // and `each` is only called before `EnumWindows` returns.
    let wanted = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = EnumWindows(Some(each), LPARAM(&mut seen as *mut _ as isize));
        if SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE, None, Some(told), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS).is_invalid() {
            return Err("Windows doesn't tell about new windows".into());
        }
        CreateEventW(None, false, false, w!("Local\\LongDays Explorer")).map_err(|e| e.to_string())?
    };
    if on() {
        ask_us();
    }
    let mut m = MSG::default();
    loop {
        // SAFETY: the plain message loop of this thread, which calls `told`. `GetMessageW` would call it too, but not come back after that.
        unsafe {
            MsgWaitForMultipleObjects(None, false, INFINITE, QS_ALLINPUT);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        for (event, id) in NEWS.take() {
            let h = HWND(id as _);
            if event == EVENT_OBJECT_CREATE {
                // Before it is shown, so that it doesn't flash up.
                if is_explorer(h) && on() {
                    see_through(h, true);
                }
            } else if event == EVENT_OBJECT_DESTROY || event == EVENT_OBJECT_HIDE {
                seen.remove(&id);
            } else if event == EVENT_OBJECT_SHOW && is_explorer(h) && seen.insert(id) {
                // SAFETY: plain calls.
                let stays = unsafe { WaitForSingleObject(wanted, 0) == WAIT_OBJECT_0 || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0 };
                if !stays && on() {
                    take(h, files::show_with);
                } else if unseen(h) {
                    see_through(h, false);
                }
            }
        }
    }
}
