//! "my Login Screen": turns our sign-in screen of Windows on and off, which is a project of its own beside this one. Its program
//! `undologin.exe` does all of the work and keeps the way back. Windows asks for an administrator each time.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use rust_glass::prelude::*;
use rust_glass::winit::event::WindowEvent;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND};
use windows::Win32::Storage::FileSystem::GetFileAttributesW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, w};

use crate::tiles::FRAME;
use crate::window::{self, LIGHT, PARTS, PARTS_SIZE};
use crate::{look, piece};

const TITLE: &str = "my Login Screen";
pub const SIZE: Vec2 = vec2(600.0, 420.0);
const DEEP: Color = Color::hex(0x13529D);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    /// Its files aren't there.
    #[default]
    Missing,
    Off,
    /// It ends by itself.
    Trial,
    On,
    /// Something else has taken its place, such as the one of WacOS.
    Foreign,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Try,
    Keep,
    Undo,
}

/// What the registry says about both parts of the login, whether a trial runs, and whether the files are there.
pub fn state(parts: &[String; 2], trial: bool, built: bool) -> State {
    let ends = |with: &str| parts.iter().map(|p| p.to_lowercase().ends_with(with)).collect::<Vec<_>>();
    if ends("\\longhornlogin.dll").contains(&true) {
        return if trial { State::Trial } else { State::On };
    }
    if !(ends("\\windows.ui.logon.dll")[0] && ends("\\logoncontroller.dll")[1]) {
        return State::Foreign;
    }
    if built { State::Off } else { State::Missing }
}

// shortcut: the login lies beside this project, copy it to a place of its own when this gets an installer.
fn home() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("longhorn-login")
}

fn tool() -> PathBuf {
    home().join("build\\undologin.exe")
}

fn login() -> PathBuf {
    home().join("authux\\x64\\Release.GE\\AuthUX.dll")
}

fn now() -> State {
    let part = |name: &str| {
        let key = HSTRING::from(format!("SOFTWARE\\Microsoft\\WindowsRuntime\\ActivatableClassId\\Windows.Internal.UI.Logon.Controller.{name}"));
        let (mut text, mut size) = ([0u16; 512], 1024);
        // SAFETY: the buffer is as long as `size` says.
        let _ = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &key, w!("DllPath"), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
        String::from_utf16_lossy(&text).trim_end_matches('\0').to_string()
    };
    // Only an administrator can read the task, but not finding it is something else than not being let in.
    // SAFETY: a plain call.
    let trial = unsafe { GetFileAttributesW(w!("C:\\Windows\\System32\\Tasks\\Longhorn Login trial")) } != u32::MAX
        || windows::core::Error::from_thread().code() != ERROR_FILE_NOT_FOUND.to_hresult();
    state(&["LogonUX", "LockScreenHost"].map(part), trial, tool().is_file() && login().is_file())
}

/// Runs the program as an administrator, and says what came of it.
fn work(what: Do) -> String {
    let args = match what {
        Do::Try => format!("install \"{}\" quiet", login().display()),
        Do::Keep => "keep quiet".into(),
        Do::Undo => "quiet".into(),
    };
    let (file, args) = (HSTRING::from(tool().as_path()), HSTRING::from(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let mut code = 1;
    // SAFETY: the texts live until the call returns, and the handle is closed.
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            return if e.code() == ERROR_CANCELLED.to_hresult() { "Nothing was changed.".into() } else { format!("Windows could not start it: {}", e.message()) };
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    match (code, what) {
        (0, Do::Try) => "It is on. Press Ctrl+Alt+Del to look at it, then Cancel. After that, press Win+L and sign in.",
        (0, Do::Keep) => "It stays, also after a restart.",
        (0, Do::Undo) => "Windows has its own login screen again.",
        _ => "That did not work. What is on now is shown above. \u{201C}undo-login.cmd\u{201D} in the folder of the login says more.",
    }
    .into()
}

#[derive(Default)]
pub struct Login {
    state: State,
    told: String,
    busy: Option<Receiver<String>>,
    /// The frame and the parts.
    art: Option<[ImageId; 2]>,
    hwnd: isize,
}

/// Opens the window, as a process of its own.
pub fn show() {
    if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("login").spawn()) {
        eprintln!("can't open my Login Screen: {e}");
    }
}

pub fn run() -> Result<(), String> {
    let options = Options { title: TITLE.into(), size: (SIZE.x, SIZE.y), min_size: (SIZE.x, SIZE.y), ..piece::options(TITLE) };
    rust_glass::run(options, Login::new(now(), String::new()))
}

impl Login {
    pub fn new(state: State, told: String) -> Login {
        Login { state, told, ..Default::default() }
    }

    fn start(&mut self, ctx: &Context, what: Do) {
        let ((send, news), waker) = (channel(), ctx.waker());
        std::thread::spawn(move || {
            let _ = send.send(work(what));
            if let Some(w) = waker {
                w.wake();
            }
        });
        self.told = "Windows asks whether this may change your computer\u{2026}".into();
        self.busy = Some(news);
    }

    /// The buttons that make sense now.
    pub fn choices(&self) -> &'static [(&'static str, Do)] {
        match self.state {
            State::Off => &[("Turn On for 10 Minutes", Do::Try)],
            State::Trial => &[("Keep It", Do::Keep), ("Back to Windows\u{2019} Own", Do::Undo)],
            State::On => &[("Back to Windows\u{2019} Own", Do::Undo)],
            State::Missing | State::Foreign => &[],
        }
    }
}

