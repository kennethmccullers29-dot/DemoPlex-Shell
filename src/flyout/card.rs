//! The card of a contact, which comes out of the sidebar like the "card fly-out" of 2002: the last letters from
//! someone, and the ways to reach them. It shares the window with the list of music, for only one is open at a time.

use super::*;
use crate::pins::Person;
use crate::post::{self, Account};
use crate::{apps, send, write};

#[derive(Default)]
pub struct Card {
    /// The place among the contacts.
    pub at: usize,
    pub person: Person,
    /// The user has signed in on the page my Mail, so there are letters to look for.
    signed: bool,
    pub letters: Option<Result<Vec<post::Head>, String>>,
}

fn letters(a: &Account, from: &str) -> Result<Vec<post::Head>, post::Fail> {
    let mut s = post::connect(a)?;
    s.select(post::INBOX)?;
    let mut all = s.from(from, 3)?;
    all.sort_by_key(|h| std::cmp::Reverse(h.at));
    Ok(all)
}

impl Flyout {
    /// Fills the card, and looks for the letters.
    pub fn meet(&mut self, at: usize, person: Person) {
        let known = self.card.as_ref().filter(|c| c.person.mail == person.mail).and_then(|c| c.letters.clone());
        let account = post::account().filter(|_| send::is_address(&person.mail));
        let from = person.mail.clone();
        self.card = Some(Card { at, person, signed: account.is_some(), letters: known });
        if let Some(a) = account {
            let to = self.news.0.clone();
            std::thread::spawn(move || {
                let found = letters(&a, &from).map_err(send::words);
                let _ = to.send(News::Letters(from, found));
                piece::wake();
            });
        }
    }

    pub(super) fn take_letters(&mut self, from: String, found: Result<Vec<post::Head>, String>) {
        if let Some(c) = self.card.as_mut().filter(|c| c.person.mail == from) {
            c.letters = Some(found);
        }
    }

    pub(super) fn draw_card(&mut self, ui: &mut Ui, f: Rect, inside: Rect) {
        let Some(c) = &self.card else { return };
        let (p, letters, signed) = (c.person.clone(), c.letters.clone(), c.signed);
        let mut hide = false;
        // Who it is.
        let picture = PathBuf::from(&p.picture);
        if picture.is_absolute() {
            self.want_cover(ui.ctx, p.picture.clone(), Some(picture), &[]);
        }
        let to = rect(f.min.x + 8.0, f.min.y + 5.0, 27.0, 27.0);
        match self.cover.1.filter(|_| self.cover.0 == p.picture && !p.picture.is_empty()) {
            Some(i) => {
                ui.painter().shadow(to.translate(vec2(0.0, 1.0)), 0.0, 3.0, Color::black(0.4));
                ui.painter().image(to, 0.0, i, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            None => look::buddy(&mut ui.painter(), to),
        }
        let room = f.width() - 74.0;
        let l = look::fit(ui, &p.name, &TextStyle::new(13.0).weight(Weight::Semibold), room);
        let y = f.min.y + if p.job.is_empty() { 18.5 } else { 12.5 };
        look::shaded(&mut ui.painter(), &l, vec2(f.min.x + 43.0, (y - l.size.y / 2.0).round()), Color::WHITE, &look::ON_SIDE);
        let l = look::fit(ui, &p.job, &TextStyle::new(10.0), room);
        ui.painter().text(vec2(f.min.x + 43.0, (f.min.y + 27.0 - l.size.y / 2.0).round()), &l, Color::hex(0xDCEBFF));

        let x = inside.min.x + 14.0;
        let wide = inside.width() - 28.0;
        let mut y = inside.min.y + 20.0;
        let head = |ui: &mut Ui, text: &str, y: f32| look::line(ui, text, 14.0, Weight::Regular, Color::hex(0x5D9EEB), x, y);
        let line = |ui: &mut Ui, id: Id, text: &str, x: f32, y: f32, room: f32| -> bool {
            let l = look::fit(ui, text, &TextStyle::new(11.0).weight(Weight::Medium), room);
            let r = look::press(ui, id, text, rect(x - 3.0, y - 9.0, room + 6.0, 18.0));
            if r.hovered {
                look::glow(&mut ui.painter(), r.rect, 1.0);
            }
            ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, DEEP);
            ui.focus_ring(r.id, r.rect, 3.0);
            r.clicked
        };
        if signed {
            head(ui, &format!("Messages from {}", p.first()), y);
            y += 22.0;
            let grey = |ui: &mut Ui, text: &str| {
                let l = look::fit(ui, text, &TextStyle::new(10.8), wide);
                ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, INK);
            };
            match &letters {
                None => grey(ui, "Looking for messages\u{2026}"),
                Some(Err(why)) => grey(ui, why),
                Some(Ok(all)) if all.is_empty() => grey(ui, "There are none in your inbox."),
                Some(Ok(all)) => {
                    for h in all {
                        if let Some([.., icons]) = self.art {
                            let from = rect(if h.new { 0.0 } else { 24.0 }, 0.0, 22.0, 22.0);
                            look::part(&mut ui.painter(), icons, side::LETTERS_SIZE, from, rect(x - 2.0, y - 9.0, 18.0, 18.0));
                        }
                        if line(ui, Id::new(("letter", h.uid)), &h.subject, x + 21.0, y, wide - 21.0) {
                            files::show(Some(std::path::Path::new(&format!("{}:{}", files::MAIL, h.uid))));
                            hide = true;
                        }
                        y += 20.0;
                    }
                    y -= 20.0;
                }
            }
            y += 32.0;
        }
        head(ui, "Communicate", y);
        y += 22.0;
        let first = p.first();
        let none = p.mail.is_empty() && p.call().is_none() && p.chat().is_none();
        for (n, (can, text)) in [
            (!p.mail.is_empty(), format!("Send an e-mail to {first}")),
            (p.call().is_some(), format!("Call {}", p.phone)),
            (p.chat().is_some(), format!("Chat with {first}")),
            (none, format!("Add an address for {first}")),
        ]
        .into_iter()
        .enumerate()
        {
            if !can {
                continue;
            }
            if line(ui, Id::new(("reach", n)), &text, x, y, wide) {
                match n {
                    0 => write::to(&p.mail),
                    1 => p.call().iter().for_each(|c| apps::open(c)),
                    2 => p.chat().iter().for_each(|c| apps::open(c)),
                    _ => files::show(Some(std::path::Path::new(&format!("{}:{}", files::CONTACTS, self.card.as_ref().map_or(0, |c| c.at))))),
                }
                hide = true;
            }
            y += 20.0;
        }
        if let Some(soon) = p.birthday_soon() {
            y += 10.0;
            let l = look::fit(ui, &soon, &TextStyle::new(11.0).weight(Weight::Medium), wide);
            ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, Color::hex(0xD87400));
        }
        if hide {
            self.hide(ui.ctx);
        }
    }
}
