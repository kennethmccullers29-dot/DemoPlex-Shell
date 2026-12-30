//! The installed apps, as Windows lists them in its own Start.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::{files, fluxer, media};
use crate::picture::{self, Picture};

/// Parts of this program that are listed with the others: the name, and what they are started by.
pub const FLUXER: &str = "longdays my Fluxer";
pub const OWN: [(&str, &str); 4] = [("my Media Player", "longdays my Media Player"), ("my Fluxer", FLUXER), ("Web Explorer", "longdays Web Explorer"), ("MSN Explorer", "longdays MSN Explorer")];

fn own() -> impl Iterator<Item = App> {
    OWN.into_iter().map(|(name, id)| App { name: name.into(), id: id.into() })
}

/// The name of the part that this address, or this id, is for.
fn own_name(what: &str) -> Option<&'static str> {
    OWN.iter().find(|o| what.ends_with(o.1)).map(|o| o.0)
}

pub fn own_icon(what: &str) -> Option<Picture> {
    match own_name(what)? {
        "my Fluxer" => fluxer::icon(),
        "MSN Explorer" => picture::from_png(files::msn::ICON).ok(),
        "my Media Player" => picture::from_png(media::ICON).ok(),
        _ => picture::from_png(files::site::ICON).ok(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// What Windows starts it by.
    pub id: String,
}

/// The categories of the original demo, then some for what came later.
pub const KINDS: [&str; 10] =
    ["Accessories", "Communications", "Entertainment", "Games", "Imaging", "Internet", "Productivity", "Development", "System Tools", "More Programs"];

/// Words in the names of programs, with the category. The first that fits counts, and a star stands for any ending.
const WORDS: [(usize, &[&str]); 9] = [
    (8, &[
        "settings", "services", "component services", "computer management", "event viewer", "defragment", "disk cleanup", "iscsi", "odbc", "monitor", "recovery drive",
        "registry", "system", "task manager", "task scheduler", "memory diagnostic", "firewall", "security", "windows tools", "windows backup", "control panel", "print management",
        "store", "update", "device care", "graphics", "file explorer", "lghub", "g hub", "samsung", "galaxy book", "driver*", "nvidia", "geforce", "armoury", "antivirus", "malwarebytes",
    ]),
    (7, &[
        "visual studio", "developer", "git", "github", "python", "pydoc", "idle", "android studio", "cursor", "powershell", "command prompt", "terminal", "nvm", "node js",
        "software development kit", "app cert kit", "application verifier", "docker*", "jetbrains", "rustrover", "intellij", "pycharm", "webstorm", "clion", "rider", "dev home",
        "unity hub", "unreal", "godot", "postman", "wsl", "ubuntu", "vim", "neovim", "sublime", "zed", "arduino",
    ]),
    (3, &["game*", "gaming", "xbox", "solitaire", "steam", "minecraft*", "roblox*", "battle net", "riot", "valorant", "league of legends", "gog galaxy", "ubisoft", "ea app", "playnite", "itch"]),
    (1, &[
        "discord", "rustcord", "teams", "outlook", "mail", "skype", "slack", "zoom", "whatsapp", "telegram", "signal", "messenger", "phone link", "thunderbird", "quick assist",
        "mautrix", "remote desktop", "wireless display", "contacts", "teamviewer", "anydesk", "webex", "element",
    ]),
    (2, &[
        "music", "spotify", "media player", "vlc", "movies", "films", "netflix", "youtube", "audio", "audacity", "reaper", "focusrite", "tone3000", "slam amp", "itunes", "obs",
        "sound recorder", "dolby", "ableton", "fl studio", "podcast*", "plex", "clipchamp", "video*", "tidal", "hulu", "disney", "kodi", "davinci resolve", "premiere", "winamp", "radio",
    ]),
    (4, &["paint", "photo*", "camera", "gimp", "inkscape", "blender", "figma", "illustrator", "snipping tool", "krita", "lightroom", "affinity", "canva", "sketch*", "irfanview", "scan"]),
    (5, &["chrome", "edge", "firefox", "opera", "brave", "vivaldi", "browser", "web explorer", "msn explorer", "news", "weather", "onedrive", "dropbox", "google drive", "torrent*", "qbittorrent", "motrix", "filezilla", "putty", "vpn"]),
    (0, &[
        "7 zip", "winrar", "calculator", "character map", "clock", "notepad*", "sticky notes", "narrator", "magnifier", "on screen keyboard", "voice access", "live captions",
        "steps recorder", "get help", "get started", "tips", "run", "files", "click to do", "maps", "family", "feedback hub", "wordpad", "powertoys", "everything",
    ]),
    (6, &[
        "word", "excel", "powerpoint", "onenote", "access", "publisher", "libreoffice*", "openoffice*", "office", "to do", "notion", "obsidian", "acrobat", "reader", "pdf", "power automate",
        "chatgpt", "claude", "copilot", "gemini", "grok*", "perplexity", "todoist", "evernote", "quickbooks", "calendar", "trello",
    ]),
];

/// The category of a program, from its name.
pub fn kind(name: &str) -> usize {
    let plain: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let name = format!(" {} ", plain.split_whitespace().collect::<Vec<_>>().join(" "));
    let has = |word: &&str| match word.strip_suffix('*') {
        Some(start) => name.contains(&format!(" {start}")),
        None => name.contains(&format!(" {word} ")),
    };
    WORDS.iter().find(|w| w.1.iter().any(has)).map_or(KINDS.len() - 1, |w| w.0)
}

pub struct Program {
    pub app: App,
    pub kind: usize,
    /// How often it was opened, and the local time of the last one or 0, as far as Explorer knows.
    pub uses: u32,
    pub last: u64,
}

/// Whether it is a program, and not a manual or a website that one put into Start.
pub fn runs(id: &str) -> bool {
    let id = id.to_lowercase();
    !id.contains("://") && ![".txt", ".chm", ".html", ".htm", ".url", ".pdf", ".rtf"].iter().any(|e| id.ends_with(e))
}

pub enum Found {
    /// All programs, and the numbers of those used before, most used first.
    List(Vec<App>, Vec<usize>),
    Drives(Vec<App>),
    Icon(String, Picture),
}

/// Apps whose name has a word that starts with `text` first, then those that contain it.
pub fn search(apps: &[App], text: &str) -> Vec<usize> {
    let text = text.trim().to_lowercase();
    let mut found: Vec<(u8, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let name = a.name.to_lowercase();
            let starts = |at: usize| name[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            let rank = if name.starts_with(&text) {
                0
            } else if name.match_indices(&text).any(|m| starts(m.0)) {
                1
            } else if name.contains(&text) {
                2
            } else {
                return None;
            };
            Some((if text.is_empty() { 0 } else { rank }, i))
        })
        .collect();
    found.sort();
    found.into_iter().map(|f| f.1).collect()
}

/// Whether the program called `name` is the pinned one: "Adobe Photoshop" is also "Adobe Photoshop 2026".
pub fn is_called(name: &str, pinned: &str) -> bool {
    let (name, pinned) = (name.to_lowercase(), pinned.to_lowercase());
    name.strip_prefix(&pinned).is_some_and(|rest| rest.is_empty() || rest.trim_start().starts_with(|c: char| c.is_ascii_digit()))
}

/// Numbers of the programs in `counts`, most used first.
pub fn most_used(apps: &[App], counts: &HashMap<String, (u32, u64)>) -> Vec<usize> {
    let mut used: Vec<(u32, usize)> = apps.iter().enumerate().filter_map(|(i, a)| Some((counts.get(&a.id.to_lowercase())?.0, i))).collect();
    used.retain(|u| u.0 > 0);
    used.sort_by_key(|u| (std::cmp::Reverse(u.0), u.1));
    used.into_iter().map(|u| u.1).collect()
}

/// Windows writes these names with each letter moved by 13.
pub fn rot13(s: &str) -> String {
    let turn = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    s.chars()
        .map(|c| match c {
            'a'..='z' => turn(c, b'a'),
            'A'..='Z' => turn(c, b'A'),
            _ => c,
        })
        .collect()
}

/// How often each program was opened and when last, as Explorer counts it for its own Start. Only read, and kept here.
fn use_counts() -> HashMap<String, (u32, u64)> {
    let mut counts = HashMap::new();
    // SAFETY: the buffers are as large as the call is told, and the key is closed.
    unsafe {
        let mut key = HKEY::default();
        let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\\Count");
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut key).is_err() {
            return counts;
        }
        let mut name = vec![0u16; 16384];
        for i in 0.. {
            let (mut n, mut data, mut size) = (name.len() as u32, [0u8; 256], 256);
            let r = RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr()), Some(&mut size));
            if r == windows::Win32::Foundation::ERROR_NO_MORE_ITEMS {
                break;
            }
            if r.is_ok() && size >= 8 {
                let count = u32::from_le_bytes(data[4..8].try_into().unwrap());
                let last = if size >= 68 { u64::from_le_bytes(data[60..68].try_into().unwrap()) } else { 0 };
                counts.insert(rot13(&String::from_utf16_lossy(&name[..n as usize])).to_lowercase(), (count, last));
            } else if i > 20_000 {
                break;
            }
        }
        let _ = RegCloseKey(key);
    }
    counts
}

