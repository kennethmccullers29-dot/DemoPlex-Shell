//! The page "my Contacts" of the file window, after "contact details" of 2002: everyone at the left, and all about the
//! one that is chosen beside them. They are kept in the file with the pins, which the sidebar shows too.

use super::*;
use crate::pins::Person;
use crate::{send, write};

const ROW: f32 = 30.0;
const ORANGE: Color = Color::hex(0xE98300);

#[derive(Clone, Debug)]
pub enum Do {
    New,
    Edit,
    Delete,
    /// Puts back who was deleted last.
    Undo,
    Save,
    Cancel,
    Choose(Person),
    Picture,
    NoPicture,
}

#[derive(Default)]
pub struct People {
    pub all: Vec<Person>,
    pub chosen: Option<Person>,
    /// Who is being changed, or nobody for a new one, and what the fields say.
    pub edits: Option<(Option<Person>, Person)>,
    gone: Option<Person>,
    /// The place in the file of the one that was clicked in the sidebar.
    pub goto: Option<usize>,
    pub scroll: f32,
    follow: bool,
    error: Option<String>,
}

impl People {
    /// The page is left, and with it what went wrong there.
    pub(super) fn gone_away(&mut self) {
        (self.error, self.gone) = (None, None);
    }
}

/// Changes the file, and tells the sidebar.
fn change(old: Option<&Person>, new: Option<Person>) -> Result<(), String> {
    pins::edit(|p| p.change_person(old, new)).map_err(|e| format!("The contacts can\u{2019}t be written: {e}"))?;
    piece::send(piece::SIDE, piece::Message::PinsChanged);
    Ok(())
}

impl Files {
    pub(super) fn contacts(&self) -> bool {
        self.place == Place::Contacts
    }

    pub(super) fn read_people(&mut self) {
        let m = &mut self.people;
        match pins::load() {
            Some(p) => (m.all, m.error) = (p.people().cloned().collect(), None),
            None => m.error = Some("The file with your contacts can\u{2019}t be read.".into()),
        }
        if let Some(i) = m.goto.take() {
            m.chosen = m.all.get(i).cloned();
            m.follow = true;
        }
        if m.chosen.as_ref().is_some_and(|c| !m.all.contains(c)) {
            m.chosen = None;
        }
    }

    /// Who the page shows, by name.
    pub fn people_shown(&self) -> Vec<Person> {
        self.people_with(&self.filter.text)
    }