impl App for Login {
    fn window_created(&mut self, _: &mut Context, window: &Host) {
        self.hwnd = window::dress(window, SIZE, false, 0.0).unwrap_or_default();
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.art = look::art(ctx, [FRAME, PARTS]);
    }

    fn window_event(&mut self, ctx: &mut Context, event: &WindowEvent) -> bool {
        if matches!(event, WindowEvent::Focused(true)) {
            self.state = now();
            ctx.request_repaint();
        }
        false
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        if let Some(told) = self.busy.as_ref().and_then(|b| b.try_recv().ok()) {
            (self.told, self.busy, self.state) = (told, None, now());
        }
        if self.state == State::Trial && self.hwnd != 0 {
            // It may end while one looks.
            self.state = now();
            ctx.request_repaint_after(Duration::from_secs(5));
        }
        window::moves(ctx, self.hwnd);
        let (f, zoomed) = window::place(ctx, self.hwnd);
        region(ctx, "login", ctx.screen, |ui| {
            let Some([frame, parts]) = self.art else { return };
            window::frame(ui, frame, PARTS_SIZE, f, [60.0; 4]);
            window::title(ui, parts, self.hwnd, f, zoomed, TITLE, false);
            let (x, wide) = (f.min.x + 30.0, f.width() - 76.0);
            let mut y = f.min.y + 48.0;
            let mut say = |ui: &mut Ui, text: &str, size: f32, weight: Weight, color: Color, gap: f32| {
                let l = ui.layout_text(text, &TextStyle::new(size).weight(weight).wrap(wide));
                ui.painter().text(vec2(x, y), &l, color);
                y += l.size.y + gap;
                y
            };
            let (head, about) = match self.state {
                State::Missing => ("Not built yet", "The files of the login screen aren\u{2019}t on this computer. \u{201C}build-login.cmd\u{201D} and \u{201C}build-undo.cmd\u{201D} make them."),
                State::Foreign => ("Another one is on", "A login screen of another program is in use, such as the one of WacOS. Turn it off there first."),
                State::Off => ("Windows\u{2019} own is on", "You can try the one of LongDays for 10 minutes. After that, or when you restart, Windows has its own again by itself, unless you keep the new one."),
                State::Trial => ("On trial", "The login screen of LongDays is on for 10 minutes, or until you restart. If signing in works, you can keep it."),
                State::On => ("On", "You sign in with the login screen of LongDays."),
            };
            say(ui, head, 23.0, Weight::Semibold, LIGHT, 8.0);
            say(ui, about, 12.5, Weight::Medium, Color::BLACK, 18.0);
            if self.state == State::Off {
                say(ui, "Before you turn it on", 14.0, Weight::Semibold, DEEP, 5.0);
                say(ui, "Save your work, and have your BitLocker recovery key on your phone or another device.", 12.0, Weight::Medium, Color::BLACK, 14.0);
            }
            if !matches!(self.state, State::Missing | State::Foreign) {
                say(ui, "If something is wrong with it", 14.0, Weight::Semibold, DEEP, 5.0);
                say(ui, "Looks wrong: hold Ctrl+Alt+Shift and press W twice.\nHangs: wait 30 seconds, it ends by itself.\nStill on trial: restart, and Windows has its own again.\nNothing helps: in the recovery mode of Windows, run C:\\Windows\\undologin.", 12.0, Weight::Medium, Color::BLACK, 18.0);
            }
            let told = self.told.clone();
            say(ui, &told, 12.0, Weight::Semibold, DEEP, 0.0);
            // The shadow is part of the window.
            let mut right = f.max.x - window::FAR - 20.0;
            let at = f.max.y - window::FAR - 45.0;
            for &(label, what) in self.choices().iter().rev() {
                let w = ui.layout_text(label, &TextStyle::new(12.0).weight(Weight::Semibold)).size.x + 34.0;
                if look::button(ui, label, label, rect(right - w, at, w, 27.0)) && self.busy.is_none() {
                    self.start(ui.ctx, what);
                }
                right -= w + 10.0;
            }
        });
    }
}
