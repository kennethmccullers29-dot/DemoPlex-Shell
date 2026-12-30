//! The programs, people and folders that the user pinned, kept in a text file that can also be edited by hand.

use std::path::{Path, PathBuf};

use crate::shelf;

const HEAD: &str = "\
# What LongDays shows. Save this file to see a change.
# app = name in Start | what it is
# person = name | mail address or link | phone | job | birthday | file with a picture | link for a chat
# folder = path
# favorite = name | folder, file, website or page of the file window
# bar = the same, for one that is also at the top of the file window
# city = name | time zone, as Windows calls it
# news = address of a news feed (RSS)
# labels = beside or below the icons at the top of the file window
# hide = tile of the sidebar, or bar Home and so on for a button at the top of the file window
# order = tiles from top to bottom, with commas
";

/// Someone in the contacts. What isn't known is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub name: String,
    pub mail: String,
    pub phone: String,
    pub job: String,
    pub birthday: String,
    pub picture: String,
    /// For a chat, or a page.
    pub link: String,
}

impl Person {
    fn parse(value: &str) -> Option<Person> {
        let mut parts = value.split('|').map(|p| p.trim().to_string());
        let mut next = || parts.next().unwrap_or_default();
        let (name, to) = (next(), next());
        let mut p = Person { name, phone: next(), job: next(), birthday: next(), picture: next(), link: next(), mail: String::new() };
        let mail = to.contains('@') && !to.contains([':', '/']);
        if mail || !p.link.is_empty() { p.mail = to } else { p.link = to }
        (value.contains('|') && !p.name.is_empty()).then_some(p)
    }

    fn write(&self) -> String {
        let (to, link) = if self.mail.is_empty() { (&self.link, "") } else { (&self.mail, &self.link[..]) };
        // These signs would begin another part, or another line.
        let parts = [&self.name, to, &self.phone, &self.job, &self.birthday, &self.picture, link].map(|p| p.replace('|', "/").replace(['\r', '\n'], " "));
        let all = parts.join(" | ");
        let short = all.trim_end_matches([' ', '|']);
        if short.contains('|') { short.into() } else { format!("{short} |") }
    }

    /// What to open for a chat.
    pub fn chat(&self) -> Option<String> {
        let l = &self.link;
        (!l.is_empty()).then(|| if l.contains(':') { l.clone() } else { format!("https://{l}") })
    }

    pub fn call(&self) -> Option<String> {
        let digits: String = self.phone.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
        (!digits.is_empty()).then(|| format!("tel:{digits}"))
    }

    /// "Ann" of "Ann Example".
    pub fn first(&self) -> &str {
        self.name.split_whitespace().next().unwrap_or_default()
    }

    /// How many days are left until the birthday, seen from this time.
    pub fn days_left(&self, now: u64) -> Option<u64> {
        let words: Vec<String> = self.birthday.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
        let numbers: Vec<u16> = words.iter().filter_map(|w| w.trim_end_matches(char::is_alphabetic).parse().ok()).collect();
        let named = (1..=12).find(|m| words.iter().any(|w| w.len() > 2 && shelf::month(*m).to_lowercase().starts_with(w.as_str())));
        let (m, d) = match (named, &numbers[..]) {
            (Some(m), n) => (m, *n.iter().find(|n| **n < 32)?),
            (None, [year, m, d]) if *year > 31 => (*m, *d),
            (None, [d, m, ..]) if self.birthday.contains('.') => (*m, *d),
            (None, [m, d, ..]) => (*m, *d),
            _ => return None,
        };
        (0..366).find(|n| {
            let t = shelf::date(now + n * shelf::DAY);
            (t.wMonth, t.wDay) == (m, d)
        })
    }