    /// Those with all of these words.
    pub(super) fn people_with(&self, text: &str) -> Vec<Person> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let fits = |p: &&Person| {
            let all = [&p.name, &p.mail, &p.phone, &p.job].map(|s| s.to_lowercase()).join(" ");
            words.iter().all(|w| all.contains(w))
        };
        let mut shown: Vec<Person> = self.people.all.iter().filter(fits).cloned().collect();
        shown.sort_by(|a, b| shelf::natural(&a.name, &b.name));
        shown
    }

    /// Keeps what was typed, so that going somewhere else loses nothing. Says whether that worked.
    pub(super) fn keep_person(&mut self) -> bool {
        let Some((old, mut new)) = self.people.edits.take() else { return true };
        for t in [&mut new.name, &mut new.mail, &mut new.phone, &mut new.job, &mut new.birthday, &mut new.link] {
            *t = t.trim().into();
        }
        let mail = new.mail.strip_prefix("mailto:").unwrap_or(&new.mail).to_string();
        new.mail = mail;
        if new == Person::default() || old.as_ref() == Some(&new) {
            return true;
        }
        let mut fail = |new: Person, why: &str| {
            self.people.error = Some(why.into());
            self.people.edits = Some((old.clone(), new));
            false
        };
        if !new.mail.is_empty() && !send::is_address(&new.mail) {
            return fail(new, "This is not a mail address.");
        }
        if new.name.is_empty() {
            new.name = if new.mail.is_empty() { return fail(new, "Type a name first.") } else { new.mail.clone() };
        }
        if let Err(why) = change(old.as_ref(), Some(new.clone())) {
            return fail(new, &why);
        }
        self.people.chosen = Some(new);
        self.people.follow = true;
        self.read_people();
        // As it was written, which may differ in signs that the file can't have.
        if self.people.chosen.is_none() {
            self.people.chosen = self.people.all.last().cloned();
        }
        true
    }

    /// The sender of a letter becomes a contact, and the page shows it.
    pub(super) fn add_person(&mut self, name: &str, mail: &str) {
        if !send::is_address(mail) {
            return;
        }
        let new = Person { name: name.replace('|', "/"), mail: mail.into(), ..Default::default() };
        match change(None, Some(new)) {
            Ok(()) => {
                self.people.goto = Some(pins::load().map_or(0, |p| p.people().count().saturating_sub(1)));
                self.go(Place::Contacts);
            }
            Err(why) => self.post.error = Some(why),
        }
    }

    pub fn people_act(&mut self, act: Do) {
        match act {
            Do::Cancel => {
                self.people.edits = None;
                self.people.error = None;
                return;
            }
            Do::Picture => {
                if let (Some(p), Some((_, new))) = (shell::pick_picture(self.hwnd), &mut self.people.edits) {
                    new.picture = p.to_string_lossy().into_owned();
                }
                return;
            }
            Do::NoPicture => {
                if let Some((_, new)) = &mut self.people.edits {
                    new.picture.clear();
                }
                return;
            }
            _ => {}
        }
        // All others leave the fields.
        if !self.keep_person() {
            return;
        }
        match act {
            Do::New => {
                self.people.chosen = None;
                self.people.edits = Some(Default::default());
                self.focus = Some("person name");
            }
            Do::Edit => {
                if let Some(p) = self.people.chosen.clone() {
                    self.people.edits = Some((Some(p.clone()), p));
                    self.focus = Some("person name");
                }
            }
            Do::Delete => {
                if let Some(p) = self.people.chosen.take() {
                    match change(Some(&p), None) {
                        Ok(()) => self.people.gone = Some(p),
                        Err(why) => self.people.error = Some(why),
                    }
                    self.read_people();
                }
            }
            Do::Undo => {
                if let Some(p) = self.people.gone.take() {
                    match change(None, Some(p.clone())) {
                        Ok(()) => (self.people.chosen, self.people.follow) = (Some(p), true),
                        Err(why) => (self.people.gone, self.people.error) = (Some(p), Some(why)),
                    }
                    self.read_people();
                }
            }
            Do::Choose(p) => self.people.chosen = Some(p),
            _ => {}
        }
    }

    pub(super) fn people_verb(&mut self, act: &Act) {
        match act {
            Act::Verb("delete") => self.people_act(Do::Delete),
            Act::Open => self.people_act(Do::Edit),
            _ => {}
        }
    }

    pub(super) fn people_tools(&mut self, ui: &mut Ui, f: Rect, acts: &mut Vec<Act>) {
        let some = self.people.chosen.is_some();
        self.icon_tools(ui, f, acts, vec![
            ("New Contact", rect(0.0, 0.0, 19.0, 22.0), true, Act::People(Do::New)),
            ("Edit Contact", rect(108.0, 28.0, 19.0, 19.0), some && self.people.edits.is_none(), Act::People(Do::Edit)),
            ("Delete", rect(36.0, 0.0, 21.0, 22.0), some, Act::People(Do::Delete)),
        ]);
    }

    pub(super) fn left_of_people(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        if let Some(f) = self.unfold(ui, "people ", "tasks", 16.5, x, &mut y) {
            y += 23.0;
            let p = self.people.chosen.clone().filter(|_| self.people.edits.is_none()).unwrap_or_default();
            let mut tasks = Vec::new();
            if !p.mail.is_empty() {
                tasks.push((format!("Send {} a message", p.first()), 0.0));
            }
            if p.call().is_some() {
                tasks.push((format!("Call {}", p.first()), 72.0));
            }
            if p.chat().is_some() {
                tasks.push((format!("Chat with {}", p.first()), 72.0));
            }
            let own = tasks.len();
            if self.people.gone.is_some() {
                tasks.push(("Undo delete".into(), 108.0));
            }
            tasks.push(("Open the file".into(), 72.0));
            for (n, (name, icon)) in tasks.into_iter().enumerate() {
                self.icon(ui, rect(icon, 28.0, 19.0, 19.0), vec2(x, y - 9.0), 1.0);
                let short: String = if name.chars().count() > 22 { name.chars().take(21).chain(['\u{2026}']).collect() } else { name.clone() };
                if self.words(ui, Id::new(("person task", n)), &short, "", x + 22.0, y, false) {
                    match &name[..] {
                        "Undo delete" if n >= own => acts.push(Act::People(Do::Undo)),
                        "Open the file" if n >= own => side::edit_pins(),
                        s if s.starts_with("Send") => write::to(&p.mail),
                        s if s.starts_with("Call") => p.call().iter().for_each(|c| apps::open(c)),
                        _ => p.chat().iter().for_each(|c| apps::open(c)),
                    }
                }
                y += 21.0;
            }
            self.folded(ui, f, &mut y);
        }
        y += 14.0;
        if let Some(f) = self.unfold(ui, "find ", "people", 16.5, x, &mut y) {
            y += 22.0;
            look::line(ui, "Containing:", 10.8, Weight::Regular, GREY, x + 4.0, y);
            let r = self.field(ui, x, y + 9.0, 130.0);
            let mut text = self.filter.text.clone();
            self.edit(ui, "filter", &mut text, "type here", r, 10.8, 0);
            if text != self.filter.text {
                self.people.scroll = 0.0;
                acts.push(Act::Filter(Filter { text, ..self.filter.clone() }));
            }
            y += 44.0;
            self.folded(ui, f, &mut y);
        }
        y
    }

    pub(super) fn people_page(&mut self, ui: &mut Ui, page: Rect, acts: &mut Vec<Act>) {
        let shown = self.people_shown();
        let end = page.min.x + (page.width() * 0.38).clamp(170.0, 270.0);
        let w = look::line(ui, "my ", 26.0, Weight::Regular, Color::hex(0x5C9EEA), page.min.x + 10.0, page.min.y + 24.0);
        look::line(ui, "Contacts", 26.0, Weight::Regular, Color::hex(0x2466BD), page.min.x + 10.0 + w, page.min.y + 24.0);
        let status = match &self.people.error {
            // Else it is beside the fields.
            Some(e) if self.people.edits.is_none() => (e.clone(), Color::hex(0xB03A2E)),
            _ => (format!("{} of {} contacts", shown.len(), self.people.all.len()), LIGHT),
        };
        let l = look::fit(ui, &status.0, &TextStyle::new(10.4), page.width() - 40.0);
        ui.painter().text(vec2(page.min.x + 10.0, page.max.y - 16.0), &l, status.1);

        let area = Rect { min: vec2(page.min.x, page.min.y + 50.0), max: vec2(end - 2.0, page.max.y - 22.0) };
        self.people_keys(ui, &shown);
        let tall = shown.len() as f32 * ROW + 4.0;
        if std::mem::take(&mut self.people.follow)
            && let Some(n) = shown.iter().position(|p| Some(p) == self.people.chosen.as_ref())
        {
            let y = n as f32 * ROW;
            self.people.scroll = self.people.scroll.min(y).max(y + ROW - area.height());
        }
        let whole = ui.clip;
        ui.clip = area;
        if shown.is_empty() {
            let why = if self.people.all.is_empty() { "Nobody is here yet." } else { "Nobody here fits." };
            look::line(ui, why, 10.8, Weight::Regular, GREY, area.min.x + 12.0, area.min.y + 14.0);
        }
        for (n, p) in shown.iter().enumerate() {
            let b = rect(area.min.x + 2.0, area.min.y + n as f32 * ROW - self.people.scroll, area.width() - 6.0, ROW);
            if !b.intersects(&area) {
                continue;
            }
            let r = look::press(ui, Id::new(("person", n)), &p.name, b);
            if Some(p) == self.people.chosen.as_ref() {
                let mut q = ui.painter();
                q.gradient(b.shrink(1.0), 3.0, Color::WHITE, Color::hex(0xF7F3E4), vec2(0.0, 1.0));
                q.stroke(b.shrink(1.0), 3.0, 1.0, Color::hex(0x6E9BD0));
            } else if r.hovered {
                ui.painter().fill(b, 3.0, LIGHT.alpha(0.12));
            }
            self.portrait(ui, p, rect(b.min.x + 6.0, b.min.y + 4.0, 22.0, 22.0));
            let room = b.width() - 42.0;
            let l = look::fit(ui, &p.name, &TextStyle::new(10.8).weight(Weight::Medium), room);
            ui.painter().text(vec2(b.min.x + 36.0, (b.min.y + 9.5 - l.size.y / 2.0).round()), &l, DEEP);
            let more = [&p.mail, &p.phone, &p.link].into_iter().find(|t| !t.is_empty()).map_or("", |t| t);
            let l = look::fit(ui, more, &TextStyle::new(10.0), room);
            ui.painter().text(vec2(b.min.x + 36.0, (b.min.y + 21.5 - l.size.y / 2.0).round()), &l, GREY);
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(Act::People(Do::Choose(p.clone())));
            }
            if r.double_clicked {
                acts.push(Act::People(Do::Edit));
            }
        }
        ui.clip = whole;
        if tall > area.height()
            && let Some(a) = self.art
        {
            window::bar(ui, a[4], 0, end, area, (area.min.y + 10.0, area.max.y - 10.0), tall, &mut self.people.scroll);
        } else {
            self.people.scroll = 0.0;
        }

        let b = Rect { min: vec2(end + 26.0, page.min.y + 14.0), max: vec2(page.max.x + 16.0, page.max.y - 22.0) };
        let mut p = ui.painter();
        p.fill(b, 8.0, Color::white(0.75));
        p.gradient(Rect { max: vec2(b.max.x, b.min.y + 90.0), ..b }, 8.0, Color::hex(0xBBD8FB), Color::hex(0xBBD8FB).alpha(0.0), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 8.0, 1.0, Color::hex(0x5F9BE3));
        drop(p);
        ui.clip = whole.intersect(b);
        ui.opacity *= self.fresh(ui.ctx, Id::new("someone"), (self.people.edits.is_some(), self.people.chosen.as_ref().map(|p| &p.name)));
        if self.people.edits.is_some() {
            self.person_fields(ui, b, acts);
        } else if let Some(p) = self.people.chosen.clone() {
            self.person(ui, b, &p);
        } else {
            let words = if self.people.all.is_empty() { "New Contact adds the first one." } else { "Choose someone to see more." };
            look::line(ui, words, 11.0, Weight::Regular, NAME, b.min.x + 18.0, b.min.y + 24.0);
        }
        ui.clip = whole;
    }

    fn people_keys(&mut self, ui: &mut Ui, shown: &[Person]) {
        if self.typing || self.menu.is_some() || shown.is_empty() || self.people.edits.is_some() {
            return;
        }
        for (key, m) in ui.ctx.input.keys.clone() {
            let at = shown.iter().position(|p| Some(p) == self.people.chosen.as_ref());
            let to = match key {
                Key::Up if !m.alt => at.map_or(0, |i| i.saturating_sub(1)),
                Key::Down if !m.alt => at.map_or(0, |i| (i + 1).min(shown.len() - 1)),
                Key::Home => 0,
                Key::End => shown.len() - 1,
                _ => continue,
            };
            (self.people.chosen, self.people.follow) = (Some(shown[to].clone()), true);
            ui.ctx.request_repaint();
        }
    }

    /// The picture of someone, or one that stands for it.
    pub(super) fn portrait(&mut self, ui: &mut Ui, p: &Person, to: Rect) {
        let path = PathBuf::from(&p.picture);
        if !path.is_absolute() || self.small(ui, &path, 0, to).is_none() {
            look::buddy(&mut ui.painter(), to);
        }
    }

    /// All about someone.
    fn person(&mut self, ui: &mut Ui, b: Rect, p: &Person) {
        self.portrait(ui, p, rect(b.min.x + 20.0, b.min.y + 22.0, 84.0, 84.0));
        let x = b.min.x + 124.0;
        let room = b.max.x - x - 12.0;
        let l = look::shorten(ui, &p.name, &TextStyle::new(20.0).weight(Weight::Bold).wrap(room), |l| l.size.y < 60.0);
        ui.painter().text(vec2(x, b.min.y + 26.0), &l, ORANGE);
        let y = b.min.y + 32.0 + l.size.y;
        let l = look::fit(ui, &p.job, &TextStyle::new(11.6), room);
        ui.painter().text(vec2(x, y), &l, GREY);
        if let Some(soon) = p.birthday_soon() {
            let l = look::fit(ui, &soon, &TextStyle::new(11.2), room);
            ui.painter().text(vec2(x, y + 20.0), &l, LIGHT);
        }
        let mut y = b.min.y + 136.0;
        let (left, x) = (b.min.x + 92.0, b.min.x + 102.0);
        for (n, (label, value, opens)) in [("e-mail", &p.mail, true), ("phone", &p.phone, true), ("web or chat", &p.link, true), ("birthday", &p.birthday, false)].into_iter().enumerate() {
            if value.is_empty() {
                continue;
            }
            let l = ui.layout_text(label, &TextStyle::new(10.8));
            ui.painter().text(vec2(left - l.size.x, (y - l.size.y / 2.0).round()), &l, GREY);
            let l = look::fit(ui, value, &TextStyle::new(11.4).weight(Weight::Medium), b.max.x - x - 12.0);
            let mut color = DEEP;
            if opens {
                let r = look::press(ui, Id::new(("about", n)), &format!("{label} {value}"), rect(x, y - 9.0, l.size.x, 18.0));
                if r.hovered {
                    color = LIGHT;
                    ui.painter().fill(rect(x, y + 7.0, l.size.x, 1.0), 0.0, LIGHT);
                }
                ui.focus_ring(r.id, r.rect, 2.0);
                if r.clicked {
                    match n {
                        0 => write::to(&p.mail),
                        1 => p.call().iter().for_each(|c| apps::open(c)),
                        _ => p.chat().iter().for_each(|c| apps::open(c)),
                    }
                }
            }
            ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, color);
            y += 24.0;
        }
    }

    fn person_fields(&mut self, ui: &mut Ui, b: Rect, acts: &mut Vec<Act>) {
        let Some((old, mut p)) = self.people.edits.take() else { return };
        let x = b.min.x + 20.0;
        let mut y = b.min.y + 26.0;
        if old.is_some() { two(ui, "edit ", "contact", 16.5, x, y) } else { two(ui, "new ", "contact", 16.5, x, y) };
        y += 24.0;
        self.portrait(ui, &p, rect(x, y, 48.0, 48.0));
        if link(ui, Id::new("picture"), "choose a ", "picture", x + 62.0, y + 16.0, false).0 {
            acts.push(Act::People(Do::Picture));
        }
        if !p.picture.is_empty() && link(ui, Id::new("no picture"), "without a ", "picture", x + 62.0, y + 36.0, false).0 {
            acts.push(Act::People(Do::NoPicture));
        }
        y += 62.0;
        let wide = (b.max.x - x - 98.0).clamp(90.0, 240.0);
        let mut enter = false;
        for (label, name, hint, text) in [
            ("name", "person name", "Ann Example", &mut p.name),
            ("e-mail", "person mail", "ann@example.com", &mut p.mail),
            ("phone", "person phone", "", &mut p.phone),
            ("job title", "person job", "", &mut p.job),
            ("birthday", "person birthday", "May 20", &mut p.birthday),
            ("web or chat", "person link", "a link", &mut p.link),
        ] {
            let l = ui.layout_text(label, &TextStyle::new(10.8));
            ui.painter().text(vec2(x + 72.0 - l.size.x, (y + 9.0 - l.size.y / 2.0).round()), &l, GREY);
            let r = self.field(ui, x + 82.0, y, wide);
            enter |= self.edit(ui, name, text, hint, r, 10.8, 0).0;
            y += 28.0;
        }
        self.people.edits = Some((old, p));
        y += 6.0;
        if look::button(ui, "save person", "Save", rect(x + 82.0, y, 76.0, 24.0)) || enter {
            acts.push(Act::People(Do::Save));
        }
        if look::button(ui, "cancel person", "Cancel", rect(x + 166.0, y, 76.0, 24.0)) {
            acts.push(Act::People(Do::Cancel));
        }
        if let Some(e) = &self.people.error {
            let l = look::fit(ui, e, &TextStyle::new(10.8), b.max.x - x - 94.0);
            ui.painter().text(vec2(x + 82.0, y + 34.0), &l, Color::hex(0xB03A2E));
        }
    }
}
