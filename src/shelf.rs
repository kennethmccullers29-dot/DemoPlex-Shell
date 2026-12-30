//! The files that the file window shows: reading folders, and filtering, sorting and grouping what is in them.

use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::notes::Book;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::HSTRING;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Folder,
    Document,
    Spreadsheet,
    Presentation,
    Picture,
    Music,
    Video,
    Program,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 9] =
        [Kind::Folder, Kind::Document, Kind::Spreadsheet, Kind::Presentation, Kind::Picture, Kind::Music, Kind::Video, Kind::Program, Kind::Other];

    pub fn of(name: &str) -> Kind {
        let ending = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
        match ending.as_str() {
            "doc" | "docx" | "docm" | "odt" | "rtf" | "txt" | "md" | "pdf" | "pages" | "log" | "wps" | "tex" | "epub" => Kind::Document,
            "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" | "csv" | "tsv" => Kind::Spreadsheet,
            "ppt" | "pptx" | "pptm" | "pps" | "ppsx" | "odp" | "key" => Kind::Presentation,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "heif" | "avif" | "tif" | "tiff" | "svg" | "ico" | "raw" | "dng" | "cr2" | "nef" | "psd" => Kind::Picture,
            "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "mid" | "aiff" => Kind::Music,
            "mp4" | "mov" | "mkv" | "avi" | "webm" | "wmv" | "m4v" | "mpg" | "mpeg" | "3gp" => Kind::Video,
            "exe" | "msi" | "bat" | "cmd" | "ps1" | "lnk" | "appref-ms" | "msix" | "com" => Kind::Program,
            _ => Kind::Other,
        }
    }

    /// The word for `n` of these.
    pub fn word(self, n: usize) -> &'static str {
        let (one, more) = match self {
            Kind::Folder => ("folder", "folders"),
            Kind::Document => ("document", "documents"),
            Kind::Spreadsheet => ("spreadsheet", "spreadsheets"),
            Kind::Presentation => ("presentation", "presentations"),
            Kind::Picture => ("picture", "pictures"),
            Kind::Music => ("song", "songs"),
            Kind::Video => ("video", "videos"),
            Kind::Program => ("program", "programs"),
            Kind::Other => ("other file", "other files"),
        };
        if n == 1 { one } else { more }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Local time of the last change, in the 100 nanoseconds of Windows.
    pub changed: u64,
    /// When a photo or video was taken, in local time. The same as `changed` if that is not known.
    pub taken: u64,
}

/// The name of this program in the settings and logins of the user, and what it was called until December 2026.
pub const NAME: &str = "LongDays";
pub const OLD_NAME: &str = "Longhorn Days";

pub const DAY: u64 = 864_000_000_000;

/// The local time, with the summer time of that day and not of today.
pub fn local(utc: u64) -> u64 {
    let mut to = SYSTEMTIME::default();
    // SAFETY: both live until the call returns.
    match unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &date(utc), &mut to) } {
        Ok(()) => number(&to),
        Err(_) => utc,
    }
}

fn number(t: &SYSTEMTIME) -> u64 {
    let mut to = FILETIME::default();
    // SAFETY: both live until the call returns.
    let _ = unsafe { SystemTimeToFileTime(t, &mut to) };
    (to.dwHighDateTime as u64) << 32 | to.dwLowDateTime as u64
}

pub fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    from_unix(since.as_secs())
}

/// Local time from the seconds since 1970.
pub fn from_unix(seconds: u64) -> u64 {
    local(seconds * 10_000_000 + 116_444_736_000_000_000)
}

pub fn date(time: u64) -> SYSTEMTIME {
    let (from, mut to) = (FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 }, SYSTEMTIME::default());
    // SAFETY: both live until the call returns.
    let _ = unsafe { FileTimeToSystemTime(&from, &mut to) };
    to
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEK: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The number of this day, as in `time / DAY`.
pub fn day(year: u16, month: u16, day: u16) -> u64 {
    number(&SYSTEMTIME { wYear: year, wMonth: month, wDay: day, ..Default::default() }) / DAY
}

pub fn month(m: u16) -> &'static str {
    MONTHS[(m.clamp(1, 12) - 1) as usize]
}

/// The month this many months later, or earlier.
pub fn later((year, month): (u16, u16), by: i32) -> (u16, u16) {
    let n = year as i32 * 12 + month as i32 - 1 + by;
    ((n / 12) as u16, (n % 12 + 1) as u16)
}

/// "May 1, 2026 Friday"
pub fn long(day: u64) -> String {
    let d = date(day * DAY);
    format!("{} {}, {} {}", month(d.wMonth), d.wDay, d.wYear, WEEK[d.wDayOfWeek as usize % 7])
}