unsafe fn drives() -> Vec<(App, IShellItem)> {
    // SAFETY: plain calls, and `text` is as in `load`.
    unsafe {
        let there = GetLogicalDrives();
        ('A'..='Z')
            .enumerate()
            .filter(|(i, _)| there & 1 << i != 0)
            .filter_map(|(_, c)| {
                let id = format!("{c}:\\");
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&id), None).ok()?;
                Some((App { name: text(&item, SIGDN_NORMALDISPLAY).ok()?, id }, item))
            })
            .collect()
    }
}

/// Sends the list, then the icons that aren't in `known`. Runs on a thread of its own.
pub fn load(known: Option<HashSet<String>>, to: Sender<Found>, wake: fn()) {
    std::thread::spawn(move || {
        // SAFETY: the texts that Windows returns are copied and freed, everything else is counted.
        let result = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            read(known, &to, wake)
        };
        if let Err(e) = result {
            eprintln!("can't list the apps: {e}");
        }
    });
}

/// Those of these programs that are there, once each, with what starts them. Waits for the list of Windows.
pub fn ids(names: &[String]) -> Vec<(String, String)> {
    let (to, all) = std::sync::mpsc::channel();
    load(None, to, || {});
    let list = all.iter().find_map(|f| if let Found::List(list, _) = f { Some(list) } else { None }).unwrap_or_default();
    let mut found: Vec<(String, String)> = Vec::new();
    for a in names.iter().filter_map(|n| list.iter().find(|a| a.name.eq_ignore_ascii_case(n))) {
        if !found.iter().any(|f| f.1 == a.id) {
            found.push((a.name.clone(), a.id.clone()));
        }
    }
    found
}

