//! What the sidebar shows that changes by itself: music, the network, photos and the pins. It is read on
//! a thread, which wakes the sidebar only when something is different.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Foundation::Uri;
use windows::Storage::Streams::DataReader;
use windows::Web::Syndication::{SyndicationClient, SyndicationFeed};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
use windows::core::{HSTRING, PWSTR, w};

use crate::agenda::{self, Due};
use crate::mail::{self, Letter};
use crate::picture::{self, Picture};
use crate::pins::{self, Pins};
use crate::{photos, post, shelf};

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub plays: bool,
}

pub enum News {
    Song(Option<Song>),
    Online(Option<String>),
    /// `None` if there are no photos.
    Photo(Option<(PathBuf, Picture)>),
    Pins(Pins),
    Note(String),
    /// Of today and tomorrow. `None` if the calendar can't be read.
    Agenda(Option<Vec<Due>>),
    /// Title and address of each.
    Headlines(Vec<(String, String)>),
    /// `None` if Windows doesn't let us see the notifications.
    Mail(Option<Vec<Letter>>),
    /// The picture of the user's account, if there is one.
    Me(Option<Picture>),
}

#[derive(Clone, Copy)]
pub enum Order {
    PlayOrPause,
    Stop,
    Back,
    Forward,
}

const PHOTO_TIME: Duration = Duration::from_secs(20);

pub fn user_name() -> String {
    let (mut name, mut n) = ([0u16; 256], 256);
    // SAFETY: `n` is the size of the buffer, and becomes the length of the name.
    let known = unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(name.as_mut_ptr())), &mut n) };
    let name = String::from_utf16_lossy(&name[..if known { n as usize } else { 0 }]);
    if name.trim().is_empty() { std::env::var("USERNAME").unwrap_or_default() } else { name }
}

/// The file with the picture of the user's account.
pub fn user_picture() -> Option<PathBuf> {
    let (mut token, mut user, mut n) = (HANDLE::default(), [0u64; 32], 0);
    let (mut sid, mut path, mut size) = (PWSTR::null(), [0u16; 512], 1024);
    // SAFETY: the buffers have the sizes that are told and are aligned, and what Windows makes is given back.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let read = GetTokenInformation(token, TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&user) as u32, &mut n);
        let _ = CloseHandle(token);
        read.ok()?;
        ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid).ok()?;
        let key = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AccountPicture\\Users\\{}", sid.to_string().unwrap_or_default());
        LocalFree(Some(HLOCAL(sid.0.cast())));
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), w!("Image96"), RRF_RT_REG_SZ, None, Some(path.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
    }
    let end = path.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&path[..end]).into())
}

fn song(m: &Manager) -> Option<Song> {
    let s = m.GetCurrentSession().ok()?;
    let status = s.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
    if status != Status::Playing && status != Status::Paused {
        return None;
    }
    let about = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let (title, artist) = (about.Title().ok()?.to_string(), about.Artist().unwrap_or_default().to_string());
    let title = if artist.is_empty() { title } else { format!("{artist} - {title}") };
    (!title.is_empty()).then_some(Song { title, plays: status == Status::Playing })
}

fn control(m: &Manager, order: Order) -> windows::core::Result<()> {
    let s = m.GetCurrentSession()?;
    match order {
        Order::PlayOrPause => s.TryTogglePlayPauseAsync()?,
        Order::Stop => s.TryStopAsync()?,
        Order::Back => s.TrySkipPreviousAsync()?,
        Order::Forward => s.TrySkipNextAsync()?,
    }
    .join()?;
    Ok(())
}

/// Pauses whatever plays, so that there aren't two songs at once.
pub fn quiet() -> windows::core::Result<()> {
    for s in Manager::RequestAsync()?.join()?.GetSessions()? {
        if s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing {
            s.TryPauseAsync()?.join()?;
        }
    }
    Ok(())
}

/// What an app plays, with what a page shows of it.
#[derive(Clone, Default, PartialEq)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub plays: bool,
    /// The file of the cover, which often comes later than the title.
    pub cover: Vec<u8>,
}

