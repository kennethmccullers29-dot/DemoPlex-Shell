//! Starts the pieces, restarts one that crashes, and puts the desktop back at the end. It draws nothing,
//! so it is also the one that listens for the Windows key: a slow listener would slow down all typing.

use std::cell::Cell;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use crate::desk;
use crate::piece::{self, Message};

/// Gives up on pieces that keep crashing.
#[derive(Default)]
pub struct Restarts(Vec<Instant>);

impl Restarts {
    pub fn allow(&mut self, now: Instant) -> bool {
        self.0.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        self.0.push(now);
        self.0.len() <= 3
    }
}

fn say(text: &str) {
    // SAFETY: the text lives until the box is closed.
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("LongDays"), MB_ICONINFORMATION) };
}

fn is_running(exe: &str) -> bool {
    // SAFETY: the entry has its size, and the handle is closed.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut e).is_ok();
        let mut found = false;
        while more && !found {
            let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            found = String::from_utf16_lossy(&e.szExeFile[..end]).eq_ignore_ascii_case(exe);
            more = Process32NextW(list, &mut e).is_ok();
        }
        let _ = CloseHandle(list);
        found
    }
}

fn spawn(name: &str) -> Result<Child, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe).args([name, &std::process::id().to_string()]).spawn().map_err(|e| e.to_string())
}

/// Puts the desktop back however `run` ends, a panic included.
struct Desktop(Vec<(&'static str, Child)>);

impl Drop for Desktop {
    fn drop(&mut self) {
        for (_, c) in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
        desk::restore();
        crate::folders::restore();
    }
}

pub fn run() -> Result<(), String> {
    // SAFETY: the name is static. The mutex is never closed, so it lasts as long as the process.
    let first = unsafe { CreateMutexW(None, false, w!("Local\\LongDays")).is_ok() && GetLastError() != ERROR_ALREADY_EXISTS };
    if !first {
        return Ok(());
    }
    if is_running("WacOSShell.exe") {
        say("WacOS is running. Quit it first (Ctrl+Alt+Shift+F12), then start LongDays again.");
        return Ok(());
    }
    if let Err(e) = crate::pins::move_in(crate::pins::file().parent().unwrap()) {
        say(&format!("Your settings could not be moved to the new name, so LongDays did not start: {e}"));
        return Ok(());
    }
    crate::post::move_in();
    window()?;
    // SAFETY: the hook stays until the process ends, and `on_key` is a plain function.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) };
    if let Err(e) = &hook {
        eprintln!("the Windows key can't open Start: {e}");
    }
    let mut desktop = Desktop(Vec::new());
    for name in ["bar", "start", "side", "music", "menus", "balloons", "folders", "preview"] {
        desktop.0.push((name, spawn(name)?));
    }
    let mut restarts = Restarts::default();
    loop {
        let handles: Vec<HANDLE> = desktop.0.iter().map(|(_, c)| HANDLE(c.as_raw_handle())).collect();
        // SAFETY: the children keep their handles open while this waits.
        let woke = unsafe { MsgWaitForMultipleObjects(Some(&handles), false, INFINITE, QS_ALLINPUT) };
        let ended = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if let Some((name, child)) = desktop.0.get_mut(ended) {
            if !restarts.allow(Instant::now()) {
                drop(desktop);
                say("LongDays kept crashing, so it quit. Your Windows taskbar is back.");
                return Ok(());
            }
            *child = spawn(name)?;
        } else if ended > desktop.0.len() {
            return Err("waiting failed".into());
        }
        let mut m = MSG::default();
        // SAFETY: the plain message loop of this thread.
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            if m.message == WM_QUIT {
                return Ok(());
            }
            unsafe { DispatchMessageW(&m) };
        }
    }
}

/// A window that is never shown, for messages.
fn window() -> Result<(), String> {
    // SAFETY: the class and its name are static, and `parent_proc` keeps no data.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(parent_proc), hInstance: instance, lpszClassName: w!("LongDaysParent"), ..Default::default() };
        RegisterClassW(&class);
        let title = HSTRING::from(piece::PARENT);
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, &title, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
            .map_err(|e| e.to_string())?;
        let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        if let Err(e) = RegisterHotKey(Some(h), 1, keys, b'Q' as u32) {
            eprintln!("Ctrl+Alt+Shift+Q is taken: {e}");
        }
    }
    Ok(())
}

unsafe extern "system" fn parent_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: plain calls with the arguments of the message.
    unsafe {
        match m {
            WM_HOTKEY => PostQuitMessage(0),
            // Windows is about to end this process without another word.
            WM_ENDSESSION if w.0 != 0 => {
                desk::restore();
                crate::folders::restore();
            }
            _ if m == piece::number() && w.0 == Message::Quit as usize => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    LRESULT(0)
}

/// Whether the Windows key went down and up with nothing in between.
#[derive(Default, Clone, Copy)]
pub struct Alone(bool);

impl Alone {
    /// Takes a key press or release, and returns `true` if Start should open.
    pub fn key(&mut self, windows_key: bool, down: bool) -> bool {
        let tapped = windows_key && !down && self.0;
        self.0 = windows_key && down;
        tapped
    }
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    thread_local!(static ALONE: Cell<Alone> = const { Cell::new(Alone(false)) });
    // SAFETY: for HC_ACTION, Windows passes a KBDLLHOOKSTRUCT.
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            let ours = k.dwExtraInfo == OURS;
            let key = VIRTUAL_KEY(k.vkCode as u16);
            let mut alone = ALONE.get();
            let tapped = !ours && alone.key(key == VK_LWIN || key == VK_RWIN, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
            if !ours {
                ALONE.set(alone);
            }
            if tapped {
                piece::send(piece::START, Message::ToggleStart);
                // Windows opens its own Start unless another key was pressed in between. This one means nothing.
                let press = |vk, flags| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } },
                };
                let nothing = VIRTUAL_KEY(0xE8);
                let up = KEYEVENTF_KEYUP;
                SendInput(&[press(nothing, KEYBD_EVENT_FLAGS(0)), press(nothing, up), press(key, up | KEYEVENTF_EXTENDEDKEY)], size_of::<INPUT>() as i32);
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// Marks the keys that `on_key` sends.
const OURS: usize = 0x4c44;
