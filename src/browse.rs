//! Pages of the web in our windows, shown by WebView2, the engine of Microsoft Edge that Windows 11 comes with. The
//! page is a window of its own inside of ours, so it is above all that we draw. While something of ours has to be above
//! it, or the whole window moves, a picture stands in for it.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use rust_glass::context::Waker;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

use crate::files::msn;
use crate::picture::{self, Picture};
use crate::shelf;

/// Runs in every page, so that it blends into the window.
const BLEND: &str = include_str!("browse.js");

/// What a page wants from its window.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// A link to a new window.
    Open(String),
    /// Keys that belong to the window.
    Back,
    Forward,
    Address,
    Close,
    New,
    /// The user clicked into the page.
    Focus,
    /// A page of our own sent this.
    Said(String),
}

#[derive(Default)]
struct State {
    /// The window is gone, and what still comes from the engine is for nobody.
    closed: Cell<bool>,
    waker: Option<Waker>,
    /// What to open as soon as the engine is there.
    goal: RefCell<Option<String>>,
    url: RefCell<String>,
    title: RefCell<String>,
    loads: Cell<bool>,
    /// It has something to show. Before that, its place would be a hole in the window.
    begun: Cell<bool>,
    back: Cell<bool>,
    forward: Cell<bool>,
    fills: Cell<bool>,
    wishes: RefCell<Vec<Wish>>,
    error: RefCell<Option<String>>,
    wants_focus: Cell<bool>,
    engine: OnceCell<(ICoreWebView2Controller, ICoreWebView2)>,
}

impl State {
    fn wake(&self) {
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    fn wish(&self, w: Wish) {
        self.wishes.borrow_mut().push(w);
        self.wake();
    }

    fn fail(&self, why: impl std::fmt::Display) {
        *self.error.borrow_mut() = Some(format!("The page can\u{2019}t be shown: {why}"));
        self.wake();
    }
}

pub struct Page {
    /// Holds the page, for only a window of ours can be cut and hidden at once.
    host: HWND,
    parent: HWND,
    state: Rc<State>,
    at: Cell<RECT>,
    shown: Cell<bool>,
}

fn text(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut out = PWSTR::null();
    if get(&mut out).is_err() { String::new() } else { take_pwstr(out) }
}

fn flag(get: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut out = BOOL::default();
    get(&mut out).is_ok() && out.as_bool()
}

unsafe extern "system" fn host_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows calls this with the arguments that belong to the message.
    unsafe { DefWindowProcW(h, m, w, l) }
}