    /// "Ann's birthday is tomorrow", if it is soon.
    pub fn birthday_soon(&self) -> Option<String> {
        let when = match self.days_left(shelf::now())? {
            0 => "today!".into(),
            1 => "tomorrow".into(),
            n @ 2..=14 => format!("in {n} days"),
            _ => return None,
        };
        Some(format!("{}\u{2019}s birthday is {when}", self.first()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Person(Person),
    Folder(PathBuf),
    Favorite(Favorite),
    /// Whether the labels at the top of the file window are below the icons.
    Below(bool),
    App { name: String, note: String },
    /// The city of the sidebar, and its time zone.
    City(String, String),
    /// Address of the news feed.
    News(String),
    /// Name of a tile that the sidebar leaves out.
    Hide(String),
    /// Names of the tiles from top to bottom, with commas.
    Order(String),
    /// A program without balloons: what Windows calls it, and its name.
    Quiet(String, String),
    /// Anything else, which is kept as it is.
    Other(String),
}

/// The programs in the user's design of Start, until some are pinned.
const APPS: [(&str, &str); 11] = [
    ("Discord", "Communication"),
    ("Google Drive", "Cloud Storage"),
    ("Figma", "Design"),
    ("Google Chrome", "Web Browser"),
    ("VLC Media Player", "Media Player"),
    ("Adobe Photoshop", "Picture Editor"),
    ("Audacity", "Sound Editor"),
    ("Notepad", "Text Editor"),
    ("WhatsApp", "Communication"),
    ("Web Explorer", "Web Browser"),
    ("MSN Explorer", "Internet Service"),
];

/// A place in the file window, a file or a website.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Favorite {
    pub name: String,
    pub to: String,
    /// It is also at the top of the file window.
    pub bar: bool,
}

impl Favorite {
    pub fn is(&self, to: &str) -> bool {
        self.to.to_lowercase() == to.to_lowercase()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins(pub Vec<Line>);

impl Pins {
    pub fn parse(text: &str) -> Self {
        let line = |l: &str| {
            let (key, value) = l.split_once('=')?;
            let value = value.trim();
            match key.trim().to_lowercase().as_str() {
                "person" => Person::parse(value).map(Line::Person),
                "app" => {
                    let (name, note) = value.split_once('|').unwrap_or((value, ""));
                    (!name.trim().is_empty()).then(|| Line::App { name: name.trim().into(), note: note.trim().into() })
                }
                "news" if is_web(value) => Some(Line::News(value.into())),
                "city" => {
                    let (name, zone) = value.split_once('|').unwrap_or((value, ""));
                    (!name.trim().is_empty()).then(|| Line::City(name.trim().into(), zone.trim().into()))
                }
                "hide" if !value.is_empty() => Some(Line::Hide(value.into())),
                "order" => Some(Line::Order(value.into())),
                "quiet" => {
                    let (id, name) = value.split_once('|').unwrap_or((value, value));
                    (!id.trim().is_empty()).then(|| Line::Quiet(id.trim().into(), name.trim().into()))
                }
                "labels" => match value.to_lowercase().as_str() {
                    "below" => Some(Line::Below(true)),
                    "beside" => Some(Line::Below(false)),
                    _ => None,
                },
                "favorite" | "bar" => {
                    let (name, to) = value.split_once('|').map(|(n, t)| (n.trim(), t.trim()))?;
                    let bar = key.trim().eq_ignore_ascii_case("bar");
                    (!name.is_empty() && !to.is_empty()).then(|| Line::Favorite(Favorite { name: name.into(), to: to.into(), bar }))
                }
                "folder" if !value.is_empty() => Some(Line::Folder(value.into())),
                _ => None,
            }
        };
        Self(text.lines().map(|l| line(l).unwrap_or_else(|| Line::Other(l.into()))).collect())
    }

    /// Name and kind of each pinned program.
    pub fn apps(&self) -> Vec<(String, String)> {
        let own: Vec<_> = self.0.iter().filter_map(|l| if let Line::App { name, note } = l { Some((name.clone(), note.clone())) } else { None }).collect();
        if own.is_empty() { APPS.map(|(n, k)| (n.into(), k.into())).into() } else { own }
    }

    pub fn people(&self) -> impl Iterator<Item = &Person> {
        self.0.iter().filter_map(|l| if let Line::Person(p) = l { Some(p) } else { None })
    }

    /// Puts someone in the place of `old`, or at the end. Without `new`, `old` is taken off.
    pub fn change_person(&mut self, old: Option<&Person>, new: Option<Person>) {
        let at = self.0.iter().position(|l| matches!(l, Line::Person(p) if Some(p) == old));
        match (at, new) {
            (Some(i), Some(p)) => self.0[i] = Line::Person(p),
            (Some(i), None) => _ = self.0.remove(i),
            (None, Some(p)) => self.0.push(Line::Person(p)),
            (None, None) => {}
        }
    }

    pub fn below(&self) -> bool {
        self.0.iter().any(|l| *l == Line::Below(true))
    }

    pub fn set_below(&mut self, below: bool) {
        self.0.retain(|l| !matches!(l, Line::Below(_)));
        self.0.push(Line::Below(below));
    }

    /// The favorites, and the pinned folders that aren't among them.
    pub fn favorites(&self) -> Vec<Favorite> {
        let mut all: Vec<Favorite> = self.0.iter().filter_map(|l| if let Line::Favorite(f) = l { Some(f.clone()) } else { None }).collect();
        for l in &self.0 {
            if let Line::Folder(p) = l {
                let to = p.to_string_lossy().into_owned();
                if !all.iter().any(|f| f.is(&to)) {
                    all.push(Favorite { name: p.file_name().map_or(to.clone(), |n| n.to_string_lossy().into_owned()), to, bar: false });
                }
            }
        }
        all
    }

    /// Adds a favorite, or changes the one that led to `old` or already leads to the same.
    pub fn set_favorite(&mut self, old: Option<&str>, new: Favorite) {
        let same = |l: &Line| matches!(l, Line::Favorite(f) if f.is(&new.to) || old.is_some_and(|o| f.is(o)));
        let at = self.0.iter().position(same).unwrap_or(self.0.len());
        self.0.retain(|l| !same(l));
        // A pinned folder is also in the sidebar, and goes from there if this now leads elsewhere.
        if let Some(o) = old.filter(|o| !new.is(o)) {
            self.0.retain(|l| !matches!(l, Line::Folder(p) if p.to_string_lossy().to_lowercase() == o.to_lowercase()));
        }
        self.0.insert(at.min(self.0.len()), Line::Favorite(new));
    }

    pub fn drop_favorite(&mut self, to: &str) {
        self.0.retain(|l| match l {
            Line::Favorite(f) => !f.is(to),
            Line::Folder(p) => p.to_string_lossy().to_lowercase() != to.to_lowercase(),
            _ => true,
        });
    }

    pub fn hides(&self, tile: &str) -> bool {
        self.0.iter().any(|l| matches!(l, Line::Hide(h) if h.eq_ignore_ascii_case(tile)))
    }

    pub fn toggle_tile(&mut self, tile: &str) {
        if self.hides(tile) {
            self.0.retain(|l| !matches!(l, Line::Hide(h) if h.eq_ignore_ascii_case(tile)));
        } else {
            self.0.push(Line::Hide(tile.into()));
        }
    }

    /// The programs without balloons.
    pub fn quiet(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().filter_map(|l| if let Line::Quiet(id, name) = l { Some((&id[..], &name[..])) } else { None })
    }

    pub fn is_quiet(&self, id: &str) -> bool {
        self.quiet().any(|q| q.0.eq_ignore_ascii_case(id))
    }

    /// With a name, the program gets no more balloons, and without one it gets them again.
    pub fn set_quiet(&mut self, id: &str, name: Option<&str>) {
        self.0.retain(|l| !matches!(l, Line::Quiet(q, _) if q.eq_ignore_ascii_case(id)));
        self.0.extend(name.map(|n| Line::Quiet(id.into(), n.replace(['|', '\r', '\n'], " "))));
    }

    /// The names of the tiles that the user has put in order.
    pub fn order(&self) -> Vec<&str> {
        self.0.iter().filter_map(|l| if let Line::Order(o) = l { Some(o) } else { None }).flat_map(|o| o.split(',')).map(str::trim).collect()
    }

    pub fn set_order(&mut self, tiles: &[&str]) {
        self.0.retain(|l| !matches!(l, Line::Order(_)));
        self.0.push(Line::Order(tiles.join(", ")));
    }

    /// The city and its time zone. At first it is the one of the demo.
    pub fn city(&self) -> (String, String) {
        let own = self.0.iter().find_map(|l| if let Line::City(c, z) = l { Some((c.clone(), z.clone())) } else { None });
        own.unwrap_or_else(|| ("Seattle".into(), "Pacific Standard Time".into()))
    }

    pub fn set_city(&mut self, name: &str, zone: &str) {
        self.0.retain(|l| !matches!(l, Line::City(..)));
        self.0.push(Line::City(name.into(), zone.into()));
    }

    pub fn feed(&self) -> &str {
        self.0.iter().find_map(|l| if let Line::News(s) = l { Some(s.as_str()) } else { None }).unwrap_or("https://feeds.npr.org/1001/rss.xml")
    }

    /// Pins a program, or takes it off again.
    pub fn toggle_app(&mut self, app: &str) {
        let mut apps = self.apps();
        let before = apps.len();
        apps.retain(|a| !crate::apps::is_called(app, &a.0));
        if apps.len() == before {
            apps.push((app.into(), String::new()));
        }
        self.0.retain(|l| !matches!(l, Line::App { .. }));
        self.0.extend(apps.into_iter().map(|(name, note)| Line::App { name, note }));
    }

    pub fn write(&self) -> String {
        self.0
            .iter()
            .map(|l| match l {
                Line::Person(p) => format!("person = {}\n", p.write()),
                Line::Folder(p) => format!("folder = {}\n", p.display()),
                Line::Below(b) => format!("labels = {}\n", if *b { "below" } else { "beside" }),
                Line::Favorite(f) => {
                    let [name, to] = [&f.name, &f.to].map(|s| s.replace(['\r', '\n'], " "));
                    format!("{} = {} | {to}\n", if f.bar { "bar" } else { "favorite" }, name.replace('|', "/"))
                }
                Line::App { name, note } if note.is_empty() => format!("app = {name}\n"),
                Line::App { name, note } => format!("app = {name} | {note}\n"),
                Line::City(name, zone) => format!("city = {name} | {zone}\n"),
                Line::News(s) => format!("news = {s}\n"),
                Line::Hide(s) => format!("hide = {s}\n"),
                Line::Order(s) => format!("order = {s}\n"),
                Line::Quiet(id, name) => format!("quiet = {id} | {name}\n"),
                Line::Other(s) => format!("{s}\n"),
            })
            .collect()
    }
}

pub fn file() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(shelf::NAME).join("pins.txt")
}

/// Copies the settings from the time when this program had another name. The old ones stay where they are.
pub fn move_in(new: &Path) -> std::io::Result<()> {
    let (old, part) = (new.with_file_name(shelf::OLD_NAME), new.with_file_name("LongDays.part"));
    if new.exists() || !old.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(&part)?;
    for f in std::fs::read_dir(old)? {
        let f = f?;
        if f.file_type()?.is_file() {
            std::fs::copy(f.path(), part.join(f.file_name()))?;
        }
    }
    // The new folder is there with all of them, or not at all.
    std::fs::rename(part, new)
}

/// What the note in the sidebar says.
pub fn note_file() -> PathBuf {
    file().with_file_name("note.txt")
}

/// An address for the browser. Anything else could start a program.
pub fn is_web(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

/// The pins, or `None` if the file can't be read, so that it is never replaced by less.
pub fn load() -> Option<Pins> {
    match std::fs::read_to_string(file()) {
        Ok(s) => Some(Pins::parse(&s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Pins::parse(HEAD)),
        Err(_) => None,
    }
}

/// Changes the file with `f`.
pub fn edit(f: impl FnOnce(&mut Pins)) -> std::io::Result<()> {
    let mut pins = load().ok_or(std::io::ErrorKind::InvalidData)?;
    f(&mut pins);
    keep(&file(), &pins.write())
}

/// Writes a file of ours, whole or not at all.
pub fn keep(file: &Path, text: &str) -> std::io::Result<()> {
    // The tests must never change what the user has.
    #[cfg(test)]
    assert!(file.starts_with(std::env::temp_dir()), "a test wrote to {}", file.display());
    std::fs::create_dir_all(file.parent().unwrap())?;
    let new = file.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, file)
}
