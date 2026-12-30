//! What the user wrote about their pictures, and their albums. It is kept in a file of our own, so the pictures stay as
//! they are. An album is only a list: its pictures stay where they are too.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::pins;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub keywords: Vec<String>,
    pub comment: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Album {
    pub name: String,
    pub files: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub notes: BTreeMap<PathBuf, Note>,
    pub albums: Vec<Album>,
    /// Lines that this version doesn't know.
    other: Vec<String>,
}

/// The words between the commas, each of them once.
pub fn words(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for w in text.split([',', ';', '|']).map(|w| w.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|w| !w.is_empty()) {
        if !all.iter().any(|a| a.to_lowercase() == w.to_lowercase()) {
            all.push(w);
        }
    }
    all
}

impl Book {
    pub fn parse(text: &str) -> Book {
        let mut b = Book::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (key, value) = line.split_once(" = ").unwrap_or((line, ""));
            match (key, b.albums.last_mut()) {
                ("picture", _) => {
                    // No path has this sign.
                    let mut parts = value.splitn(3, " | ");
                    let path = parts.next().unwrap_or_default().into();
                    let keywords = words(parts.next().unwrap_or_default());
                    let comment = parts.next().unwrap_or_default();
                    let mut plain = String::new();
                    let mut signs = comment.chars();
                    while let Some(c) = signs.next() {
                        plain.push(if c != '\\' { c } else if signs.next() == Some('n') { '\n' } else { '\\' });
                    }
                    b.notes.insert(path, Note { keywords, comment: plain });
                }
                ("album", _) => b.albums.push(Album { name: value.into(), files: Vec::new() }),
                ("in", Some(a)) => a.files.push(value.into()),
                _ => b.other.push(line.into()),
            }
        }
        b
    }

    pub fn write(&self) -> String {
        let mut to = String::new();
        self.other.iter().for_each(|l| to += &format!("{l}\n"));
        for (path, n) in &self.notes {
            let comment = n.comment.replace('\r', "").replace('\\', "\\\\").replace('\n', "\\n");
            to += &format!("picture = {} | {} | {comment}\n", path.display(), n.keywords.join(", "));
        }
        for a in &self.albums {
            to += &format!("album = {}\n", a.name);
            a.files.iter().for_each(|f| to += &format!("in = {}\n", f.display()));
        }
        to
    }

    /// What is known about a picture. Without any words, it is forgotten.
    pub fn set(&mut self, path: &Path, note: Note) {
        if note == Note::default() {
            self.notes.remove(path);
        } else {
            self.notes.insert(path.into(), note);
        }
    }

    pub fn has(&self, path: &Path, keyword: &str) -> bool {
        self.notes.get(path).is_some_and(|n| n.keywords.iter().any(|k| k.to_lowercase() == keyword.to_lowercase()))
    }

    /// Gives this keyword to a picture, or takes it off.
    pub fn mark(&mut self, path: &Path, keyword: &str, on: bool) {
        let mut note = self.notes.get(path).cloned().unwrap_or_default();
        note.keywords.retain(|k| k.to_lowercase() != keyword.to_lowercase());
        if on {
            note.keywords.push(keyword.into());
        }
        self.set(path, note);
    }

    /// All keywords, those of the most pictures first.
    pub fn keywords(&self) -> Vec<String> {
        let mut found: BTreeMap<String, (usize, &String)> = BTreeMap::new();
        for k in self.notes.values().flat_map(|n| &n.keywords) {
            found.entry(k.to_lowercase()).or_insert((0, k)).0 += 1;
        }
        let mut all: Vec<_> = found.into_values().collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.0));
        all.into_iter().map(|a| a.1.clone()).collect()
    }

    pub fn album(&self, name: &str) -> Option<&Album> {
        self.albums.iter().find(|a| a.name.to_lowercase() == name.to_lowercase())
    }

    /// Puts an album in the place of `old`, or adds it. Without `new`, `old` is taken away.
    pub fn set_album(&mut self, old: Option<&str>, new: Option<Album>) {
        let at = old.and_then(|o| self.albums.iter().position(|a| a.name == o));
        match (at, new) {
            (Some(i), Some(n)) => self.albums[i] = n,
            (Some(i), None) => _ = self.albums.remove(i),
            (None, n) => self.albums.extend(n),
        }
        self.albums.sort_by(|a, b| crate::shelf::natural(&a.name, &b.name));
    }

    /// Follows files and folders to where they went. Returns whether anything here was about them.
    pub fn moved(&mut self, moves: &[(PathBuf, PathBuf)]) -> bool {
        // Windows doesn't care about large and small letters.
        let now = |p: &Path| {
            let mut to = p.to_path_buf();
            for (from, now) in moves {
                let steps = from.components().count();
                let same = to.components().count() >= steps && to.components().zip(from.components()).all(|(a, b)| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
                if same {
                    let rest: PathBuf = to.components().skip(steps).collect();
                    to = if rest.as_os_str().is_empty() { now.clone() } else { now.join(rest) };
                }
            }
            to
        };
        let before = self.clone();
        self.notes = std::mem::take(&mut self.notes).into_iter().map(|(p, n)| (now(&p), n)).collect();
        self.albums.iter_mut().flat_map(|a| &mut a.files).for_each(|f| *f = now(f));
        *self != before
    }

    /// The files of an album, for a quick look.
    pub fn inside(&self, name: &str) -> BTreeSet<&PathBuf> {
        self.album(name).map_or(BTreeSet::new(), |a| a.files.iter().collect())
    }
}

fn file() -> PathBuf {
    pins::file().with_file_name("pictures.txt")
}

/// The book, or `None` if the file can't be read, so that it is never replaced by less.
pub fn load() -> Option<Book> {
    match std::fs::read_to_string(file()) {
        Ok(s) => Some(Book::parse(&s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Book::default()),
        Err(_) => None,
    }
}

/// Changes the file with `f`, and returns what it says then.
pub fn edit(f: impl FnOnce(&mut Book)) -> std::io::Result<Book> {
    let mut book = load().ok_or(std::io::ErrorKind::InvalidData)?;
    let before = book.clone();
    f(&mut book);
    if book != before {
        pins::keep(&file(), &book.write())?;
    }
    Ok(book)
}

/// Tells the book where files went.
pub fn follow(moves: &[(PathBuf, PathBuf)]) {
    if moves.is_empty() || !file().exists() {
        return;
    }
    if let Err(e) = edit(|b| _ = b.moved(moves)) {
        eprintln!("can't keep what is known about pictures: {e}");
    }
}