impl Page {
    /// Opens an address in the window `parent`. It is hidden until it is placed.
    pub fn new(parent: isize, waker: Option<Waker>, url: &str) -> Page {
        let state = Rc::new(State { waker, goal: RefCell::new(Some(url.into())), url: RefCell::new(url.into()), loads: Cell::new(true), ..Default::default() });
        let parent = HWND(parent as _);
        // SAFETY: plain calls, and a class that is made once.
        let host = unsafe {
            let class = w!("LongDays Page");
            let module = GetModuleHandleW(PCWSTR::null()).map(Into::into).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(host_proc), hInstance: module, lpszClassName: class, ..Default::default() });
            CreateWindowExW(Default::default(), class, w!(""), WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 1, 1, Some(parent), None, Some(module), None)
        };
        let page = Page { host: host.unwrap_or_default(), parent, state, at: Cell::default(), shown: Cell::new(false) };
        if let Err(e) = page.start() {
            page.state.fail(e.message());
        }
        page
    }

    fn start(&self) -> Result<()> {
        let (host, state) = (self.host, self.state.clone());
        let ready = CreateCoreWebView2ControllerCompletedHandler::create(Box::new({
            let state = state.clone();
            move |result, controller| {
                match controller.ok_or_else(|| windows::core::Error::from(result.err().map_or(windows::Win32::Foundation::E_FAIL, |e| e.code()))) {
                    // SAFETY: a plain call.
                    Ok(c) if state.closed.get() => _ = unsafe { c.Close() },
                    Ok(c) => {
                        if let Err(e) = attach(&state, host, c) {
                            state.fail(e.message());
                        }
                    }
                    Err(e) => state.fail(e.message()),
                }
                Ok(())
            }
        }));
        let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
            match environment {
                _ if state.closed.get() => {}
                // SAFETY: a plain call.
                Some(e) => {
                    if let Err(e) = unsafe { e.CreateCoreWebView2Controller(host, &ready) } {
                        state.fail(e.message());
                    }
                }
                None => state.fail(result.err().map_or("the engine of Edge doesn\u{2019}t start".into(), |e| e.message())),
            }
            Ok(())
        }));
        // What people sign in to stays apart from Edge.
        let data = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(shelf::NAME).join("Browser");
        // SAFETY: the texts live until the call returns.
        unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(data.as_path()), None, &made) }
    }

    fn with(&self, what: &str, f: impl FnOnce(&ICoreWebView2Controller, &ICoreWebView2) -> Result<()>) {
        if let Some((c, web)) = self.state.engine.get()
            && let Err(e) = f(c, web)
        {
            eprintln!("{what} failed: {e}");
        }
    }

    pub fn go(&self, url: &str) {
        *self.state.url.borrow_mut() = url.into();
        self.state.loads.set(true);
        if self.state.engine.get().is_none() {
            *self.state.goal.borrow_mut() = Some(url.into());
        }
        // SAFETY: the text lives until the call returns.
        self.with("opening a page", |_, web| unsafe { web.Navigate(&HSTRING::from(url)) });
    }

    pub fn back(&self) {
        // SAFETY: here and below, plain calls on the thread that made the page.
        self.with("going back", |_, web| unsafe { web.GoBack() });
    }

    pub fn forward(&self) {
        self.with("going forward", |_, web| unsafe { web.GoForward() });
    }

    pub fn reload(&self) {
        self.with("reloading", |_, web| unsafe { web.Reload() });
    }

    pub fn stop(&self) {
        self.with("stopping", |_, web| unsafe { web.Stop() });
    }

    pub fn print(&self) {
        self.with("printing", |_, web| unsafe { web.cast::<ICoreWebView2_16>()?.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) });
    }

    /// Sends something in JSON to the page, if it is this one.
    pub fn tell(&self, own: &str, json: &str) {
        self.with("telling the page", |_, web| unsafe { if text(|t| web.Source(t)).starts_with(own) { web.PostWebMessageAsJson(&HSTRING::from(json)) } else { Ok(()) } });
    }

    /// The search of Edge in the page.
    pub fn find(&self) {
        self.with("searching", |_, web| unsafe {
            let e: ICoreWebView2Environment15 = web.cast::<ICoreWebView2_2>()?.Environment()?.cast()?;
            web.cast::<ICoreWebView2_28>()?.Find()?.Start(&e.CreateFindOptions()?, &FindStartCompletedHandler::create(Box::new(|_| Ok(()))))
        });
    }

    pub fn url(&self) -> String {
        self.state.url.borrow().clone()
    }

    pub fn title(&self) -> String {
        self.state.title.borrow().clone()
    }

    pub fn loads(&self) -> bool {
        self.state.loads.get()
    }

    pub fn can_back(&self) -> bool {
        self.state.back.get()
    }

    pub fn can_forward(&self) -> bool {
        self.state.forward.get()
    }

    /// Something in the page, such as a video, wants the whole screen.
    pub fn fills(&self) -> bool {
        self.state.fills.get()
    }

    pub fn error(&self) -> Option<String> {
        self.state.error.borrow().clone()
    }

    pub fn wishes(&self) -> Vec<Wish> {
        self.state.wishes.take()
    }

    /// Gives the page the keyboard as soon as it is there, if our window has it.
    pub fn focus(&self) {
        self.state.wants_focus.set(self.state.engine.get().is_none());
        self.with("focusing the page", |c, _| focus(c, self.host));
    }

    /// Takes the keyboard back if the page has it.
    pub fn unfocus(&self) {
        // SAFETY: plain calls for our own windows.
        unsafe {
            if GetFocus() != self.parent {
                let _ = SetFocus(Some(self.parent));
            }
        }
    }

    /// Puts the page there, in pixels of the window, or takes it away.
    pub fn place(&self, r: RECT, shown: bool) {
        let size = |r: &RECT| (r.right - r.left, r.bottom - r.top);
        let (was, (w, h)) = (self.at.get(), size(&r));
        if w < 1 || h < 1 {
            return self.hide();
        }
        let shown = shown && self.state.begun.get();
        // SAFETY: plain calls for our own window.
        unsafe {
            if was != r {
                self.at.set(r);
                let _ = SetWindowPos(self.host, Some(HWND_TOP), r.left, r.top, w, h, SWP_NOACTIVATE);
                self.with("sizing the page", |c, _| c.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }));
            }
            if shown != self.shown.replace(shown) {
                if shown {
                    self.with("showing the page", |c, _| c.SetIsVisible(true));
                }
                let _ = ShowWindow(self.host, if shown { SW_SHOWNA } else { SW_HIDE });
            }
        }
    }

    pub fn hide(&self) {
        if self.shown.replace(false) {
            // SAFETY: a plain call for our own window.
            let _ = unsafe { ShowWindow(self.host, SW_HIDE) };
        }
    }

    pub fn is_shown(&self) -> bool {
        self.shown.get()
    }

    /// The user went elsewhere: nothing plays on where nobody sees it.
    pub fn sleep(&self, asleep: bool) {
        if asleep {
            self.hide();
        }
        self.with("silencing the page", |c, web| unsafe {
            c.SetIsVisible(!asleep)?;
            web.cast::<ICoreWebView2_8>()?.SetIsMuted(asleep)
        });
    }

    /// The page as it is now, to stand in for it.
    pub fn picture(&self) -> Option<Picture> {
        self.shown.get().then(|| picture::of_window(self.host)).flatten()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.state.closed.set(true);
        self.with("closing the page", |c, _| unsafe { c.Close() });
        // SAFETY: made on this thread.
        let _ = unsafe { DestroyWindow(self.host) };
    }
}

