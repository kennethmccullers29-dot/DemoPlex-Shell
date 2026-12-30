//! The window "New Mail Message", after the one of 2002. Like a file window, it has a process of its own.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use rust_glass::WindowIcon;
use rust_glass::context::{Order, Waker};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SetWindowTextW};
use windows::core::HSTRING;

use crate::files::mail::{ICONS, SHEET};
use crate::look::ON_WINDOW;
use crate::pins::{self, Person};
use crate::post::{self, Account};
use crate::send::{self, Draft, File, How};
use crate::window::{self, FAR, LIGHT, NEAR};
use crate::{apps, look, picture, piece, shelf, shell, tiles};

const TITLE: &str = "New Mail Message";
const DEEP: Color = Color::hex(0x13529D);
const GREY: Color = Color::hex(0x666666);
const RED: Color = Color::hex(0xB03A2E);
const SIZE: Vec2 = vec2(600.0, 520.0);

enum News {
    Loaded(Result<(String, Option<Draft>), String>),
    Read(Vec<File>, Option<String>),
    Saved(Result<Option<u32>, String>),
    Sent(Result<(), String>),
}

#[derive(Clone, Copy)]
pub enum Do {
    Send,
    Save,
    Attach,
    Level(i8),
}

/// The name of a field, and where it is.
#[derive(Clone, Copy, PartialEq)]
enum Field {
    To,
    Cc,
    Subject,
    Text,
}

#[derive(Default)]
pub struct Write {
    pub draft: Draft,
    /// As it was when it was last kept or began, and as it was when it was sent to be kept.
    kept: Draft,
    saving: Draft,
    /// The draft in Gmail that this is.
    old: Option<u32>,
    name: String,
    known: Vec<Person>,
    about: Option<(How, u32, String)>,
    pub busy: Option<&'static str>,
    pub error: Option<String>,
    /// When the letter was sent.
    pub sent: Option<f64>,
    /// The user wants to close it, and is asked what becomes of the letter.
    pub asks: bool,
    closes: bool,
    dropped: Vec<PathBuf>,
    focus: Option<Field>,
    /// The field that had the keyboard in the last frame.
    had: Option<Field>,
    /// The user doesn't want the names below this text.
    closed: Option<String>,
    /// A text for a field, which the next frame puts there.
    put: Option<(Id, String)>,
    view: (f32, f32),
    news: Option<(Sender<News>, Receiver<News>)>,
    waker: Option<Waker>,
    /// The frame, the parts, and the icons of the mail.
    art: Option<[ImageId; 3]>,
    hwnd: isize,
}

/// Opens the window for a letter to this address, or the mail program if the user hasn't signed in on the page my Mail.
pub fn to(address: &str) {
    if post::account().is_none() {
        // Anything but an address could add more to the letter.
        return apps::open(&format!("mailto:{}", if send::is_address(address) { address } else { "" }));
    }
    start(&format!("to:{address}"));
}

/// Opens the window for a letter with these files.
pub fn with(files: &[PathBuf]) {
    // No name of a file has this sign.
    start(&format!("files:{}", files.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>().join("|")));
}

/// Opens the window for something with a letter that is there.
pub fn about(how: How, uid: u32, folder: &str) {
    let word = match how {
        How::Reply => "reply",
        How::ReplyAll => "all",
        How::Forward => "forward",
        How::Edit => "edit",
    };
    start(&format!("{word}:{uid}:{folder}"));
}

fn start(what: &str) {
    let started = std::env::current_exe().and_then(|exe| {
        // SAFETY: a plain call. The click was here, so this process may let another one come to the front.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        std::process::Command::new(exe).args(["write", what]).spawn()
    });
    if let Err(e) = started {
        eprintln!("can't open the window for a letter: {e}");
    }
}

pub fn run(what: &str) -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
    let icon = picture::from_png(SHEET).ok().map(|p| {
        let row = |y: usize| &p.rgba[(y * p.width as usize + 72) * 4..][..36 * 4];
        WindowIcon { width: 36, height: 36, rgba: (56..92).flat_map(row).copied().collect() }
    });
    let options = Options { title: TITLE.into(), size: (SIZE.x, SIZE.y), min_size: (460.0, 330.0), icon, ..piece::options("") };
    rust_glass::run(options, Write::new(what))
}