/// The local time of the last change.
pub fn changed(meta: &std::fs::Metadata) -> u64 {
    local(meta.last_write_time())
}

impl Entry {
    /// A single file, or `None` if it isn't there.
    pub fn read(path: &Path) -> Option<Entry> {
        let meta = path.metadata().ok()?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        let changed = changed(&meta);
        Some(Entry { path: path.into(), kind: Kind::of(&name), name, size: meta.len(), changed, taken: changed })
    }

    fn from(e: &std::fs::DirEntry) -> Option<(Entry, bool)> {
        let (kind, meta) = (e.file_type().ok()?, e.metadata().ok()?);
        // shortcut: hidden files are never shown, until someone wants a setting for them.
        if meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 {
            return None;
        }
        let path = e.path();
        // A link to a folder is shown as one, but a search doesn't follow it, for it may lead in circles.
        let folder = if kind.is_symlink() { path.is_dir() } else { meta.is_dir() };
        let name = e.file_name().to_string_lossy().into_owned();
        let what = if folder { Kind::Folder } else { Kind::of(&name) };
        let follow = folder && !kind.is_symlink();
        let changed = changed(&meta);
        Some((Entry { path, name, kind: what, size: if folder { 0 } else { meta.len() }, changed, taken: changed }, follow))
    }
}

pub fn read(folder: &Path) -> std::io::Result<Vec<Entry>> {
    Ok(std::fs::read_dir(folder)?.flatten().filter_map(|e| Entry::from(&e).map(|e| e.0)).collect())
}

/// Most files that a search shows.
pub const MOST: usize = 5000;

/// Finds files that fit in these folders and all folders in them. `more` gets them in parts, and returns `false` to
/// stop.
pub fn search(roots: Vec<PathBuf>, fits: impl Fn(&Entry) -> bool, most: usize, mut more: impl FnMut(Vec<Entry>) -> bool) {
    let mut left: std::collections::VecDeque<PathBuf> = roots.into();
    let (mut found, mut count, mut sent) = (Vec::new(), 0, std::time::Instant::now());
    while let Some(folder) = left.pop_front() {
        // Folders that can't be read are left out, as everywhere in Windows.
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Some((entry, follow)) = Entry::from(&e) else { continue };
            if follow {
                left.push_back(entry.path.clone());
            }
            if fits(&entry) {
                found.push(entry);
                count += 1;
                if count == most {
                    more(found);
                    return;
                }
            }
        }
        if sent.elapsed().as_millis() > 250 {
            if !more(std::mem::take(&mut found)) {
                return;
            }
            sent = std::time::Instant::now();
        }
    }
    more(found);
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum When {
    #[default]
    Any,
    /// This many days up to and with today.
    Days(u64),
    Year(u16),
    /// By when it was taken: the year and the month, or the number of the day.
    Month(u16, u16),
    Day(u64),
}