fn focus(c: &ICoreWebView2Controller, host: HWND) -> Result<()> {
    // SAFETY: plain calls. Another program that is in front keeps the keyboard.
    unsafe { if GetForegroundWindow() == GetAncestor(host, GA_ROOT) { c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) } else { Ok(()) } }
}

fn attach(state: &Rc<State>, host: HWND, c: ICoreWebView2Controller) -> Result<()> {
    macro_rules! on {
        ($handler:ident, |$s:ident, $args:ident| $body:expr) => {{
            let state = Rc::downgrade(state);
            $handler::create(Box::new(move |_, $args| {
                if let Some($s) = state.upgrade().filter(|s| !s.closed.get()) {
                    $body;
                    $s.wake();
                }
                Ok(())
            }))
        }};
    }
    let token = &mut 0;
    // SAFETY: plain calls on the thread that made the page, whose handlers hold it only weakly.
    unsafe {
        let web = c.CoreWebView2()?;
        web.add_NavigationStarting(&on!(NavigationStartingEventHandler, |s, _args| s.loads.set(true)), token)?;
        web.add_NavigationCompleted(&on!(NavigationCompletedEventHandler, |s, _args| {
            s.loads.set(false);
            s.begun.set(true);
        }), token)?;
        web.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(&on!(DOMContentLoadedEventHandler, |s, _args| s.begun.set(true)), token)?;
        let known = |s: &State, f: &dyn Fn(&ICoreWebView2)| s.engine.get().into_iter().for_each(|e| f(&e.1));
        web.add_SourceChanged(&on!(SourceChangedEventHandler, |s, _args| known(&s, &|w| *s.url.borrow_mut() = text(|t| w.Source(t)))), token)?;
        web.add_DocumentTitleChanged(&on!(DocumentTitleChangedEventHandler, |s, _args| known(&s, &|w| *s.title.borrow_mut() = text(|t| w.DocumentTitle(t)))), token)?;
        let handler = on!(HistoryChangedEventHandler, |s, _args| known(&s, &|w| {
            s.back.set(flag(|f| w.CanGoBack(f)));
            s.forward.set(flag(|f| w.CanGoForward(f)));
        }));
        web.add_HistoryChanged(&handler, token)?;
        let handler = on!(ContainsFullScreenElementChangedEventHandler, |s, _args| known(&s, &|w| s.fills.set(flag(|f| w.ContainsFullScreenElement(f)))));
        web.add_ContainsFullScreenElementChanged(&handler, token)?;
        web.add_WindowCloseRequested(&on!(WindowCloseRequestedEventHandler, |s, _args| s.wish(Wish::Close)), token)?;
        let handler = on!(WebMessageReceivedEventHandler, |s, args| if let Some(a) = args {
            // Other pages can send something too.
            let from = text(|t| a.Source(t));
            if from.starts_with(msn::HOME) {
                s.wish(Wish::Said(text(|t| a.TryGetWebMessageAsString(t))));
            }
        });
        web.add_WebMessageReceived(&handler, token)?;
        // Our own page comes from here, and not from the web.
        let environment = web.cast::<ICoreWebView2_2>()?.Environment()?;
        web.AddWebResourceRequestedFilter(&HSTRING::from(format!("{}*", msn::HOME)), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let request = args.Request()?;
            let url = text(|t| request.Uri(t));
            let file = msn::FILES.iter().find(|f| url.strip_prefix(msn::HOME) == Some(f.0));
            let answer = match file {
                Some((_, kind, bytes)) => environment.CreateWebResourceResponse(SHCreateMemStream(Some(bytes)).as_ref(), 200, w!("OK"), &HSTRING::from(format!("Content-Type: {kind}")))?,
                None => environment.CreateWebResourceResponse(None, 404, w!("Not Found"), w!(""))?,
            };
            args.SetResponse(&answer)
        }));
        web.add_WebResourceRequested(&handler, token)?;
        let handler = on!(ProcessFailedEventHandler, |s, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            // If only the page crashed, Edge says so in its place.
            if args.is_some_and(|a| a.ProcessFailedKind(&mut kind).is_ok()) && kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                s.fail("the engine of Edge stopped");
            }
        });
        web.add_ProcessFailed(&handler, token)?;
        let handler = on!(NewWindowRequestedEventHandler, |s, args| if let Some(a) = args {
            let sized = a.WindowFeatures().is_ok_and(|f| flag(|b| f.HasSize(b)));
            let to = text(|t| a.Uri(t));
            if !flag(|f| a.IsUserInitiated(f)) {
                let _ = a.SetHandled(true);
            } else if !sized && crate::pins::is_web(&to) {
                let _ = a.SetHandled(true);
                s.wish(Wish::Open(to));
            }
            // A small window, such as to sign in, has to stay in touch with this page: Edge opens it.
        });
        web.add_NewWindowRequested(&handler, token)?;
        c.add_GotFocus(&on!(FocusChangedEventHandler, |s, _args| s.wish(Wish::Focus)), token)?;
        let handler = on!(AcceleratorKeyPressedEventHandler, |s, args| if let Some(a) = args {
            let (mut kind, mut key) = Default::default();
            let _ = a.KeyEventKind(&mut kind).and_then(|()| a.VirtualKey(&mut key));
            let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            let pressed = matches!(kind, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN);
            if let Some(w) = shortcut(key, [down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT)]).filter(|_| pressed) {
                let _ = a.SetHandled(true);
                s.wish(w);
            }
        });
        c.add_AcceleratorKeyPressed(&handler, token)?;
        let mut r = RECT::default();
        GetClientRect(host, &mut r)?;
        c.SetBounds(r)?;
        // Until a page has colors, it has those of our frame, which is light.
        c.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 244, G: 247, B: 252 })?;
        web.cast::<ICoreWebView2_13>()?.Profile()?.SetPreferredColorScheme(COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT)?;
        // The first page has to have the scrollbar too, so it waits for the script.
        let (then, page) = (Rc::downgrade(state), web.clone());
        let ready = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, _| {
            if let Some(url) = then.upgrade().and_then(|s| s.goal.take()) {
                page.Navigate(&HSTRING::from(url))?;
            }
            Ok(())
        }));
        web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(BLEND), &ready)?;
        if state.wants_focus.get() {
            focus(&c, host)?;
        }
        let _ = state.engine.set((c, web));
    }
    Ok(())
}

fn shortcut(key: u32, [control, alt, shift]: [bool; 3]) -> Option<Wish> {
    match (char::from_u32(key)?, control, alt, shift) {
        ('L', true, false, false) | ('D', false, true, false) => Some(Wish::Address),
        ('W', true, false, false) => Some(Wish::Close),
        ('N', true, false, false) => Some(Wish::New),
        ('\u{25}', false, true, false) => Some(Wish::Back),
        ('\u{27}', false, true, false) => Some(Wish::Forward),
        _ => None,
    }
}
