//! The favorites of the file window: the ones on the bar at the top, the list below the star, and the window that adds
//! one. After "FAV" and "Add to Favorites" of the original demo.

use super::*;
use crate::picture::Picture;
use crate::pins::{Favorite, Line, Pins};

/// The picture `files-search.png`: the page for searches, its icons, and the star when the list is open.
pub const SHEET: Vec2 = vec2(420.0, 362.0);
const STAR: Rect = Rect { min: vec2(180.0, 322.0), max: vec2(220.0, 358.0) };
/// Pages with a name of their own.
const PAGES: [(&str, Place); 8] = [
    ("my Stuff", Place::Stuff),
    ("my Documents", Place::Documents),
    ("my Pictures", Place::Pictures),
    ("my Music", Place::Music),
    ("my Mail", Place::Mail),
    ("my Contacts", Place::Contacts),
    ("my Programs", Place::Programs(None)),
    ("my Control Panel", Place::Panel),
];
/// Before a search. No path has this sign.
const FIND: &str = "find>";
/// The buttons that are on the bar from the start.
pub const FIRST: [&str; 5] = ["Home", "Search", "Mail", "Contacts", "my Music"];
/// The size of the picture that is kept of a website.
const LOOK: (u32, u32) = (240, 180);
const WIDE: f32 = 190.0;
const ROW: f32 = 24.0;
const INK: Color = Color::hex(0xE4F1FF);