/// Sends the icons of these programs.
pub fn icons(ids: Vec<String>, to: Sender<Found>, wake: fn()) {
    std::thread::spawn(move || {
        // SAFETY: a plain call, once on this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for id in ids {
            if let Some(p) = picture::from_path(format!("shell:AppsFolder\\{id}").as_ref(), 48, SIIGBF_ICONONLY) {
                let _ = to.send(Found::Icon(id, p));
            }
        }
        wake();
    });
}

unsafe fn text(item: &IShellItem, kind: SIGDN) -> windows::core::Result<String> {
    // SAFETY: Windows allocated the text, which ends with a zero.
    unsafe {
        let p = item.GetDisplayName(kind)?;
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        Ok(s)
    }
}

/// All in a folder of the shell, by name.
unsafe fn list(folder: &IShellItem, id: SIGDN) -> windows::core::Result<Vec<(App, IShellItem)>> {
    // SAFETY: as in `load`.
    unsafe {
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut found = Vec::new();
        loop {
            let mut next = [None];
            if all.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(item)] = next else { break };
            if let (Ok(name), Ok(id)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, id)) {
                found.push((App { name, id }, item));
            }
        }
        found.sort_by_cached_key(|f| f.0.name.to_lowercase());
        Ok(found)
    }
}