impl When {
    pub fn word(self) -> String {
        match self {
            When::Any => "any date".into(),
            When::Days(1) => "today".into(),
            When::Days(n) => format!("last {n} days"),
            When::Year(y) => y.to_string(),
            When::Month(y, m) => format!("{} {y}", month(m)),
            When::Day(d) => long(d),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Filter {
    pub kind: Option<Kind>,
    /// First letters, from and to.
    pub letters: Option<(char, char)>,
    pub when: When,
    /// Words that are all in the name.
    pub text: String,
    /// A word that the user gave to the picture.
    pub keyword: String,
}

fn first(name: &str) -> char {
    name.chars().next().unwrap_or(' ').to_uppercase().next().unwrap_or(' ')
}

/// Whether all of these words are in the name.
fn has(name: &str, words: &str) -> bool {
    let name = name.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| name.contains(w))
}

impl Filter {
    pub fn fits(&self, e: &Entry, now: u64) -> bool {
        self.kind.is_none_or(|k| k == e.kind)
            && self.letters.is_none_or(|(a, z)| (a..=z).contains(&first(&e.name)))
            && match self.when {
                When::Any => true,
                When::Days(n) => e.changed / DAY + n > now / DAY,
                When::Year(y) => date(e.changed).wYear == y,
                When::Month(y, m) => (day(y, m, 1)..{
                    let (y, m) = later((y, m), 1);
                    day(y, m, 1)
                })
                    .contains(&(e.taken / DAY)),
                When::Day(d) => e.taken / DAY == d,
            }
            && has(&e.name, &self.text)
    }

    /// What is looked for, as a title.
    pub fn title(&self) -> String {
        let what = self.kind.map_or("files", |k| k.word(2));
        let letters = self.letters.map_or(String::new(), |(a, z)| format!(" from {a} to {z}"));
        let when = match self.when {
            When::Any => String::new(),
            When::Year(y) => format!(" of {y}"),
            w => format!(" of {}", w.word()),
        };
        let text = if self.text.trim().is_empty() { String::new() } else { format!(" with \u{201c}{}\u{201d}", self.text.trim()) };
        format!("{what}{letters}{when}{text}")
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    None,
    Name,
    Kind,
    Date,
    Size,
    /// The first folder in my Documents, which stands for a project.
    Folder,
}

impl By {
    pub const ALL: [By; 5] = [By::None, By::Name, By::Kind, By::Date, By::Size];

    pub fn word(self) -> &'static str {
        match self {
            By::None => "none",
            By::Name => "name",
            By::Kind => "type",
            By::Date => "date",
            By::Size => "size",
            By::Folder => "project",
        }
    }
}

pub fn natural(a: &str, b: &str) -> Ordering {
    // SAFETY: the texts live until the call returns.
    unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}

#[derive(PartialEq, Debug)]
pub struct Group {
    /// The words after the number: "documents", "from today".
    pub what: String,
    /// Numbers of the files.
    pub files: Vec<usize>,
}

/// The files that fit, in groups. Newest and largest come first, the rest as in the alphabet, and folders before files.
pub fn groups(all: &[Entry], filter: &Filter, group: By, sort: By, now: u64) -> Vec<Group> {
    let mut files: Vec<usize> = (0..all.len()).filter(|i| filter.fits(&all[*i], now)).collect();
    files.sort_by(|a, b| {
        let (a, b) = (&all[*a], &all[*b]);
        let folders = (a.kind != Kind::Folder).cmp(&(b.kind != Kind::Folder));
        let by = match sort {
            By::Date => b.changed.cmp(&a.changed),
            By::Size => b.size.cmp(&a.size),
            By::Kind => {
                let ending = |e: &Entry| e.path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
                a.kind.cmp(&b.kind).then_with(|| ending(a).cmp(&ending(b)))
            }
            By::None | By::Name | By::Folder => Ordering::Equal,
        };
        folders.then(by).then_with(|| natural(&a.name, &b.name))
    });
    let today = now / DAY;
    let this = date(now);
    // The order of the group, and its words for one and for more.
    let of = |e: &Entry| -> (u64, String) {
        match group {
            By::None | By::Folder => (0, "item".into()),
            By::Kind => (e.kind as u64, String::new()),
            By::Name => match first(&e.name) {
                c if c.is_alphabetic() => (c as u64, format!("with {c}")),
                _ => (0, "with a number or sign".into()),
            },
            By::Date => match (today.saturating_sub(e.changed / DAY), date(e.changed)) {
                (0, _) => (0, "from today".into()),
                (1, _) => (1, "from yesterday".into()),
                (2..=6, _) => (2, "from the last 7 days".into()),
                (_, d) if (d.wYear, d.wMonth) == (this.wYear, this.wMonth) => (3, "from earlier this month".into()),
                (_, d) if d.wYear == this.wYear => (4, "from earlier this year".into()),
                (_, d) => (70_000 - d.wYear as u64, format!("from {}", d.wYear)),
            },
            By::Size => match e.size {
                _ if e.kind == Kind::Folder => (0, "folder".into()),
                100_000_000.. => (1, "over 100 MB".into()),
                1_000_000.. => (2, "from 1 to 100 MB".into()),
                _ => (3, "under 1 MB".into()),
            },
        }
    };
    let mut found: std::collections::BTreeMap<u64, (String, Vec<usize>)> = Default::default();
    for i in files {
        let (order, what) = of(&all[i]);
        found.entry(order).or_insert((what, Vec::new())).1.push(i);
    }
    let named = |(what, files): (String, Vec<usize>)| {
        let n = files.len();
        let what = match what.as_str() {
            "" => all[files[0]].kind.word(n).into(),
            "item" | "folder" if n != 1 => what + "s",
            _ => what,
        };
        Group { what, files }
    };
    found.into_values().map(named).collect()
}

/// Documents by project: the first folder below `root` that they are in, and before those the ones that are in none.
/// Words are also looked for in the names of all folders below `root`.
pub fn projects(all: &[Entry], filter: &Filter, root: &Path, group: By, sort: By, now: u64) -> Vec<Group> {
    let below = |e: &Entry| e.path.strip_prefix(root).unwrap_or(&e.path).to_path_buf();
    let other = Filter { text: String::new(), ..filter.clone() };
    let mut groups = groups(all, &other, group, sort, now);
    for g in &mut groups {
        g.files.retain(|i| has(&below(&all[*i]).to_string_lossy(), &filter.text));
    }
    groups.retain(|g| !g.files.is_empty());
    if group != By::Folder {
        return groups;
    }
    let mut found: Vec<Group> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for i in groups.into_iter().flat_map(|g| g.files) {
        let path = below(&all[i]);
        let mut steps = path.components();
        let (first, more) = (steps.next(), steps.next().is_some());
        let name = first.filter(|_| more).map(|f| f.as_os_str().to_string_lossy().into_owned());
        let n = *at.entry(name.clone()).or_insert_with(|| {
            found.push(Group { what: name.unwrap_or_default(), files: Vec::new() });
            found.len() - 1
        });
        found[n].files.push(i);
    }
    found.sort_by(|a, b| b.what.is_empty().cmp(&a.what.is_empty()).then_with(|| natural(&a.what, &b.what)));
    if let Some(g) = found.first_mut().filter(|g| g.what.is_empty()) {
        g.what = "my Documents".into();
    }
    found
}

fn folder(e: &Entry) -> String {
    e.path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
}

/// The pictures that fit. Words are also looked for in the name of the folder and in what the user wrote.
pub fn pictures(all: &[Entry], filter: &Filter, book: &Book) -> Vec<usize> {
    let other = Filter { text: String::new(), ..filter.clone() };
    let fits = |e: &Entry| {
        let note = book.notes.get(&e.path);
        let said = note.map_or(String::new(), |n| format!("{} {}", n.keywords.join(" "), n.comment));
        other.fits(e, 0) && has(&format!("{} {} {said}", e.name, folder(e)), &filter.text) && (filter.keyword.is_empty() || book.has(&e.path, &filter.keyword))
    };
    (0..all.len()).filter(|i| fits(&all[*i])).collect()
}

/// Pictures and videos by the day they were taken and the folder they are in, or by the month. The newest group comes
/// first, but what happened first in it.
pub fn days(all: &[Entry], filter: &Filter, months: bool, sort: By, book: &Book) -> Vec<Group> {
    let mut files = pictures(all, filter, book);
    files.sort_by(|a, b| {
        let (a, b) = (&all[*a], &all[*b]);
        let by = match sort {
            By::Name => Ordering::Equal,
            By::Size => b.size.cmp(&a.size),
            _ => a.taken.cmp(&b.taken),
        };
        by.then_with(|| natural(&a.name, &b.name))
    });
    let mut found: std::collections::BTreeMap<(std::cmp::Reverse<u64>, String), Vec<usize>> = Default::default();
    for i in files {
        let day = all[i].taken / DAY;
        let key = if months { (day + 1 - date(day * DAY).wDay as u64, String::new()) } else { (day, folder(&all[i])) };
        found.entry((std::cmp::Reverse(key.0), key.1)).or_default().push(i);
    }
    let named = |((day, folder), files): ((std::cmp::Reverse<u64>, String), Vec<usize>)| {
        let d = date(day.0 * DAY);
        Group { what: if months { format!("{} {}", month(d.wMonth), d.wYear) } else { format!("{} | {folder}", long(day.0)) }, files }
    };
    found.into_iter().map(named).collect()
}

/// A size in words, with two or three digits.
pub fn size(bytes: u64) -> String {
    let (mut n, mut unit) = (bytes as f64, "bytes");
    for next in ["KB", "MB", "GB", "TB"] {
        if n < 1000.0 {
            break;
        }
        (n, unit) = (n / 1024.0, next);
    }
    if unit == "bytes" || n >= 10.0 { format!("{n:.0} {unit}") } else { format!("{n:.1} {unit}") }
}

/// The same path without steps such as "..".
pub fn plain(path: &Path) -> PathBuf {
    let mut to = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => _ = to.pop(),
            std::path::Component::CurDir => {}
            part => to.push(part),
        }
    }
    to
}

/// A folder and those it is in, outermost first.
pub fn steps(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = folder.ancestors().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).collect();
    all.reverse();
    all
}

/// A name for something new that is still free.
pub fn free_name(folder: &Path, name: &str, ending: &str) -> String {
    (1..).map(|n| if n == 1 { format!("{name}{ending}") } else { format!("{name} ({n}){ending}") }).find(|n: &String| !folder.join(n).exists()).unwrap()
}

/// Whether Windows allows this as the name of a file.
pub fn allowed(name: &str) -> bool {
    !name.trim().is_empty() && name != "." && name != ".." && !name.chars().any(|c| c < ' ' || "\\/:*?\"<>|".contains(c))
}