/// The kind of a file, which says what may show it.
fn read(path: &Path, room: usize) -> Result<File, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let info = std::fs::metadata(path).map_err(|e| format!("\u{201c}{name}\u{201d} can\u{2019}t be read: {e}"))?;
    if info.is_dir() {
        return Err(format!("\u{201c}{name}\u{201d} is a folder. Only files can be attached."));
    }
    if info.len() > room as u64 {
        return Err(format!("\u{201c}{name}\u{201d} is too large. Gmail takes {} in one letter.", shelf::size(send::MOST as u64)));
    }
    let data = std::fs::read(path).map_err(|e| format!("\u{201c}{name}\u{201d} can\u{2019}t be read: {e}"))?;
    Ok(File { kind: shell::mime(path), name, data })
}

impl Write {
    pub fn new(what: &str) -> Write {
        let mut w = Write { focus: Some(Field::To), ..Default::default() };
        if let Some(files) = what.strip_prefix("files:") {
            w.dropped = files.split('|').map(PathBuf::from).collect();
        }
        let mut parts = what.splitn(3, ':');
        let how = match parts.next() {
            Some("to") => {
                w.draft.to = parts.next().filter(|a| send::is_address(a)).unwrap_or_default().into();
                None
            }
            Some("reply") => Some(How::Reply),
            Some("all") => Some(How::ReplyAll),
            Some("forward") => Some(How::Forward),
            Some("edit") => Some(How::Edit),
            _ => None,
        };
        w.about = how.and_then(|how| Some((how, parts.next()?.parse().ok()?, parts.next()?.into())));
        w.known = pins::load().map_or(Vec::new(), |p| p.people().filter(|p| send::is_address(&p.mail)).cloned().collect());
        if let Some(p) = w.known.iter().find(|p| p.mail == w.draft.to) {
            w.draft.to = send::named(&p.name, &p.mail);
        }
        if !w.draft.to.is_empty() {
            w.focus = Some(Field::Subject);
        }
        w.kept = w.draft.clone();
        w
    }