/// With `before`, the cover is taken from there if it still is the same song.
fn now(m: &Manager, before: Option<&Now>) -> Option<Now> {
    let s = m.GetCurrentSession().ok()?;
    let status = s.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
    if status != Status::Playing && status != Status::Paused {
        return None;
    }
    let about = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let cover = || -> windows::core::Result<Vec<u8>> {
        let stream = about.Thumbnail()?.OpenReadAsync()?.join()?;
        let size = stream.Size()?.min(20_000_000) as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        let mut bytes = vec![0; reader.LoadAsync(size)?.join()? as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    };
    let text = |t: windows::core::Result<HSTRING>| t.unwrap_or_default().to_string();
    let mut now = Now { title: text(about.Title()), artist: text(about.Artist()), album: text(about.AlbumTitle()), plays: status == Status::Playing, cover: Vec::new() };
    now.cover = match before {
        Some(b) if b.title == now.title && b.artist == now.artist => b.cover.clone(),
        _ => cover().unwrap_or_default(),
    };
    (!now.title.is_empty()).then_some(now)
}

/// Tells what is playing whenever it changes, until `send` says no. The player follows the orders.
pub fn follow(send: impl Fn(Option<Now>) -> bool + Send + 'static) -> Sender<Order> {
    let (orders, inbox) = channel();
    std::thread::spawn(move || {
        // SAFETY: once, before anything of COM is used on this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(m) = Manager::RequestAsync().and_then(|m| m.join()) else { return };
        let mut last: Option<Now> = None;
        let mut changed = Instant::now();
        loop {
            // For some seconds after a change, the cover may still be that of the song before.
            let this = now(&m, last.as_ref().filter(|_| changed.elapsed().as_secs() > 5));
            if last != this {
                changed = Instant::now();
                last = this.clone();
                if !send(this) {
                    return;
                }
            }
            match inbox.recv_timeout(Duration::from_secs(1)) {
                Ok(order) => {
                    if let Err(e) = control(&m, order) {
                        eprintln!("the player didn't follow: {e}");
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    orders
}

/// Name of the network, or `None` without internet.
fn online() -> Option<String> {
    let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
    (p.GetNetworkConnectivityLevel().ok()? == NetworkConnectivityLevel::InternetAccess).then(|| p.ProfileName().unwrap_or_default().to_string())
}

pub struct Story {
    pub title: String,
    pub link: String,
    pub text: String,
    /// The address of a picture, or empty.
    pub image: String,
}

/// What a feed has right now.
pub fn stories(feed: &str) -> windows::core::Result<Vec<Story>> {
    let feed: SyndicationFeed = SyndicationClient::new()?.RetrieveFeedAsync(&Uri::CreateUri(&HSTRING::from(feed))?)?.join()?;
    let mut all = Vec::new();
    for item in feed.Items()? {
        let title = item.Title()?.Text()?.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        let link = item.Links()?.into_iter().next().and_then(|l| l.Uri().ok()).and_then(|u| u.AbsoluteUri().ok()).unwrap_or_default().to_string();
        if !title.is_empty() && pins::is_web(&link) {
            let text = item.Summary().and_then(|s| s.Text()).unwrap_or_default().to_string();
            // The feeds of the BBC have it as `media:thumbnail`, the Guardian as some `media:content`, of which the last is the largest.
            let mut nodes: Vec<_> = item.ElementExtensions()?.into_iter().filter(|n| n.NodeName().is_ok_and(|n| n == "thumbnail" || n == "content")).collect();
            nodes.reverse();
            let nodes = nodes.into_iter();
            let urls = nodes.filter_map(|n| n.AttributeExtensions().ok()).flatten().filter(|a| a.Name().is_ok_and(|n| n == "url"));
            let image = urls.filter_map(|a| a.Value().ok()).map(|v| v.to_string()).find(|v| v.starts_with("https://")).unwrap_or_default();
            all.push(Story { title, link, text, image });
        }
    }
    all.truncate(20);
    Ok(all)
}

/// Reads the news twice an hour, but only while the sidebar shows them.
fn follow_news(news: Sender<News>, wake: fn()) {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut last: Option<(String, Instant)> = None;
    loop {
        if let Some(p) = pins::load()
            && !p.hides("News")
            && last.as_ref().is_none_or(|(feed, next)| feed != p.feed() || Instant::now() >= *next)
        {
            let wait = match stories(p.feed()) {
                Ok(all) => {
                    if news.send(News::Headlines(all.into_iter().map(|s| (s.title, s.link)).collect())).is_err() {
                        return;
                    }
                    wake();
                    1800
                }
                Err(e) => {
                    eprintln!("no news: {e}");
                    120
                }
            };
            last = Some((p.feed().into(), Instant::now() + Duration::from_secs(wait)));
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// Looks for new mail every few seconds, but only while the sidebar shows it.
fn follow_mail(news: Sender<News>, wake: fn()) {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut last: Option<Option<Vec<Letter>>> = None;
    let mut inbox = None;
    let mut read = (Default::default(), None::<Instant>);
    let mut gmail = None;
    loop {
        // The inbox itself, if the user has signed in on the page "my Mail".
        let account = post::account().filter(|_| pins::load().is_some_and(|p| !p.hides("Mail")));
        if account.is_some() != gmail.is_some() {
            // Letters from the other place have other numbers.
            (gmail, last, read.1) = (account.is_some().then(post::Watch::default), None, None);
        }
        if let (Some(a), Some(g)) = (account, &mut gmail) {
            let before = last.iter().flatten().flatten().cloned().collect::<Vec<_>>();
            let now = match g.letters(&a) {
                Some(Ok(letters)) => Some(Some(mail::merge(&before, letters))),
                Some(Err(e)) => {
                    eprintln!("can't look for mail: {e:?}");
                    None
                }
                None => None,
            };
            if let Some(now) = now
                && last.as_ref() != Some(&now)
            {
                last = Some(now.clone());
                if news.send(News::Mail(now)).is_err() {
                    return;
                }
                wake();
            }
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        let state = mail::state();
        let due = state != read.0 || read.1.is_none_or(|t| t.elapsed().as_secs() >= 60);
        if due && pins::load().is_some_and(|p| !p.hides("Mail")) {
            read = (state, Some(Instant::now()));
            // The user may allow it later.
            inbox = inbox.or_else(mail::Box::new);
            let now = match inbox.as_mut().map(|b| b.letters()) {
                Some(Ok(letters)) => Some(mail::merge(last.iter().flatten().flatten().cloned().collect::<Vec<_>>().as_slice(), letters)),
                Some(Err(e)) => {
                    eprintln!("can't look for mail: {e}");
                    last.clone().flatten()
                }
                None => None,
            };
            if last.as_ref() != Some(&now) {
                last = Some(now.clone());
                if news.send(News::Mail(now)).is_err() {
                    return;
                }
                wake();
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// Starts the threads.
/// shortcut: looks once a second instead of using the events of Windows, change that if it ever shows in the CPU time.
pub fn start(wake: fn()) -> (Sender<Order>, Receiver<News>) {
    let ((orders, inbox), (news, out)) = (channel(), channel());
    let to = news.clone();
    std::thread::spawn(move || follow_news(to, wake));
    let to = news.clone();
    std::thread::spawn(move || follow_mail(to, wake));
    std::thread::spawn(move || {
        // SAFETY: once, before anything of COM is used on this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let manager = Manager::RequestAsync().and_then(|m| m.join()).ok();
        let (mut last_song, mut last_online, mut last_pins, mut last_note) = (None, None, None, None);
        let (mut last_me, mut last_agenda) = (None, None);
        let (mut photo, mut photo_at) = (None, None::<Instant>);
        let mut list = Vec::new();
        loop {
            let mut fresh = Vec::new();
            let now = manager.as_ref().and_then(song);
            if last_song.as_ref() != Some(&now) {
                last_song = Some(now.clone());
                fresh.push(News::Song(now));
            }
            let now = online();
            if last_online.as_ref() != Some(&now) {
                last_online = Some(now.clone());
                fresh.push(News::Online(now));
            }
            let now = std::fs::metadata(pins::file()).and_then(|m| m.modified()).ok();
            if last_pins != Some(now)
                && let Some(p) = pins::load()
            {
                last_pins = Some(now);
                fresh.push(News::Pins(p));
            }
            let now = std::fs::metadata(pins::note_file()).and_then(|m| m.modified()).ok();
            if last_note != Some(now) {
                last_note = Some(now);
                let text = std::fs::read(pins::note_file()).unwrap_or_default();
                fresh.push(News::Note(String::from_utf8_lossy(&text).trim_start_matches('\u{feff}').trim().chars().take(600).collect()));
            }
            // After midnight the same file says something else.
            let today = shelf::now() / shelf::DAY;
            let now = (today, std::fs::metadata(agenda::file()).and_then(|m| m.modified()).ok());
            if last_agenda != Some(now) {
                last_agenda = Some(now);
                fresh.push(News::Agenda(agenda::due(today)));
            }
            let now = user_picture();
            if last_me.as_ref() != Some(&now) {
                fresh.push(News::Me(now.as_ref().and_then(|p| picture::from_path(p, 48, SIIGBF_THUMBNAILONLY))));
                last_me = Some(now);
            }
            if photo_at.is_none_or(|t| t.elapsed() >= PHOTO_TIME) {
                photo_at = Some(Instant::now());
                // Around once: look for new photos.
                if photo.is_none_or(|p| p + 1 >= list.len()) {
                    list = photos::folder().map(|f| photos::list(&f)).unwrap_or_default();
                }
                let next = photos::next(&list, photo, |p| picture::from_path(p, 400, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK));
                // A single photo stays.
                if next.is_none() || photo != next.as_ref().map(|n| n.0) {
                    photo = next.as_ref().map(|n| n.0);
                    fresh.push(News::Photo(next.map(|(i, p)| (list[i].clone(), p))));
                }
            }
            let any = !fresh.is_empty();
            for n in fresh {
                if news.send(n).is_err() {
                    return;
                }
            }
            if any {
                wake();
            }
            match inbox.recv_timeout(Duration::from_secs(1)) {
                Ok(order) => {
                    if let Some(m) = &manager
                        && let Err(e) = control(m, order)
                    {
                        eprintln!("the player didn't follow: {e}");
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    (orders, out)
}
