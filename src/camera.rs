//! Pictures and videos on a camera, a phone or a memory card. They are only read there: nothing on it is ever changed or
//! deleted. COM must be running on the thread that calls these.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PWSTR, Result};

use crate::shelf::{self, Kind};
use crate::shell::{self, Sort};

/// Something with pictures on it. Phones have no path, but a name by which Windows finds them, which is used like one.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: String,
    pub at: PathBuf,
}

/// A picture on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub at: PathBuf,
    pub name: String,
    pub size: u64,
    /// When it was taken, in local time.
    pub taken: u64,
}

/// Pictures that follow each other with less time between them belong to the same event.
const PAUSE: u64 = shelf::DAY / 24 * 5;
/// How deep folders are looked through. Links that lead in circles end here too.
const DEEP: usize = 8;

/// Groups pictures into events by their time.
pub fn events(mut shots: Vec<Shot>) -> Vec<Vec<Shot>> {
    shots.sort_by(|a, b| a.taken.cmp(&b.taken).then_with(|| shelf::natural(&a.name, &b.name)));
    let mut all: Vec<Vec<Shot>> = Vec::new();
    for s in shots {
        match all.last_mut() {
            Some(e) if s.taken - e[e.len() - 1].taken < PAUSE => e.push(s),
            _ => all.push(vec![s]),
        }
    }
    all
}

/// A name for each event: its day, which is still free for a folder in all of them.
pub fn names(events: &[Vec<Shot>]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for e in events {
        let d = shelf::date(e[0].taken);
        let day = format!("{} {}, {}", shelf::month(d.wMonth), d.wDay, d.wYear);
        let name = (1..).map(|n| if n == 1 { day.clone() } else { format!("{day} ({n})") }).find(|n| !all.contains(n)).unwrap();
        all.push(name);
    }
    all
}

fn text(p: Result<PWSTR>) -> Option<String> {
    let p = p.ok()?;
    // SAFETY: Windows allocated the text, which ends with a zero. It is copied and freed.
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        Some(s)
    }
}

fn item(at: &Path) -> Result<IShellItem> {
    // SAFETY: the text lives until the call returns.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(at), None) }
}

fn is(i: &IShellItem, what: u32) -> bool {
    // SAFETY: a plain call. It is an error if only some of them fit.
    unsafe { i.GetAttributes(windows::Win32::System::SystemServices::SFGAO_FLAGS(what)) }.is_ok_and(|a| a.0 & what == what)
}

/// What is in a folder.
fn inside(folder: &IShellItem) -> Vec<IShellItem> {
    let mut all = Vec::new();
    // SAFETY: plain calls. Windows writes at most one item into the list.
    unsafe {
        let Ok(list) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return all };
        loop {
            let mut one = [None];
            if list.Next(&mut one, None).is_err() {
                return all;
            }
            match one {
                [Some(i)] => all.push(i),
                _ => return all,
            }
        }
    }
}

fn path(i: &IShellItem) -> Option<PathBuf> {
    // SAFETY: a plain call.
    text(unsafe { i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }).map(PathBuf::from)
}

fn name(i: &IShellItem) -> String {
    // SAFETY: a plain call.
    text(unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }).unwrap_or_default()
}

/// Cameras, phones and memory cards that are connected now.
pub fn sources() -> Vec<Source> {
    let mut all: Vec<Source> = shell::drives().into_iter().filter(|d| d.sort == Sort::Removable && d.free.is_some()).map(|d| Source { name: d.name, at: d.path }).collect();
    // SAFETY: a plain call.
    let computer: Result<IShellItem> = unsafe { SHGetKnownFolderItem(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None) };
    for i in computer.iter().flat_map(inside).filter(|i| is(i, SFGAO_FOLDER.0) && !is(i, SFGAO_FILESYSTEM.0)) {
        // The name of a device has that of its connection in it.
        if let Some(at) = path(&i).filter(|p| p.to_string_lossy().contains("\\\\?\\")) {
            all.push(Source { name: name(&i), at });
        }
    }
    all
}