#[derive(Clone, Debug)]
pub enum Do {
    /// Opens or closes the list.
    List,
    Open(String),
    /// The window for one that is there.
    Edit(Favorite),
    Bar(Favorite),
    Delete(String),
    /// Takes one of the first buttons off the bar, or puts it back.
    First(&'static str),
    /// Puts the labels at the top below the icons, or beside them.
    Below(bool),
}

#[derive(Default)]
pub struct Favorites {
    pub all: Vec<Favorite>,
    /// The labels at the top are below the icons.
    pub below: bool,
    /// The first buttons that the user took off.
    pub off: Vec<&'static str>,
    /// The pictures of websites by file and width in pixels, and whether the file may have changed since.
    looks: HashMap<(PathBuf, u32), (bool, Option<ImageId>)>,
    /// When the list opened.
    pub open: Option<f64>,
    /// The star at the top, as it was drawn last.
    pub button: Rect,
    scroll: f32,
    pub edits: Option<Edit>,
    /// The window as it was last, which is drawn while it goes.
    left: Option<Edit>,
}

#[derive(Clone)]
pub struct Edit {
    /// Where the one leads that is being changed.
    old: Option<String>,
    pub new: Favorite,
    error: Option<&'static str>,
}

/// How a place is written in the file.
pub fn write(place: &Place) -> Option<String> {
    if let Some((name, _)) = PAGES.iter().find(|p| p.1 == *place) {
        return Some((*name).into());
    }
    match place {
        Place::Folder(f) => Some(f.to_string_lossy().into_owned()),
        Place::Find(root, f) => {
            let kind = f.kind.map_or("", |k| k.word(2));
            let letters = f.letters.map_or(String::new(), |(a, z)| format!("{a}{z}"));
            let when = match f.when {
                When::Days(n) => format!("{n} days"),
                When::Year(y) => y.to_string(),
                _ => String::new(),
            };
            let root = root.as_ref().map_or(String::new(), |r| r.to_string_lossy().into_owned());
            Some(format!("{FIND}{kind}>{letters}>{when}>{root}>{}", f.text))
        }
        _ => None,
    }
}

/// The place that was written, unless it is a file or a website.
pub fn read(to: &str) -> Option<Place> {
    if let Some((_, place)) = PAGES.iter().find(|p| p.0.eq_ignore_ascii_case(to)) {
        return Some(place.clone());
    }
    let mut parts = to.strip_prefix(FIND)?.splitn(5, '>');
    let (kind, letters, when, root, text) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let mut letters = letters.chars();
    let filter = Filter {
        kind: Kind::ALL.into_iter().find(|k| k.word(2) == kind),
        letters: letters.next().zip(letters.next()),
        when: match when.split_once(' ') {
            Some((n, _)) => n.parse().map_or(When::Any, When::Days),
            None => when.parse().map_or(When::Any, When::Year),
        },
        text: text.into(),
        ..Default::default()
    };
    Some(Place::Find((!root.is_empty()).then(|| root.into()), filter))
}

/// What someone typed, as it can be opened.
pub fn typed(to: &str) -> Option<String> {
    let to = to.trim().trim_matches('"');
    let path = Path::new(to);
    if read(to).is_some() || pins::is_web(to) || (path.is_absolute() && path.exists()) {
        return Some(to.into());
    }
    let host = to.split('/').next().unwrap_or_default();
    let site = host.split('.').count() > 1 && host.split('.').all(|p| !p.is_empty());
    (site && !to.contains([' ', '\\', '>', ':'])).then(|| format!("https://{to}"))
}

fn looks() -> PathBuf {
    pins::file().with_file_name("sites")
}

/// Where the picture of a website is kept, which is the same however its address was typed.
pub(super) fn look_of(url: &str) -> PathBuf {
    let url = url.split_once("://").map_or(url, |u| u.1).trim_start_matches("www.").trim_end_matches('/');
    // FNV-1a, for the hash of Rust may change with its version.
    let hash = url.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    looks().join(format!("{hash:016x}"))
}

/// The top of a page, without its scrollbar.
pub(super) fn small_page(p: &Picture) -> Option<Picture> {
    let w = p.width.checked_sub((18.0 * desk::scale()) as u32)?;
    (w >= LOOK.0 && p.height >= LOOK.1).then(|| p.part([0, 0, w.min(p.height * LOOK.0 / LOOK.1), p.height.min(w * LOOK.1 / LOOK.0)], LOOK.0, LOOK.1))
}

impl Files {
    pub fn read_favorites(&mut self) {
        // If the file can't be read now, what was there before stays.
        let Some(p) = pins::load() else { return };
        (self.favs.all, self.favs.below) = (p.favorites(), p.below());
        self.favs.off = FIRST.into_iter().filter(|n| p.hides(&format!("bar {n}"))).collect();
        self.favs.looks.values_mut().for_each(|l| l.0 = true);
        // Nothing stays of a website that is no favorite anymore. While one is being added, it already has its picture.
        if self.favs.edits.is_none() {
            let kept: HashSet<PathBuf> = self.favs.all.iter().map(|f| look_of(&f.to)).collect();
            for f in std::fs::read_dir(looks()).into_iter().flatten().flatten().filter(|f| !kept.contains(&f.path())) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }

    pub fn keep_look(&mut self, url: &str, p: &Picture) {
        let file = look_of(url);
        // The bare pixels, for they are few.
        if let Err(e) = std::fs::create_dir_all(looks()).and_then(|()| std::fs::write(&file, &p.rgba)) {
            eprintln!("can't keep the picture of a website: {e}");
        }
        self.favs.looks.iter_mut().filter(|l| l.0.0 == file).for_each(|l| l.1.0 = true);
    }

    /// The picture of a website, made for this width in pixels.
    fn look(&mut self, ctx: &mut Context, url: &str, wide: u32) -> Option<ImageId> {
        let (stale, image) = self.favs.looks.entry((look_of(url), wide)).or_insert((true, None));
        if std::mem::take(stale) {
            image.take().into_iter().for_each(|i| ctx.remove_image(i));
            let rgba = std::fs::read(look_of(url)).ok().filter(|b| b.len() == (LOOK.0 * LOOK.1 * 4) as usize);
            *image = rgba.map(|rgba| Picture { width: LOOK.0, height: LOOK.1, rgba }.part([0, 0, LOOK.0, LOOK.1], wide, wide * 3 / 4).upload(ctx));
        }
        *image
    }

    fn change_favorites(&mut self, change: impl FnOnce(&mut Pins)) -> bool {
        let done = pins::edit(change);
        if let Err(e) = &done {
            eprintln!("can't write the favorites: {e}");
        }
        self.read_favorites();
        piece::send(piece::SIDE, piece::Message::PinsChanged);
        done.is_ok()
    }

    /// Opens the window for this place.
    pub(super) fn add_favorite(&mut self) {
        let to = self.url().or_else(|| write(&self.place)).unwrap_or_default();
        let new = self.favs.all.iter().find(|f| f.is(&to)).cloned();
        let old = new.as_ref().map(|f| f.to.clone());
        let new = new.unwrap_or_else(|| Favorite { name: if to.is_empty() { String::new() } else { self.title() }, to, bar: false });
        if let Some(p) = self.look_now(&new.to) {
            self.keep_look(&new.to, &p);
        }
        self.favs.edits = Some(Edit { old, new, error: None });
        self.focus = Some("favorite");
        self.fields += 1;
    }

    pub fn favorite_act(&mut self, what: Do, time: f64) {
        let was = self.favs.open.take();
        match what {
            Do::List if was.is_none() => {
                self.read_favorites();
                (self.favs.open, self.favs.scroll) = (Some(time), 0.0);
            }
            Do::List => {}
            Do::Open(to) => match read(&to) {
                Some(p) => self.go(p),
                None if crate::web::is_link(&to) => self.open_favorite(&to),
                None if Path::new(&to).is_absolute() => self.open_path(Path::new(&to)),
                None => {}
            },
            Do::Edit(f) => {
                self.favs.edits = Some(Edit { old: Some(f.to.clone()), new: f, error: None });
                self.focus = Some("favorite");
                self.fields += 1;
            }
            Do::Bar(f) => _ = self.change_favorites(|p| p.set_favorite(None, Favorite { bar: !f.bar, ..f })),
            Do::First(name) => _ = self.change_favorites(|p| p.toggle_tile(&format!("bar {name}"))),
            Do::Below(b) => _ = self.change_favorites(|p| p.set_below(b)),
            Do::Delete(to) => _ = self.change_favorites(|p| p.drop_favorite(&to)),
        }
    }

    fn keep_favorite(&mut self) {
        let Some(mut e) = self.favs.edits.take() else { return };
        e.new.name = e.new.name.trim().into();
        match typed(&e.new.to) {
            _ if e.new.name.is_empty() => e.error = Some("It needs a name."),
            None => e.error = Some("This is not a website, and there is no such folder or file."),
            Some(to) => {
                let new = Favorite { to, ..e.new.clone() };
                let old = e.old.clone();
                // A new folder also comes into the sidebar.
                let folder = Some(PathBuf::from(&new.to)).filter(|p| old.is_none() && p.is_absolute() && p.is_dir()).map(Line::Folder);
                let change = |p: &mut Pins| {
                    p.set_favorite(old.as_deref(), new);
                    if let Some(l) = folder.filter(|l| !p.0.contains(l)) {
                        p.0.push(l);
                    }
                };
                if self.change_favorites(change) {
                    return;
                }
                e.error = Some("Your favorites can\u{2019}t be saved right now.");
            }
        }
        self.favs.edits = Some(e);
    }

    /// What stands for a favorite, as large as fits.
    pub(super) fn favorite_icon(&mut self, ui: &mut Ui, to: &str, r: Rect) {
        let Some(art) = self.art else { return };
        let fit = |size: Vec2| Rect::from_center_size(r.center(), size * (r.width() / size.x).min(r.height() / size.y));
        let (sheet, whole, from) = match read(to) {
            Some(Place::Stuff) => (art[3], OLD, rect(4.0, 0.0, 36.0, 35.0)),
            Some(Place::Documents) => (art[3], OLD, rect(192.0, 64.0, 84.0, 78.0)),
            Some(Place::Pictures) => (art[3], OLD, rect(280.0, 64.0, 80.0, 78.0)),
            Some(Place::Music) => (art[3], OLD, rect(111.0, 0.0, 34.0, 37.0)),
            Some(Place::Mail) => (art[8], mail::ICONS, rect(72.0, 56.0, 43.0, 37.0)),
            Some(Place::Programs(_)) => (art[11], programs::SHEET, rect(107.0, 106.0, 72.0, 70.0)),
            Some(Place::Panel) => (art[11], programs::SHEET, rect(332.0, 398.0, 48.0, 48.0)),
            Some(Place::Contacts) => return look::buddy(&mut ui.painter(), fit(vec2(1.0, 1.0)).shrink(1.0)),
            Some(_) => (art[3], OLD, rect(51.0, 0.0, 41.0, 37.0)),
            None if pins::is_web(to) => {
                let b = fit(vec2(4.0, 3.0)).shrink(1.0);
                let px = |v: f32| (v * ui.ctx.pixels_per_point).round() / ui.ctx.pixels_per_point;
                let wide = (b.width() * ui.ctx.pixels_per_point).round();
                let b = rect(px(b.min.x), px(b.min.y), px(b.width()), (wide as u32 * 3 / 4) as f32 / ui.ctx.pixels_per_point);
                if let Some(image) = self.look(ui.ctx, to, wide as u32) {
                    let mut p = ui.painter();
                    p.shadow(b.translate(vec2(0.0, 1.0)), 0.0, 3.0, Color::hex(0x00287A).alpha(0.5));
                    p.fill(b.expand(1.0), 0.0, Color::WHITE);
                    p.image(b, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                    return;
                }
                // A small page, until it was visited.
                let mut p = ui.painter();
                p.shadow(b.translate(vec2(0.0, 1.0)), 0.0, 3.0, Color::hex(0x00287A).alpha(0.4));
                p.fill(b, 0.0, Color::WHITE);
                let part = |x: f32, y: f32, w: f32, h: f32| rect(b.min.x + x * b.width(), b.min.y + y * b.height(), w * b.width(), h * b.height());
                p.fill(part(0.06, 0.08, 0.88, 0.2), 0.0, Color::hex(0x3E86DB));
                p.fill(part(0.06, 0.38, 0.24, 0.52), 0.0, Color::hex(0xBFD8F5));
                for n in 0..4 {
                    p.fill(part(0.38, 0.38 + 0.15 * n as f32, if n == 3 { 0.32 } else { 0.54 }, 0.07), 0.0, Color::hex(0x8FA9C6));
                }
                return;
            }
            None => {
                self.small(ui, Path::new(to), 0, r);
                return;
            }
        };
        look::part(&mut ui.painter(), sheet, whole, from, fit(from.size()));
    }

    /// The two ways that the top of the window can look, and the buttons that it can do without.
    pub(super) fn styles(&self) -> Vec<Item> {
        let one = |name: &str, below: bool| Item { on: self.favs.below == below, ..item(name, Act::Fav(Do::Below(below))) };
        let first = |name: &'static str| Item { on: !self.favs.off.contains(&name), ..item(name, Act::Fav(Do::First(name))) };
        let mut all = vec![one("Labels beside the icons", false), one("Labels below the icons", true), split()];
        all.extend(FIRST.into_iter().map(first));
        all
    }

    pub(super) fn label_style(&self) -> TextStyle {
        TextStyle::new(if self.favs.below { 11.0 } else { 12.6 }).weight(Weight::Medium)
    }

    /// Where the icon and the label go on a button at the top of the window.
    pub(super) fn on_button(&self, b: Rect, icon: Vec2, label: Vec2) -> (Rect, Vec2) {
        if self.favs.below {
            let size = icon * (32.0 / icon.y).min(1.0);
            let at = vec2(b.center().x - size.x / 2.0, b.min.y + (32.0 - size.y) / 2.0);
            return (Rect::from_min_size(at, size), vec2((b.center().x - label.x / 2.0).round(), (b.min.y + 42.0 - label.y / 2.0).round()));
        }
        (Rect::from_min_size(b.min + vec2(0.0, 1.0), icon), vec2(b.min.x + icon.x, (b.min.y + 19.0 - label.y / 2.0).round()))
    }

    /// The menu for one of them.
    pub(super) fn favorite_menu(&self, ctx: &Context, f: &Favorite) -> Act {
        let items = vec![
            item(if f.bar { "Take off the bar" } else { "Pin to the bar" }, Act::Fav(Do::Bar(f.clone()))),
            split(),
            item("Change\u{2026}", Act::Fav(Do::Edit(f.clone()))),
            item("Delete", Act::Fav(Do::Delete(f.to.clone()))),
        ];
        Act::Menu(ctx.pointer_or(self.favs.button.min), items)
    }

    /// The open list below the star.
    pub(super) fn favorites_list(&mut self, ctx: &mut Context, f: Rect, acts: &mut Vec<Act>) {
        let id = Id::new("favorites list");
        let come = self.level(ctx, id, self.favs.open.is_some() as u8 as f32);
        if self.favs.open.is_none() && come < 0.02 {
            return;
        }
        let since = self.favs.open.unwrap_or(f64::MAX);
        let layer = ctx.layer(id, Order::Popup);
        let button = self.favs.button;
        // The star stands on a piece that rises from the list.
        let tab = Rect { min: vec2(button.min.x - 8.0, button.min.y - 8.0), max: vec2(button.max.x + 8.0, button.max.y + 6.0) };
        let mut all = self.favs.all.clone();
        all.retain(|f| !self.msn || pins::is_web(&f.to));
        all.sort_by_key(|f| !f.bar);
        let pinned = all.iter().filter(|f| f.bar).count();
        let gap = if pinned > 0 && pinned < all.len() { 11.0 } else { 0.0 };
        let rows = all.len().max(1) as f32 * ROW + gap;
        let left = (tab.max.x - WIDE).max(f.min.x + window::NEAR + 2.0);
        let room = f.max.y - FAR - 8.0 - tab.max.y;
        let b = rect(left, tab.max.y, tab.max.x - left, (41.0 + rows + 8.0 + ROW).min(room));
        let mut ui = Ui::new(ctx, layer, id, f);
        ui.opacity = come.min(1.0);
        ui.ghost = self.favs.open.is_none();
        for (n, r) in [b, tab].into_iter().enumerate() {
            let _ = ui.interact(id.with(("back", n)), r, Sense::Hover);
        }
        let (top, bottom, edge) = (Color::hex(0x74AEEE), Color::hex(0x4672B2), Color::hex(0xA9D2FF));
        let down = vec2(0.0, 1.0);
        let mut p = ui.painter();
        p.shadow(b.translate(vec2(1.0, 2.0)), 1.0, 7.0, Color::hex(0x00205F).alpha(0.45));
        p.gradient(tab, 0.0, top.alpha(0.0), top, down);
        p.gradient(b, 0.0, top, bottom, down);
        for x in [tab.min.x, tab.max.x - 1.0] {
            p.gradient(rect(x, tab.min.y, 1.0, tab.height()), 0.0, edge.alpha(0.0), edge, down);
        }
        for r in [
            rect(b.min.x, b.min.y, tab.min.x - b.min.x + 1.0, 1.0),
            rect(b.min.x, b.min.y, 1.0, b.height()),
            rect(b.max.x - 1.0, b.min.y, 1.0, b.height()),
            rect(b.min.x, b.max.y - 1.0, b.width(), 1.0),
        ] {
            p.fill(r, 0.0, edge);
        }
        drop(p);
        let l = ui.layout_text("Favorites", &self.label_style());
        let (icon, at) = self.on_button(button, STAR.size(), l.size);
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[10], SHEET, STAR, icon);
        }
        look::shaded(&mut ui.painter(), &l, at, Color::WHITE, &ON_WINDOW);

        let mut leave = false;
        let row = |ui: &mut Ui, id: Id, label: &str, r: Rect| {
            let res = look::press(ui, id, label, r);
            if res.hovered {
                look::glow(&mut ui.painter(), r, 1.0);
            }
            ui.focus_ring(res.id, r.shrink(1.0), 3.0);
            res
        };
        if look::press(&mut ui, id.with("star"), "Close the favorites", tab).clicked {
            leave = true;
        }
        let r = rect(b.min.x + 4.0, b.min.y + 8.0, b.width() - 8.0, 22.0);
        if row(&mut ui, id.with("add"), "Add to Favorites", r).clicked {
            leave = true;
            acts.push(Act::Favorite);
        }
        let w = look::line(&mut ui, "Add to ", 10.8, Weight::Bold, INK, b.min.x + 13.0, r.center().y);
        look::line(&mut ui, "Favorites\u{2026}", 10.8, Weight::Medium, INK, b.min.x + 13.0 + w, r.center().y);
        let line = |ui: &mut Ui, y: f32| ui.painter().fill(rect(b.min.x + 13.0, y, b.width() - 26.0, 1.0), 0.0, Color::hex(0x9CC8F8));
        line(&mut ui, b.min.y + 35.0);

        let list = Rect { min: vec2(b.min.x + 1.0, b.min.y + 39.0), max: vec2(b.max.x - 1.0, b.max.y - ROW - 1.0) };
        let most = (rows + 6.0 - list.height()).max(0.0);
        self.favs.scroll = (self.favs.scroll - ui.scroll_wheel(id.with("wheel"), list, false, true).y).clamp(0.0, most);
        let whole = ui.clip;
        ui.clip = list;
        let mut y = list.min.y + 3.0 - self.favs.scroll;
        if all.is_empty() {
            look::line(&mut ui, "Nothing here yet.", 10.8, Weight::Regular, INK, b.min.x + 13.0, y + ROW / 2.0);
        }
        for (n, one) in all.iter().enumerate() {
            if n == pinned && gap > 0.0 {
                line(&mut ui, y + 5.0);
                y += gap;
            }
            let r = rect(b.min.x + 4.0, y, b.width() - 8.0, ROW);
            y += ROW;
            if !r.intersects(&list) {
                continue;
            }
            let res = row(&mut ui, id.with(&one.to), &one.name, r);
            if res.clicked {
                acts.push(Act::Fav(Do::Open(one.to.clone())));
            } else if res.secondary_clicked {
                leave = true;
                acts.push(self.favorite_menu(ui.ctx, one));
            }
            self.favorite_icon(&mut ui, &one.to, rect(r.min.x + 9.0, r.min.y + 3.0, 22.0, 18.0));
            look::faded(&mut ui, &one.name, TextStyle::new(10.8).weight(Weight::Medium), INK, r.min.x + 39.0, r.center().y, r.width() - 44.0, &ON_WINDOW);
        }
        ui.clip = whole;
        // The dark end of the original, which said "more Favorites".
        let foot = rect(b.min.x + 1.0, b.max.y - ROW - 1.0, b.width() - 2.0, ROW);
        ui.painter().fill(foot, 0.0, Color::hex(0x325A96));
        let words = if all.is_empty() { "A folder, a search or a website" } else { "Right-click one to pin it" };
        look::line(&mut ui, words, 10.0, Weight::Medium, INK.alpha(0.85), b.min.x + 13.0, foot.center().y);

        if self.favs.open.is_none() {
            return;
        }
        let outside = ctx.pressed_outside(b) && ctx.pressed_outside(tab);
        if leave || (outside && ctx.time > since) || ctx.input.take_key(Key::Escape) {
            self.favs.open = None;
            ctx.request_repaint();
        }
    }