/// All programs with how they are used. COM must be running, and it takes a while.
pub fn programs() -> Vec<Program> {
    // SAFETY: as in `load`.
    let all = unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None).and_then(|f| list(&f, SIGDN_PARENTRELATIVEPARSING)) };
    let counts = use_counts();
    let mut found: Vec<Program> = Vec::new();
    let mut all: Vec<App> = all.unwrap_or_default().into_iter().map(|f| f.0).collect();
    all.extend(own());
    all.sort_by_cached_key(|a| a.name.to_lowercase());
    for app in all {
        if runs(&app.id) {
            let (uses, last) = counts.get(&app.id.to_lowercase()).copied().unwrap_or_default();
            found.push(Program { kind: kind(&app.name), uses, last: if last == 0 { 0 } else { crate::shelf::local(last) }, app });
        }
    }
    found
}

/// What is in this folder of the shell, with what opens it. COM must be running.
pub fn inside(folder: &str) -> Vec<App> {
    // SAFETY: as in `load`.
    let all = unsafe { SHCreateItemFromParsingName(&HSTRING::from(folder), None).and_then(|f| list(&f, SIGDN_DESKTOPABSOLUTEPARSING)) };
    all.unwrap_or_default().into_iter().map(|f| f.0).collect()
}

unsafe fn read(known: Option<HashSet<String>>, to: &Sender<Found>, wake: fn()) -> windows::core::Result<()> {
    // SAFETY: as in `load`.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let mut found = list(&folder, SIGDN_PARENTRELATIVEPARSING)?;
        let mut apps: Vec<App> = found.iter().map(|f| f.0.clone()).collect();
        apps.extend(own());
        apps.sort_by_cached_key(|a| a.name.to_lowercase());
        let used = most_used(&apps, &use_counts());
        let _ = to.send(Found::List(apps, used));
        let drives = drives();
        let _ = to.send(Found::Drives(drives.iter().map(|d| d.0.clone()).collect()));
        found.extend(drives);
        wake();
        let Some(known) = known else { return Ok(()) };
        for (_, id) in OWN.iter().filter(|o| !known.contains(o.1)) {
            if let Some(p) = own_icon(id) {
                let _ = to.send(Found::Icon((*id).into(), p));
            }
        }
        for (i, (app, item)) in found.iter().filter(|f| !known.contains(&f.0.id)).enumerate() {
            if let Some(p) = picture::from_item(item, 48, SIIGBF_ICONONLY)
                && to.send(Found::Icon(app.id.clone(), p)).is_err()
            {
                break;
            }
            // Not a frame for each.
            if i % 16 == 15 {
                wake();
            }
        }
        wake();
        Ok(())
    }
}

/// Opens an app, a file or an address, as a double click would.
pub fn open(what: &str) {
    match own_name(what) {
        Some("my Fluxer") => return fluxer::show(0),
        Some("MSN Explorer") => return files::msn::show(None),
        Some("my Media Player") => return media::show(&[], 0, 0.0),
        Some(_) => return files::show(Some(std::path::Path::new(files::site::WEB))),
        None => {}
    }
    if what.starts_with("::") {
        return open_item(what);
    }
    // SAFETY: the text lives until the call returns.
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}

/// Opens something that is no file, such as an item of the control panel.
fn open_item(what: &str) {
    // SAFETY: the list of ids lives until the call returns, and is freed here.
    unsafe {
        let mut ids = std::ptr::null_mut();
        if SHParseDisplayName(&HSTRING::from(what), None, &mut ids, 0, None).is_err() {
            return;
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST,
            lpIDList: ids.cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if let Err(e) = ShellExecuteExW(&mut info) {
            eprintln!("can't open {what}: {e}");
        }
        CoTaskMemFree(Some(ids.cast()));
    }
}

pub fn start(app: &App) {
    open(&format!("shell:AppsFolder\\{}", app.id));
}