    /// Does something on a thread of its own, which then sends what came out.
    fn work(&mut self, busy: Option<&'static str>, f: impl FnOnce(Option<Account>) -> News + Send + 'static) {
        let to = self.news.get_or_insert_with(channel).0.clone();
        let waker = self.waker.clone();
        self.busy = busy;
        self.error = None;
        std::thread::spawn(move || {
            let _ = to.send(f(post::account()));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn hear(&mut self, ctx: &mut Context) {
        let news: Vec<News> = self.news.iter().flat_map(|n| n.1.try_iter()).collect();
        for n in news {
            match n {
                News::Loaded(Ok((name, draft))) => {
                    self.name = name;
                    let Some(d) = draft else { continue };
                    let edit = matches!(self.about, Some((How::Edit, ..)));
                    if edit {
                        self.old = self.about.as_ref().map(|a| a.1);
                    }
                    self.focus = Some(if d.to.is_empty() { Field::To } else { Field::Text });
                    self.draft = d;
                    self.kept = self.draft.clone();
                    self.busy = None;
                    self.view = Default::default();
                    if self.hwnd != 0 {
                        // SAFETY: the text lives until the call returns.
                        let _ = unsafe { SetWindowTextW(HWND(self.hwnd as _), &HSTRING::from(&self.draft.subject)) };
                    }
                }
                // Only the name is missing, or the letter that this is about.
                News::Loaded(Err(why)) => {
                    self.error = self.about.is_some().then_some(why);
                    self.busy = None;
                }
                News::Read(files, error) => {
                    self.draft.files.extend(files);
                    (self.busy, self.error) = (None, error);
                }
                News::Saved(Ok(new)) => {
                    self.old = new;
                    self.kept = std::mem::take(&mut self.saving);
                    self.busy = None;
                    if self.closes && self.draft == self.kept {
                        window::close(ctx, self.hwnd);
                    }
                }
                News::Sent(Ok(())) => {
                    self.kept = self.draft.clone();
                    self.busy = None;
                    self.sent = Some(ctx.time);
                }
                News::Saved(Err(why)) | News::Sent(Err(why)) => (self.busy, self.error, self.closes) = (None, Some(why), false),
            }
        }
    }

    pub fn act(&mut self, act: Do) {
        if self.busy.is_some() || self.sent.is_some() {
            return;
        }
        match act {
            Do::Attach => self.attach(shell::pick_files(self.hwnd)),
            Do::Level(l) => self.draft.level = if self.draft.level == l { 0 } else { l },
            Do::Send | Do::Save => {
                let sends = matches!(act, Do::Send);
                let Some(a) = post::account() else {
                    self.error = Some("Sign in on the page my Mail first.".into());
                    return;
                };
                let (raw, to) = match send::compose(&self.draft, &self.name, &a.address, &self.known) {
                    Ok((_, to)) if sends && to.is_empty() => return self.error = Some("Type who the letter is for.".into()),
                    Ok(done) => done,
                    Err(why) => return self.error = Some(why),
                };
                let old = self.old;
                if sends {
                    self.work(Some("Sending the letter\u{2026}"), move |_| News::Sent(send::send(&a, &raw, &to, old).map_err(send::words)));
                } else {
                    self.saving = self.draft.clone();
                    self.work(Some("Saving the draft\u{2026}"), move |_| News::Saved(send::save(&a, &raw, old).map_err(send::words)));
                }
            }
        }
    }

    pub fn attach(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.busy.is_some() || self.sent.is_some() {
            return;
        }
        let used: usize = self.draft.files.iter().map(|f| f.data.len()).sum();
        self.work(Some("Reading the files\u{2026}"), move |_| {
            let (mut files, mut error, mut room) = (Vec::new(), None, send::MOST.saturating_sub(used));
            for p in paths {
                match read(&p, room) {
                    Ok(f) => {
                        room -= f.data.len().min(room);
                        files.push(f);
                    }
                    Err(e) => error = Some(e),
                }
            }
            News::Read(files, error)
        });
    }

    fn icon(&self, ui: &mut Ui, from: Rect, to: Vec2, level: f32) {
        if let Some(a) = self.art {
            let at = |v: Vec2| vec2(v.x / ICONS.x, v.y / ICONS.y);
            ui.painter().image(Rect::from_min_size(to, from.size()), 0.0, a[2], Rect { min: at(from.min), max: at(from.max) }, Color::white(level));
        }
    }

    /// The deep blue strip with the buttons.
    fn tools(&mut self, ui: &mut Ui, f: Rect) {
        let end = f.max.x - FAR;
        let strip = Rect { min: vec2(f.min.x + NEAR, f.min.y + 34.0), max: vec2(end, f.min.y + 66.0) };
        let half = strip.width() / 2.0;
        let (dark, light) = (Color::hex(0x3C6DB4), Color::hex(0x5E9CDD));
        let mut p = ui.painter();
        for (x, from, to) in [(strip.min.x, dark, light), (strip.min.x + half, light, dark)] {
            p.gradient(rect(x, strip.min.y, half + 0.5, strip.height()), 0.0, from, to, vec2(1.0, 0.0));
        }
        p.fill(rect(strip.min.x, strip.min.y, strip.width(), 1.0), 0.0, Color::hex(0x2F5E9F));
        p.fill(rect(strip.min.x, strip.min.y + 1.0, strip.width(), 1.0), 0.0, Color::hex(0x8DBDF3).alpha(0.8));
        p.fill(rect(strip.min.x, strip.max.y - 1.0, strip.width(), 1.0), 0.0, Color::hex(0x2F6AB5));
        drop(p);
        let can = self.busy.is_none() && self.sent.is_none();
        let mut x = strip.min.x + 6.0;
        for (n, (label, shown, wide, tall, act)) in [
            ("Send Message", true, 26.0, 20.0, Do::Send),
            ("Save Draft", true, 26.0, 22.0, Do::Save),
            ("Attachments", true, 15.0, 23.0, Do::Attach),
            ("Important", false, 10.0, 19.0, Do::Level(1)),
            ("Not important", false, 14.0, 17.0, Do::Level(-1)),
        ]
        .into_iter()
        .enumerate()
        {
            let l = ui.layout_text(if shown { label } else { "" }, &TextStyle::new(10.6).weight(Weight::Medium));
            let b = rect(x, strip.min.y + 4.0, wide + 12.0 + if shown { l.size.x + 5.0 } else { 0.0 }, 24.0);
            let on = matches!(act, Do::Level(l) if l == self.draft.level);
            if can {
                let r = look::press(ui, Id::new(("tool", n)), label, b);
                look::glow(&mut ui.painter(), b, if on || r.held { 1.4 } else { r.hovered as u8 as f32 });
                ui.focus_ring(r.id, b, 3.0);
                if r.clicked {
                    self.act(act);
                }
            }
            self.icon(ui, rect(36.0 * n as f32, 96.0, wide, tall), vec2(x + 6.0, (b.center().y - tall / 2.0).round()), if can { 1.0 } else { 0.4 });
            if shown {
                look::shaded(&mut ui.painter(), &l, vec2(x + wide + 9.0, (b.center().y - l.size.y / 2.0).round()), Color::white(if can { 1.0 } else { 0.5 }), &ON_WINDOW);
            }
            x = b.max.x + 6.0;
        }
    }

    /// A text field at `r`. Says whether Enter was pressed in it.
    fn edit(&mut self, ui: &mut Ui, field: Field, r: Rect) -> bool {
        let (name, label) = match field {
            Field::To => ("to", "To"),
            Field::Cc => ("cc", "CC"),
            Field::Subject => ("subject", "Subject"),
            Field::Text => ("text", "Letter"),
        };
        let enter = ui.ctx.input.keys.iter().any(|k| k.0 == Key::Enter);
        let d = &mut self.draft;
        let text = match field {
            Field::To => &mut d.to,
            Field::Cc => &mut d.cc,
            Field::Subject => &mut d.subject,
            Field::Text => &mut d.text,
        };
        let theme = (ui.ctx.theme.control_height, ui.ctx.theme.body_size);
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size) = (r.height(), 11.8);
        let mut e = rust_glass::widgets::text_edit::TextEdit::new(text).width(r.width()).plain();
        if field == Field::Text {
            e = e.pane(r.height(), &mut self.view);
        }
        let res = ui.in_rect(name, r, |ui| ui.add(e));
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size) = theme;
        if let Some(n) = ui.access(res.id, if field == Field::Text { rust_glass::accessibility::Role::MultilineTextInput } else { rust_glass::accessibility::Role::TextInput }, r) {
            n.label(label);
        }
        if self.focus == Some(field) {
            self.focus = None;
            ui.ctx.set_focus(Some(res.id));
        }
        let had = self.had == Some(field);
        if ui.ctx.has_focus(res.id) {
            self.had = Some(field);
        } else if had {
            self.had = None;
        }
        let done = enter && had;
        if matches!(field, Field::To | Field::Cc) && (had || self.had == Some(field)) {
            self.names(ui.ctx, field, res.id, r, done);
        } else if done && field == Field::Subject {
            self.focus = Some(Field::Text);
        }
        done
    }

    /// The contacts that fit what is being typed, below the field.
    fn names(&mut self, ctx: &mut Context, field: Field, id: Id, r: Rect, enter: bool) {
        let text = if field == Field::To { &self.draft.to } else { &self.draft.cc };
        let at = send::last(text);
        let typed = text[at..].trim().to_lowercase();
        if typed.is_empty() || self.closed.as_deref() == Some(text) {
            return;
        }
        let fits = |p: &&Person| p.name.to_lowercase().split_whitespace().any(|w| w.starts_with(&typed)) || p.name.to_lowercase().starts_with(&typed) || p.mail.to_lowercase().starts_with(&typed);
        let found: Vec<Person> = self.known.iter().filter(fits).take(6).cloned().collect();
        if found.is_empty() {
            return;
        }
        if ctx.input.take_key(Key::Escape) {
            self.closed = Some(text.clone());
            self.focus = Some(field);
            return;
        }
        let mut picked = enter.then_some(0);
        let id_list = Id::new("names");
        let layer = ctx.layer(id_list, Order::Popup);
        let screen = ctx.screen;
        let mut ui = Ui::new(ctx, layer, id_list, screen);
        let b = rect(r.min.x - 4.0, r.max.y + 2.0, r.width().min(340.0), found.len() as f32 * 20.0 + 8.0);
        let _ = ui.interact(id_list.with("back"), b, Sense::Hover);
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(2.0, 3.0)), 4.0, 8.0, Color::black(0.35));
        p.gradient(b, 4.0, Color::WHITE, Color::hex(0xDCE6F4), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 4.0, 1.0, LIGHT.alpha(0.8));
        drop(p);
        for (n, person) in found.iter().enumerate() {
            let row = rect(b.min.x + 3.0, b.min.y + 4.0 + n as f32 * 20.0, b.width() - 6.0, 20.0);
            let res = look::press(&mut ui, id_list.with(n), &person.name, row);
            // Enter takes the first one.
            let on = res.hovered || n == 0;
            if on {
                ui.painter().gradient(row, 3.0, Color::hex(0x7DB6F7).alpha(if res.hovered { 1.0 } else { 0.35 }), Color::hex(0x4F87D6).alpha(if res.hovered { 1.0 } else { 0.35 }), vec2(0.0, 1.0));
            }
            look::buddy(&mut ui.painter(), rect(row.min.x + 3.0, row.min.y + 3.0, 14.0, 14.0));
            let l = look::fit(&mut ui, &format!("{}  {}", person.name, person.mail), &TextStyle::new(10.9), b.width() - 34.0);
            ui.painter().text(vec2(row.min.x + 23.0, (row.center().y - l.size.y / 2.0).round()), &l, if res.hovered { Color::WHITE } else { DEEP });
            if res.clicked || res.pressed {
                picked = Some(n);
            }
        }
        if let Some(n) = picked {
            let text = if field == Field::To { &self.draft.to } else { &self.draft.cc };
            let space = if at > 0 { " " } else { "" };
            self.put = Some((id, format!("{}{space}{}, ", &text[..at], send::named(&found[n].name, &found[n].mail))));
            self.focus = Some(field);
            ctx.request_repaint();
        }
    }

    /// What is attached, above the letter. Returns how much room it takes.
    fn attached(&mut self, ui: &mut Ui, x: f32, y: f32, end: f32) -> f32 {
        let (mut at, mut row, mut gone) = (x, y, None);
        for (n, f) in self.draft.files.iter().enumerate() {
            let l = look::fit(ui, &format!("{}  {}", f.name, shelf::size(f.data.len() as u64)), &TextStyle::new(10.4), 220.0);
            let wide = l.size.x + 38.0;
            if at > x && at + wide > end {
                (at, row) = (x, row + 23.0);
            }
            let b = rect(at, row, wide, 20.0);
            let mut p = ui.painter();
            p.gradient(b, 4.0, Color::WHITE, Color::hex(0xDCE8F8), vec2(0.0, 1.0));
            p.stroke(b.shrink(0.5), 4.0, 1.0, LIGHT.alpha(0.7));
            p.text(vec2(at + 20.0, (b.center().y - l.size.y / 2.0).round()), &l, DEEP);
            drop(p);
            self.icon(ui, rect(144.0, 28.0, 18.0, 19.0), vec2(at + 2.0, row + 1.0), 1.0);
            let c = vec2(b.max.x - 9.0, b.center().y);
            let r = look::press(ui, Id::new(("take off", n)), &format!("Take off {}", f.name), Rect::from_center_size(c, Vec2::splat(16.0)));
            for d in [vec2(3.0, 3.0), vec2(3.0, -3.0)] {
                ui.painter().line(c - d, c + d, 1.4, if r.hovered { RED } else { GREY });
            }
            ui.focus_ring(r.id, r.rect, 3.0);
            if r.clicked && self.busy.is_none() {
                gone = Some(n);
            }
            at += wide + 6.0;
        }
        if self.draft.files.is_empty() {
            return 0.0;
        }
        if let Some(n) = gone {
            self.draft.files.remove(n);
            ui.ctx.request_repaint();
        }
        row - y + 27.0
    }

    /// Closing would lose something, so the user is asked.
    fn question(&mut self, ui: &mut Ui, f: Rect) {
        let (whole, below) = (ui.clip, Rect { min: f.min + vec2(NEAR, 34.0), max: f.max - vec2(FAR, FAR) });
        ui.clip = whole.intersect(below);
        // Only its lower corners are round.
        ui.painter().fill(Rect { min: below.min - vec2(0.0, 20.0), ..below }, 11.0, Color::hex(0xE8EFF9).alpha(0.75));
        ui.clip = whole;
        let c = f.center() - vec2(8.0, 0.0);
        let b = Rect::from_center_size(c, vec2(340.0, 118.0));
        let _ = ui.interact(Id::new("question"), Rect { min: f.min + vec2(NEAR, 34.0), max: f.max }, Sense::Click);
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(2.0, 4.0)), 8.0, 14.0, Color::black(0.35));
        p.gradient(b, 8.0, Color::WHITE, Color::hex(0xDCE6F4), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 8.0, 1.0, LIGHT);
        drop(p);
        look::line(ui, "This letter was not sent.", 14.0, Weight::Medium, DEEP, b.min.x + 20.0, b.min.y + 26.0);
        look::line(ui, "Do you want to keep it as a draft?", 11.2, Weight::Regular, GREY, b.min.x + 20.0, b.min.y + 50.0);
        let mut x = b.min.x + 20.0;
        for (n, label) in ["Save Draft", "Don\u{2019}t Save", "Go Back"].into_iter().enumerate() {
            if look::button(ui, label, label, rect(x, b.max.y - 42.0, 94.0, 24.0)) {
                self.asks = false;
                match n {
                    0 => {
                        self.closes = true;
                        self.act(Do::Save);
                        self.closes = self.busy.is_some();
                    }
                    1 => {
                        self.kept = self.draft.clone();
                        window::close(ui.ctx, self.hwnd);
                    }
                    _ => self.focus = Some(Field::Text),
                }
                ui.ctx.request_repaint();
            }
            x += 102.0;
        }
        if ui.ctx.input.take_key(Key::Escape) {
            self.asks = false;
        }
    }
}