fn shot(i: &IShellItem) -> Option<Shot> {
    let more = i.cast::<IShellItem2>().ok()?;
    let kind = |n: &String| matches!(Kind::of(n), Kind::Picture | Kind::Video);
    // SAFETY: plain calls.
    unsafe {
        // Names that are shown may have no ending, and not every device knows the first.
        let name = [&PKEY_FileName, &PKEY_ItemNameDisplay].into_iter().filter_map(|k| text(more.GetString(k))).chain([name(i)]).find(kind)?;
        let time = |k: &PROPERTYKEY| {
            let t = more.GetFileTime(k).ok()?;
            Some(shelf::local((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64)).filter(|t| *t > shelf::day(1980, 1, 2) * shelf::DAY)
        };
        let at = path(i)?;
        let said = if is(i, SFGAO_FILESYSTEM.0) { shell::taken(&at) } else { None };
        let taken = said.or_else(|| [&PKEY_Photo_DateTaken, &PKEY_Media_DateEncoded, &PKEY_DateModified, &PKEY_DateCreated].into_iter().find_map(time)).unwrap_or_else(shelf::now);
        Some(Shot { at, name, size: more.GetUInt64(&PKEY_Size).unwrap_or(0), taken })
    }
}

/// Finds all pictures and videos there. `found` hears how many there are so far.
pub fn look(at: &Path, stop: &AtomicBool, mut found: impl FnMut(usize)) -> std::result::Result<Vec<Shot>, String> {
    let root = item(at).map_err(|e| e.message())?;
    let mut all = Vec::new();
    let mut todo = vec![(root, 0)];
    while let Some((folder, deep)) = todo.pop() {
        let mut folders = Vec::new();
        for i in inside(&folder) {
            if stop.load(Ordering::Relaxed) {
                return Ok(Vec::new());
            }
            // Archives look like folders too, but not to someone who looks for pictures.
            if is(&i, SFGAO_FOLDER.0) && !is(&i, SFGAO_STREAM.0) {
                folders.push(i);
            } else if let Some(s) = shot(&i) {
                all.push(s);
                found(all.len());
            }
        }
        // Cameras and phones have a folder of this name. The rest are pictures of programs.
        if let Some(i) = folders.iter().position(|f| deep < 2 && name(f).eq_ignore_ascii_case("DCIM")) {
            folders = vec![folders.swap_remove(i)];
        }
        if deep < DEEP {
            todo.extend(folders.into_iter().map(|f| (f, deep + 1)));
        }
    }
    Ok(all)
}

/// Copies a picture into this folder, where it never takes the place of another file.
pub fn copy(shot: &Shot, folder: &Path) -> std::result::Result<PathBuf, String> {
    let _whole = shell::WRITES.lock();
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let (stem, ending) = shot.name.rsplit_once('.').unwrap_or((&shot.name, ""));
    let name = shelf::free_name(folder, stem, &format!(".{ending}"));
    let to = folder.join(&name);
    // SAFETY: everything that is passed lives until the calls return.
    let done = unsafe {
        CoCreateInstance::<_, IFileOperation>(&FileOperation, None, CLSCTX_ALL).and_then(|op| {
            op.SetOperationFlags(FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR | FOF_RENAMEONCOLLISION)?;
            op.CopyItem(&item(&shot.at)?, &item(folder)?, &HSTRING::from(&name), None)?;
            op.PerformOperations()?;
            op.GetAnyOperationsAborted()
        })
    };
    if done.map_err(|e| e.message())?.as_bool() {
        return Err("It could not be copied.".into());
    }
    // Phones may turn a picture into another kind on its way, so its size says nothing.
    match to.metadata() {
        Ok(m) if m.len() > 0 || shot.size == 0 => Ok(to),
        _ => Err("It could not be copied.".into()),
    }
}
