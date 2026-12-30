//! The window "Edit Pictures" of 2002, inside of the file window: the original and the edited picture behind two tabs,
//! and tools for the contrast, for turning and for red eyes.

use super::*;
use crate::retouch::{self, Edits};

pub struct Editing {
    entry: Entry,
    /// The original, no larger than the window needs it.
    small: Option<picture::Picture>,
    pub edits: Edits,
    /// The original and the edited picture.
    images: [Option<(ImageId, Vec2)>; 2],
    /// The second one doesn't show all edits yet.
    stale: bool,
    edited: bool,
    /// The next click is on a red eye.
    eye: bool,
    said: String,
    pub saves: bool,
    closing: bool,
}

/// A window inside of the file window, where `f` is that one. Returns where it is, and whether its cross was clicked.
#[allow(clippy::too_many_arguments)]
pub fn inner_window<'a>(ctx: &'a mut Context, f: Rect, name: &str, title: &str, size: Vec2, come: f32, open: bool, strip: Color) -> (Ui<'a>, Rect, bool) {
    let id = Id::new(name);
    let layer = ctx.layer(id, Order::Popup);
    let mut ui = Ui::new(ctx, layer, id, f);
    (ui.opacity, ui.ghost) = (come, !open);
    let inner = Rect { min: f.min + Vec2::splat(window::NEAR), max: f.max - Vec2::splat(FAR) };
    let _ = ui.interact(id.with("behind"), inner, Sense::Click);
    let size = vec2(size.x.min(inner.width() - 24.0).round(), size.y.min(inner.height() - 24.0).round());
    let min = inner.center() - size / 2.0 - vec2(0.0, 16.0 * (1.0 - come));
    let min = vec2(min.x.round(), min.y.round());
    let b = Rect::from_min_size(min, size);
    let down = vec2(0.0, 1.0);
    let mut p = ui.painter();
    p.fill(inner, 11.0, Color::hex(0x0B2A5E).alpha(0.28));
    p.shadow(b.translate(vec2(3.0, 5.0)), 10.0, 16.0, Color::black(0.5));
    p.fill(b, 10.0, strip);
    p.gradient(rect(b.min.x, b.min.y, b.width(), 40.0), 10.0, Color::hex(0x6FB1F5), Color::hex(0x3F78CC), down);
    p.gradient(Rect { min: b.min + vec2(1.0, 30.0), max: b.max - vec2(1.0, 46.0) }, 0.0, Color::WHITE, Color::hex(0xD5DEEE), down);
    drop(p);
    let l = ui.layout_text(title, &TextStyle::new(12.4).weight(Weight::Semibold));
    look::shaded(&mut ui.painter(), &l, vec2((b.center().x - l.size.x / 2.0).round(), (b.min.y + 15.0 - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
    let c = vec2(b.max.x - 18.0, b.min.y + 15.0);
    let r = look::press(&mut ui, id.with("cross"), "Close", Rect::from_center_size(c, Vec2::splat(18.0)));
    for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
        ui.painter().line(c - d, c + d, 1.6, Color::white(if r.hovered { 1.0 } else { 0.8 }));
    }
    ui.focus_ring(r.id, r.rect, 3.0);
    let close = r.clicked || (open && ui.ctx.input.take_key(Key::Escape));
    (ui, b, close)
}

/// A tab with a slope at its right side, whose lower edge is at `y`. Returns whether it was clicked, and its width.
pub fn tab(ui: &mut Ui, id: Id, label: &str, x: f32, y: f32, on: bool) -> (bool, f32) {
    let l = ui.layout_text(label, &TextStyle::new(11.0).weight(if on { Weight::Bold } else { Weight::Medium }));
    let (high, flat) = (18.0, l.size.x + 34.0);
    let r = look::press(ui, id, label, rect(x, y - high, flat + 6.0, high));
    let mut p = ui.painter();
    let mut last = flat;
    for n in 0..high as usize {
        // The slope of the original, soft at both ends.
        let t = (n as f32 + 0.5) / high;
        let wide = flat + 20.0 * t * t * (3.0 - 2.0 * t);
        let top = y - high + n as f32;
        let inset = if n == 0 { 3.0 } else if n < 3 { 1.0 } else { 0.0 };
        p.fill(rect(x + inset, top, wide - inset, 1.0), 0.0, if on || r.hovered { Color::hex(0xE3EDFA) } else { Color::hex(0xF6F9FD) });
        p.fill(rect(x + inset, top, 1.0, 1.0), 0.0, LIGHT.alpha(0.7));
        p.fill(rect(x + last - 1.0, top, (wide - last).max(1.0) + 0.5, 1.0), 0.0, LIGHT.alpha(0.7));
        last = wide;
    }
    p.fill(rect(x + 3.0, y - high, flat - 4.0, 1.0), 0.0, LIGHT.alpha(0.7));
    p.text(vec2(x + 18.0, (y - high / 2.0 + 0.5 - l.size.y / 2.0).round()), &l, if on { DEEP } else { LIGHT });
    drop(p);
    ui.focus_ring(r.id, r.rect, 3.0);
    (r.clicked, flat + 8.0)
}

impl Files {
    /// Whether a window inside of this one has the keyboard.
    pub(super) fn covered(&self) -> bool {
        self.favs.edits.is_some() || self.pics.edits.is_some() || self.pics.import.is_some() || self.tunes.like.saving.is_some()
    }

    pub(super) fn start_edit(&mut self) {
        let Some(entry) = self.shown().map(|i| self.entries[i].clone()).filter(|e| e.kind == Kind::Picture) else { return };
        self.keep_note();
        let path = entry.path.clone();
        self.pics.edits = Some(Editing {
            entry,
            small: None,
            edits: Edits::default(),
            images: [None; 2],
            stale: false,
            edited: true,
            eye: false,
            said: "Opening the picture\u{2026}".into(),
            saves: false,
            closing: false,
        });
        self.on_thread(move || News::Photo(path.clone(), retouch::load(&path).map(|p| retouch::smaller(&p, 1200))));
    }

    /// Does something on a thread of its own, and sends what came out.
    pub(super) fn on_thread(&self, f: impl FnOnce() -> News + Send + 'static) {
        let (to, waker) = (self.news.0.clone(), self.waker.clone());
        shell::aside(move || {
            let _ = to.send(f());
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    pub(super) fn take_photo(&mut self, path: &Path, photo: Result<picture::Picture, String>) {
        let Some(e) = self.pics.edits.as_mut().filter(|e| e.entry.path == path) else { return };
        match photo {
            Ok(p) => (e.small, e.stale, e.said) = (Some(p), true, String::new()),
            Err(why) => e.said = format!("This picture can\u{2019}t be opened: {why}"),
        }
    }

    pub(super) fn take_edited(&mut self, from: &Path, new: Result<PathBuf, String>) {
        match new {
            Ok(p) => {
                // It is the same picture, so what was written about it is true for both.
                self.change_book(|b| {
                    if let Some(note) = b.notes.get(from).cloned() {
                        b.set(&p, note);
                    }
                });
                self.past.lock().unwrap().push(vec![shell::Back { now: p.clone(), was: None }]);
                self.pics.goto = Some(p);
                if let Some(e) = &mut self.pics.edits {
                    e.closing = true;
                }
            }
            Err(why) => {
                if let Some(e) = &mut self.pics.edits {
                    (e.saves, e.said) = (false, format!("This can\u{2019}t be saved: {why}"));
                }
            }
        }
    }

    pub(super) fn edit_window(&mut self, ctx: &mut Context, f: Rect) {
        let open = self.pics.edits.as_ref().is_some_and(|e| !e.closing);
        let come = self.level(ctx, Id::new("edit window"), open as u8 as f32).min(1.0);
        let Some(mut e) = self.pics.edits.take() else { return };
        if !open && come < 0.02 {
            e.images.iter().flatten().for_each(|i| ctx.remove_image(i.0));
            return;
        }
        if let (true, Some(small)) = (e.stale, &e.small) {
            e.stale = false;
            for (n, p) in [(0, small.clone()), (1, retouch::apply(small, &e.edits))] {
                if n == 1 || e.images[0].is_none() {
                    let size = vec2(p.width as f32, p.height as f32);
                    if let Some(old) = e.images[n].replace((p.upload(ctx), size)) {
                        ctx.remove_image(old.0);
                    }
                }
            }
        }
        let (mut ui, b, cancel) = inner_window(ctx, f, "edit pictures", "Edit Pictures", vec2(770.0, 500.0), come, open, Color::hex(0xB4C1DA));
        #[cfg(test)]
        {
            self.pics.at = Some(b);
        }
        let ui = &mut ui;
        let mut cancel = cancel;
        // Without room, there are only the picture and its tools.
        let facts = if b.width() > 600.0 { 268.0 } else { 0.0 };
        let stage = Rect { min: b.min + vec2(22.0, 80.0), max: vec2(b.max.x - 22.0 - facts, b.max.y - 58.0) };
        let l = look::fit(ui, &e.entry.path.file_stem().unwrap_or_default().to_string_lossy(), &TextStyle::new(16.0), stage.width());
        ui.painter().text(vec2(stage.min.x + 2.0, (b.min.y + 46.0 - l.size.y / 2.0).round()), &l, Color::hex(0x2163BC));
        let (first, wide) = tab(ui, Id::new("original"), "Original", stage.min.x, stage.min.y, !e.edited);
        let (second, _) = tab(ui, Id::new("edited"), "Edited", stage.min.x + wide, stage.min.y, e.edited);
        if first || second {
            e.edited = second;
        }
        let mut p = ui.painter();
        p.gradient(stage, 4.0, Color::hex(0xE3EDFA), Color::hex(0xD3DEF0), vec2(0.0, 1.0));
        p.stroke(stage.shrink(0.5), 4.0, 1.0, LIGHT.alpha(0.7));
        drop(p);
        let room = Rect { min: stage.min + vec2(1.0, 1.0), max: stage.max - vec2(1.0, 40.0) };
        ui.painter().fill(room, 0.0, Color::hex(0x1B2A3E));
        let mut act = None;
        if let Some((image, size)) = e.images[e.edited as usize] {
            let r = Rect::from_center_size(room.center(), size * (room.width() / size.x).min(room.height() / size.y));
            ui.painter().image(r, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            if e.eye && e.edited && !e.saves {
                let res = ui.interact(Id::new("red eye"), r, Sense::Click);
                if let Some(at) = ui.ctx.input.pointer.filter(|at| res.hovered && r.contains(*at)) {
                    let far = r.width().min(r.height()) / 14.0;
                    ui.painter().stroke(Rect::from_center_size(at, Vec2::splat(2.0 * far)), Corner::Capsule, 1.5, Color::white(0.9));
                    ui.ctx.request_repaint();
                    if res.clicked {
                        let (mut u, mut v) = ((at.x - r.min.x) / r.width(), (at.y - r.min.y) / r.height());
                        (0..e.edits.turns).for_each(|_| (u, v) = (v, 1.0 - u));
                        act = Some((u, v));
                    }
                }
            }
        }
        if let (Some(at), Some(small)) = (act, &e.small) {
            if retouch::red_at(small, at) {
                e.edits.eyes.push(at);
                (e.stale, e.said) = (true, "Click the next red eye, or click OK.".into());
            } else {
                e.said = "There is no red eye here.".into();
            }
        }
        // The three tools in their box.
        let tools = rect(stage.min.x + 8.0, room.max.y + 6.0, 120.0, 28.0);
        let mut p = ui.painter();
        p.gradient(tools, 4.0, Color::hex(0xF2F6FC), Color::hex(0xD4DFF0), vec2(0.0, 1.0));
        p.stroke(tools.shrink(0.5), 4.0, 1.0, Color::hex(0x8296BC).alpha(0.7));
        drop(p);
        let ready = e.small.is_some() && !e.saves && open;
        for (n, label) in ["Fix the contrast", "Turn to the right", "Remove red eyes"].into_iter().enumerate() {
            let t = rect(tools.min.x + 40.0 * n as f32, tools.min.y, 40.0, 28.0);
            if n > 0 {
                ui.painter().fill(rect(t.min.x, t.min.y + 5.0, 1.0, 18.0), 0.0, Color::hex(0x8296BC).alpha(0.6));
            }
            let on = [e.edits.contrast, false, e.eye][n];
            if ready {
                let r = look::press(ui, Id::new(label), label, t);
                look::glow(&mut ui.painter(), t.shrink(3.0), if on { 1.8 } else { r.hovered as u8 as f32 });
                ui.focus_ring(r.id, t, 3.0);
                if r.hovered && e.said.is_empty() {
                    look::line(ui, label, 10.8, Weight::Regular, GREY, tools.max.x + 14.0, tools.center().y);
                }
                if r.clicked {
                    (e.edited, e.stale) = (true, true);
                    e.said.clear();
                    match n {
                        0 if !e.edits.contrast && !e.small.as_ref().is_some_and(retouch::dull) => e.said = "The contrast is already good.".into(),
                        0 => e.edits.contrast = !e.edits.contrast,
                        1 => e.edits.turns = (e.edits.turns + 1) % 4,
                        _ => {
                            e.eye = !e.eye;
                            e.said = if e.eye { "Click each red eye.".into() } else { String::new() };
                        }
                    }
                }
            }
            self.album_part(ui, rect(360.0, 20.0 + 22.0 * n as f32, 19.0, 19.0), Rect::from_center_size(t.center() + vec2(1.0, 0.0), Vec2::splat(19.0)));
        }
        let changed = e.edits != Edits::default();
        let l = look::fit(ui, &e.said, &TextStyle::new(10.8), stage.max.x - tools.max.x - 100.0);
        ui.painter().text(vec2(tools.max.x + 14.0, (tools.center().y - l.size.y / 2.0).round()), &l, DEEP);
        if changed && ready && link(ui, Id::new("start again"), "Start ", "again", stage.max.x - 70.0, tools.center().y, false).0 {
            (e.edits, e.stale, e.eye) = (Edits::default(), true, false);
            e.said.clear();
        }
        if facts > 0.0 {
            let note = self.pics.book.notes.get(&e.entry.path).cloned().unwrap_or_default();
            let folder = e.entry.path.parent().map_or(String::new(), |p| self.name_of(p));
            let t = e.entry.taken;
            let x = stage.max.x + 22.0;
            let mut y = stage.min.y + 8.0;
            for (label, value) in [
                ("Comments:", note.comment),
                ("Keywords:", note.keywords.join(", ")),
                ("Stored in:", folder),
                ("Size:", shelf::size(e.entry.size)),
                ("Date:", format!("{} {}", shelf::long(t / shelf::DAY), clock(t))),
            ] {
                if value.is_empty() {
                    continue;
                }
                look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
                let l = look::shorten(ui, &value, &TextStyle::new(10.8).wrap(facts - 100.0), |l| l.size.y < 80.0);
                ui.painter().text(vec2(x + 74.0, y - 7.0), &l, NAME);
                y += l.size.y.max(14.0) + 8.0;
            }
            let l = ui.layout_text("To save both the original and the edited version, click OK.", &TextStyle::new(10.8).weight(Weight::Medium).wrap(facts - 30.0));
            ui.painter().text(vec2(x, stage.max.y - l.size.y - 4.0), &l, Color::hex(0x2E6DB4));
        }
        let y = b.max.y - 35.0;
        if look::button(ui, "edit ok", if e.saves { "Saving\u{2026}" } else { "OK" }, rect(b.max.x - 228.0, y, 100.0, 24.0)) && !e.saves {
            if changed {
                e.saves = true;
                let (path, edits) = (e.entry.path.clone(), e.edits.clone());
                self.on_thread(move || News::Edited(path.clone(), retouch::save(&path, &edits)));
            } else {
                cancel = true;
            }
        }
        cancel |= look::button(ui, "edit cancel", "Cancel", rect(b.max.x - 118.0, y, 100.0, 24.0));
        // What is being saved is there in a moment.
        e.closing |= cancel && !e.saves;
        if e.stale || e.closing {
            ui.ctx.request_repaint();
        }
        self.pics.edits = Some(e);
    }
}