impl App for Write {
    fn window_created(&mut self, _: &mut Context, window: &Host) {
        // Several windows don't cover each other.
        let moved = (std::process::id() / 4 % 5) as f32 * 24.0 - 48.0;
        self.hwnd = window::dress(window, SIZE, true, moved).unwrap_or_default();
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.waker = ctx.waker();
        self.art = look::art(ctx, [tiles::FRAME, window::PARTS, SHEET]);
        let about = self.about.clone();
        let busy = about.is_some().then_some("Getting the letter\u{2026}");
        self.work(busy, move |a| {
            News::Loaded(match a {
                Some(a) => send::load(&a, about).map_err(send::words),
                None => Err("Sign in on the page my Mail first.".into()),
            })
        });
    }

    fn file_dropped(&mut self, ctx: &mut Context, path: &Path) {
        self.dropped.push(path.into());
        ctx.request_repaint();
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        // What is on its way has to arrive first.
        if self.busy.is_some_and(|b| b.starts_with("Send") || b.starts_with("Sav")) {
            return false;
        }
        if self.draft != self.kept && self.sent.is_none() {
            self.asks = true;
            window::ask(self.hwnd);
            ctx.set_focus(None);
            ctx.request_repaint();
            return false;
        }
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        window::moves(ctx, self.hwnd);
        self.hear(ctx);
        if let Some((id, text)) = self.put.take() {
            ctx.put_text(id, text);
        }
        // Several files come one after the other, but in one frame.
        if self.busy.is_none() && !self.dropped.is_empty() {
            let dropped = std::mem::take(&mut self.dropped);
            self.attach(dropped);
        }
        if let Some(at) = self.sent {
            if ctx.time - at > 1.4 {
                self.sent = Some(f64::MAX);
                window::close(ctx, self.hwnd);
            }
            ctx.request_repaint();
        }
        for (key, m) in ctx.input.keys.clone() {
            match key {
                Key::Char('s') if m.command => self.act(Do::Save),
                Key::Char('w') if m.command => {
                    if self.close_requested(ctx) {
                        return;
                    }
                }
                _ => {}
            }
        }
        let (f, zoomed) = window::place(ctx, self.hwnd);
        region(ctx, "write", ctx.screen, |ui| {
            let Some([frame, parts, _]) = self.art else { return };
            window::frame(ui, frame, window::PARTS_SIZE, f, [60.0; 4]);
            // The picture is made smaller here, which darkens its edge.
            let whole = ui.clip;
            ui.clip = Rect { min: vec2(f.min.x, f.min.y + 60.0), max: f.max };
            ui.painter().stroke(Rect { min: f.min + vec2(NEAR + 0.5, NEAR + 0.5), max: f.max - vec2(FAR + 0.5, FAR + 0.5) }, 11.0, 1.0, Color::hex(0xD5DFEC));
            ui.clip = whole;
            window::title(ui, parts, self.hwnd, f, zoomed, TITLE, false);
            self.tools(ui, f);
            let (x, end) = (f.min.x + NEAR + 78.0, f.max.x - FAR - 28.0);
            let mut y = f.min.y + 76.0;
            for (label, field) in [("To:", Field::To), ("CC:", Field::Cc), ("Subject:", Field::Subject)] {
                let l = ui.layout_text(label, &TextStyle::new(12.6));
                ui.painter().text(vec2(x - 6.0 - l.size.x, (y + 11.0 - l.size.y / 2.0).round()), &l, Color::hex(0x2E6DB4));
                let b = Rect { min: vec2(x, y), max: vec2(end, y + 22.0) };
                let mut p = ui.painter();
                p.gradient(b, 3.0, Color::hex(0xE6EEF8), Color::WHITE, vec2(0.0, 0.5));
                p.stroke(b.shrink(0.5), 3.0, 1.0, if self.had == Some(field) { DEEP } else { Color::hex(0x7FA9DC) });
                drop(p);
                self.edit(ui, field, Rect { min: b.min + vec2(5.0, 1.0), max: b.max - vec2(5.0, 1.0) });
                y += 28.0;
            }
            y += 2.0;
            let left = f.min.x + NEAR + 20.0;
            y += self.attached(ui, left, y, end);
            let b = Rect { min: vec2(left, y), max: vec2(end, f.max.y - FAR - 26.0) };
            let mut p = ui.painter();
            p.fill(b, 8.0, Color::WHITE);
            p.gradient(Rect { max: vec2(b.max.x, (b.min.y + 46.0).min(b.max.y)), ..b }, 8.0, Color::hex(0xD6E7FC), Color::hex(0xD6E7FC).alpha(0.0), vec2(0.0, 1.0));
            p.stroke(b.shrink(0.5), 8.0, if self.had == Some(Field::Text) { 1.5 } else { 1.0 }, Color::hex(0x5F9BE3));
            drop(p);
            let r = b.shrink2(vec2(12.0, 3.0));
            self.edit(ui, Field::Text, r);
            if self.view.1 > r.height() {
                window::bar(ui, parts, 0, end + 3.0, r, (r.min.y + 10.0, r.max.y - 10.0), self.view.1, &mut self.view.0);
            }
            let (status, color) = match (&self.error, self.busy, self.sent) {
                (Some(e), ..) => (e.clone(), RED),
                (_, Some(b), _) => (b.into(), LIGHT),
                (_, _, Some(_)) => ("Your message has been sent.".into(), DEEP),
                _ if self.old.is_some() && self.draft == self.kept => ("Saved in your drafts.".into(), LIGHT),
                _ => (String::new(), LIGHT),
            };
            let l = look::fit(ui, &status, &TextStyle::new(10.8), end - left - 20.0);
            ui.painter().text(vec2(left + 2.0, b.max.y + 6.0), &l, color);
            if self.asks {
                self.question(ui, f);
            }
        });
    }
}