    /// The window "Add to Favorites", which has to be answered.
    pub(super) fn favorite_window(&mut self, ctx: &mut Context, f: Rect) {
        let id = Id::new("add to favorites");
        let open = self.favs.edits.is_some();
        let come = self.level(ctx, id, open as u8 as f32).min(1.0);
        let Some(mut e) = self.favs.edits.take().or_else(|| self.favs.left.take()) else { return };
        if !open && come < 0.02 {
            return;
        }
        let layer = ctx.layer(id, Order::Popup);
        let mut ui = Ui::new(ctx, layer, id, f);
        (ui.opacity, ui.ghost) = (come, !open);
        let inner = Rect { min: f.min + Vec2::splat(window::NEAR), max: f.max - Vec2::splat(FAR) };
        let _ = ui.interact(id.with("behind"), inner, Sense::Click);
        let b = Rect::from_center_size(inner.center() - vec2(0.0, 14.0 * (1.0 - come)), vec2(430.0, 214.0));
        let b = b.translate(vec2(b.min.x.round() - b.min.x, b.min.y.round() - b.min.y));
        let down = vec2(0.0, 1.0);
        let mut p = ui.painter();
        p.fill(inner, 11.0, Color::hex(0x0B2A5E).alpha(0.25));
        p.shadow(b.translate(vec2(3.0, 4.0)), 11.0, 14.0, Color::black(0.5));
        p.gradient(b, 11.0, Color::hex(0x7CC0FF), Color::hex(0x3F7FD8), down);
        p.gradient(Rect { min: b.min + vec2(1.0, 31.0), max: b.max - vec2(1.0, 1.0) }, 10.0, Color::hex(0x0D2F66), Color::hex(0x5D77B8), down);
        p.fill(rect(b.min.x + 1.0, b.max.y - 47.0, b.width() - 2.0, 1.0), 0.0, Color::hex(0x5C9BEA));
        drop(p);
        let title = if e.old.is_some() { "Change Favorite" } else { "Add to Favorites" };
        let l = ui.layout_text(title, &TextStyle::new(12.6).weight(Weight::Medium));
        look::shaded(&mut ui.painter(), &l, vec2((b.center().x - l.size.x / 2.0).round(), (b.min.y + 16.0 - l.size.y / 2.0).round()), Color::WHITE, &ON_WINDOW);
        let to = typed(&e.new.to).unwrap_or_default();
        // A page is wider than an icon.
        let icon = if pins::is_web(&to) { rect(b.min.x + 13.0, b.min.y + 50.0, 86.0, 65.0) } else { rect(b.min.x + 22.0, b.min.y + 52.0, 64.0, 64.0) };
        self.favorite_icon(&mut ui, &to, icon);

        let x = b.min.x + 108.0;
        let mut enter = false;
        for (n, label) in ["Name:", "Where:"].into_iter().enumerate() {
            let y = b.min.y + 58.0 + 30.0 * n as f32;
            look::line(&mut ui, label, 11.2, Weight::Medium, Color::WHITE, x, y);
            if n == 1 && e.new.to.starts_with(FIND) {
                look::line(&mut ui, "this search", 11.2, Weight::Regular, INK, x + 56.0, y);
                continue;
            }
            let r = self.field(&mut ui, x + 50.0, y - 9.0, 250.0);
            let (name, text, hint) = if n == 0 { ("favorite", &mut e.new.name, "") } else { ("favorite address", &mut e.new.to, "a website, or a folder or file") };
            // On this dark ground, the seams of the field would be seen.
            ui.painter().fill(rect(r.min.x + 2.0, y - 7.0, 234.0, 14.0), 0.0, Color::WHITE);
            let len = if n == 0 { text.len() } else { 0 };
            enter |= self.edit(&mut ui, name, text, hint, r, 10.8, len).0;
        }
        let y = b.min.y + 118.0;
        let r = rect(x + 50.0, y - 10.0, 200.0, 20.0);
        let label = "Show it on the bar at the top";
        let res = look::press(&mut ui, id.with("bar"), &format!("{label}: {}", if e.new.bar { "yes" } else { "no" }), r);
        if res.clicked {
            e.new.bar = !e.new.bar;
        }
        let tick = rect(r.min.x + 3.0, y - 6.0, 12.0, 12.0);
        let mut p = ui.painter();
        p.fill(tick, 2.0, Color::white(if res.hovered { 1.0 } else { 0.88 }));
        if e.new.bar {
            p.fill(tick.shrink(3.0), 1.0, Color::hex(0x1E5FBF));
        }
        drop(p);
        ui.focus_ring(res.id, r, 3.0);
        look::line(&mut ui, label, 11.2, Weight::Regular, Color::WHITE, tick.max.x + 8.0, y);
        if let Some(why) = e.error {
            look::line(&mut ui, why, 10.8, Weight::Medium, Color::hex(0xFFE08A), x, b.min.y + 145.0);
        }

        let (mut ok, mut cancel) = (enter, open && ui.ctx.input.take_key(Key::Escape));
        for (n, label) in ["OK", "Cancel"].into_iter().enumerate() {
            let r = rect(b.max.x - 224.0 + 108.0 * n as f32, b.max.y - 36.0, 100.0, 24.0);
            let res = look::press(&mut ui, id.with(label), label, r);
            let (top, bottom, ink) = if n == 0 { (0xD9F1FF, 0x4DB1F5, Color::hex(0x0B3A7A)) } else { (0x3E74CE, 0x1F4BA6, Color::WHITE) };
            let mut p = ui.painter();
            p.gradient(r, 2.0, Color::hex(top), Color::hex(bottom), down);
            p.fill(r, 2.0, if res.held { Color::black(0.12) } else { Color::white(0.18 * res.hovered as u8 as f32) });
            p.stroke(r.shrink(0.5), 2.0, 1.0, Color::hex(0x0B3C96));
            drop(p);
            let l = ui.layout_text(label, &TextStyle::new(11.6).weight(Weight::Bold));
            ui.painter().text(vec2((r.center().x - l.size.x / 2.0).round(), (r.center().y - l.size.y / 2.0).round()), &l, ink);
            ui.focus_ring(res.id, r, 3.0);
            *(if n == 0 { &mut ok } else { &mut cancel }) |= res.clicked;
        }
        // It is still drawn while it goes.
        self.favs.left = Some(e.clone());
        if !open {
            return;
        }
        if cancel {
            self.read_favorites();
            ctx.request_repaint();
            return ctx.set_focus(None);
        }
        self.favs.edits = Some(e);
        if ok {
            self.keep_favorite();
            ctx.request_repaint();
            if self.favs.edits.is_none() {
                ctx.set_focus(None);
            }
        }
    }
}
