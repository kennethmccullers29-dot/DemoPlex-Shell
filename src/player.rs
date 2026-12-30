//! Plays songs one after the other with the player of Windows, which also shows them to the sidebar and to the keys of
//! the keyboard. It goes on by itself, for a small window draws nothing and would not notice the end of a song.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::MediaPlaybackType;
use windows::Media::Playback::*;
use windows::Storage::StorageFile;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG};
use windows::core::{HSTRING, Result};

use crate::{live, shelf, shell, songs};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Track {
    pub path: PathBuf,
    /// Empty if it is not known yet. Then the player asks the file when it is its turn.
    pub title: String,
    pub artist: String,
    pub album: String,
}

#[derive(Default)]
struct Queue {
    tracks: Vec<Track>,
    at: usize,
    /// How many could not be played, one after the other.
    failed: usize,
    error: Option<String>,
    /// This one is in the history.
    counted: bool,
}

struct Inner {
    player: MediaPlayer,
    queue: Mutex<Queue>,
    /// How many songs were added to the history.
    counts: AtomicU32,
    wake: Box<dyn Fn() + Send + Sync>,
}

pub struct Player(Arc<Inner>);

/// After this many seconds, a song counts as played.
const COUNTS: i64 = 20;

impl Inner {
    fn start(&self) -> Result<()> {
        let mut track = {
            let mut q = self.queue.lock().unwrap();
            q.counted = false;
            match q.tracks.get(q.at) {
                Some(t) => t.clone(),
                None => return Ok(()),
            }
        };
        if track.title.is_empty() {
            let i = shell::song(&track.path);
            (track.title, track.artist, track.album) = (i.title, i.artist, i.album);
            let mut q = self.queue.lock().unwrap();
            let at = q.at;
            // Another one may have been chosen meanwhile.
            if let Some(t) = q.tracks.get_mut(at).filter(|t| t.path == track.path) {
                *t = track.clone();
            }
        }
        // The address of a file would do as well, but the player misreads names with "%" or "#".
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(track.path.as_path()))?.join()?;
        let item = MediaPlaybackItem::Create(&MediaSource::CreateFromStorageFile(&file)?)?;
        let about = item.GetDisplayProperties()?;
        about.SetType(MediaPlaybackType::Music)?;
        let words = about.MusicProperties()?;
        words.SetTitle(&HSTRING::from(&track.title))?;
        words.SetArtist(&HSTRING::from(&track.artist))?;
        words.SetAlbumTitle(&HSTRING::from(&track.album))?;
        item.ApplyDisplayProperties(&about)?;
        self.player.SetSource(&item)?;
        self.player.Play()
    }

    /// Goes on by this many songs. Says whether there was one.
    fn step(&self, by: isize) -> bool {
        {
            let mut q = self.queue.lock().unwrap();
            match q.at.checked_add_signed(by).filter(|a| *a < q.tracks.len()) {
                Some(at) => q.at = at,
                None => return false,
            }
        }
        if let Err(e) = self.start() {
            self.fail(&e.message());
        }
        true
    }

    fn fail(&self, why: &str) {
        let next = {
            let mut q = self.queue.lock().unwrap();
            let name = q.tracks.get(q.at).map_or(String::new(), |t| t.title.clone());
            eprintln!("can't play {name}: {why}");
            q.error = Some(format!("Windows can\u{2019}t play \u{201c}{name}\u{201d}."));
            q.failed += 1;
            // Not around for ever if none of them can be played.
            q.failed < 5
        };
        if next {
            self.step(1);
        }
        (self.wake)();
    }

    fn count(&self) {
        let path = {
            let mut q = self.queue.lock().unwrap();
            if std::mem::replace(&mut q.counted, true) {
                return;
            }
            q.tracks.get(q.at).map(|t| t.path.clone())
        };
        if let Some(Err(e)) = path.map(|p| songs::count_played(&p, shelf::now())) {
            eprintln!("can't write the history: {e}");
        }
        self.counts.fetch_add(1, Ordering::Relaxed);
        (self.wake)();
    }
}

impl Player {
    /// The player belongs to no window: made on the thread of one, it would wait whenever that thread is busy.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Result<Player> {
        // SAFETY: a plain call. The threads without an apartment of their own share this one until the program ends.
        unsafe { CoIncrementMTAUsage()? };
        let (to, made) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = to.send(Self::make(wake));
            // The sidebar and the keys of the keyboard only reach a player whose thread is still there.
            let mut m = MSG::default();
            // SAFETY: the plain message loop of this thread, until the program ends.
            unsafe {
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            }
        });
        made.recv().unwrap_or_else(|_| Err(E_FAIL.into()))
    }

    fn make(wake: impl Fn() + Send + Sync + 'static) -> Result<Player> {
        let player = MediaPlayer::new()?;
        player.SetAudioCategory(MediaPlayerAudioCategory::Media)?;
        let inner = Arc::new(Inner { player, queue: Default::default(), counts: AtomicU32::new(0), wake: Box::new(wake) });
        let me = |f: fn(&Inner)| {
            let me: Weak<Inner> = Arc::downgrade(&inner);
            move || {
                if let Some(me) = me.upgrade() {
                    f(&me);
                }
            }
        };
        let p = &inner.player;
        let ended = me(|i| {
            i.count();
            i.step(1);
            (i.wake)();
        });
        p.MediaEnded(&TypedEventHandler::new(move |_, _| {
            ended();
            Ok(())
        }))?;
        let weak = Arc::downgrade(&inner);
        p.MediaFailed(&TypedEventHandler::new(move |_, about: windows::core::Ref<MediaPlayerFailedEventArgs>| {
            if let Some(i) = weak.upgrade() {
                i.fail(&about.as_ref().and_then(|a| a.ErrorMessage().ok()).unwrap_or_default().to_string());
            }
            Ok(())
        }))?;
        let session = p.PlaybackSession()?;
        let changed = me(|i| (i.wake)());
        session.PlaybackStateChanged(&TypedEventHandler::new(move |_, _| {
            changed();
            Ok(())
        }))?;
        let moved = me(|i| {
            if i.player.PlaybackSession().and_then(|s| s.Position()).is_ok_and(|p| p.Duration > COUNTS * 10_000_000) {
                {
                    let mut q = i.queue.lock().unwrap();
                    (q.failed, q.error) = (0, None);
                }
                i.count();
            }
        });
        session.PositionChanged(&TypedEventHandler::new(move |_, _| {
            moved();
            Ok(())
        }))?;
        // The keys of the keyboard and the sidebar.
        let keys = p.CommandManager()?;
        keys.NextBehavior()?.SetEnablingRule(MediaCommandEnablingRule::Always)?;
        keys.PreviousBehavior()?.SetEnablingRule(MediaCommandEnablingRule::Always)?;
        let next = me(|i| _ = i.step(1));
        keys.NextReceived(&TypedEventHandler::new(move |_, about: windows::core::Ref<MediaPlaybackCommandManagerNextReceivedEventArgs>| {
            next();
            about.ok()?.SetHandled(true)
        }))?;
        let back = me(|i| Player::back(i));
        keys.PreviousReceived(&TypedEventHandler::new(move |_, about: windows::core::Ref<MediaPlaybackCommandManagerPreviousReceivedEventArgs>| {
            back();
            about.ok()?.SetHandled(true)
        }))?;
        Ok(Player(inner))
    }

    pub fn play(&self, tracks: Vec<Track>, at: usize) {
        *self.0.queue.lock().unwrap() = Queue { tracks, at, ..Default::default() };
        let me = self.0.clone();
        // On a thread, for the others take a moment to be quiet.
        std::thread::spawn(move || {
            // Tests leave alone what the user is listening to.
            if !cfg!(test)
                && let Err(e) = live::quiet()
            {
                eprintln!("the others play on: {e}");
            }
            me.step(0);
        });
    }

    /// Plays these after all others.
    pub fn add(&self, more: Vec<Track>) {
        if self.track().is_none() {
            return self.play(more, 0);
        }
        self.0.queue.lock().unwrap().tracks.extend(more);
    }

    pub fn step(&self, by: isize) {
        self.0.step(by);
    }

    /// To the start of the song, or if it has just begun, to the one before.
    fn back(i: &Inner) {
        let early = i.player.PlaybackSession().and_then(|s| s.Position()).is_ok_and(|p| p.Duration < 30_000_000);
        if !(early && i.step(-1)) {
            let _ = i.player.PlaybackSession().and_then(|s| s.SetPosition(TimeSpan::default()));
        }
    }

    pub fn previous(&self) {
        Self::back(&self.0);
    }

    pub fn toggle(&self) {
        let _ = if self.plays() { self.0.player.Pause() } else { self.0.player.Play() };
    }

    pub fn stop(&self) {
        *self.0.queue.lock().unwrap() = Queue::default();
        let _ = self.0.player.Pause();
        let _ = self.0.player.SetSource(None::<&IMediaPlaybackSource>);
    }

    /// Back to the start of the song, where it waits.
    pub fn rest(&self) {
        let _ = self.0.player.Pause();
        self.seek(0.0);
    }

    /// From 0 to 1.
    pub fn set_volume(&self, level: f32) {
        // Ears hear the lower half of the numbers as almost the same, so the knob turns more slowly there.
        let _ = self.0.player.SetVolume((level * level) as f64);
    }

    /// All songs, and the number of the one that is playing.
    pub fn queue(&self) -> (Vec<Track>, usize) {
        let q = self.0.queue.lock().unwrap();
        (q.tracks.clone(), q.at)
    }

    pub fn plays(&self) -> bool {
        let state = self.0.player.PlaybackSession().and_then(|s| s.PlaybackState());
        state.is_ok_and(|s| matches!(s, MediaPlaybackState::Playing | MediaPlaybackState::Opening | MediaPlaybackState::Buffering))
    }

    pub fn track(&self) -> Option<Track> {
        let q = self.0.queue.lock().unwrap();
        q.tracks.get(q.at).cloned()
    }

    /// How many songs come after this one.
    pub fn left(&self) -> usize {
        let q = self.0.queue.lock().unwrap();
        q.tracks.len().saturating_sub(q.at + 1)
    }

    pub fn error(&self) -> Option<String> {
        self.0.queue.lock().unwrap().error.clone()
    }

    pub fn counts(&self) -> u32 {
        self.0.counts.load(Ordering::Relaxed)
    }

    /// Where it is and how long the song is, in seconds.
    pub fn time(&self) -> (f32, f32) {
        let seconds = |t: Result<TimeSpan>| t.map_or(0.0, |t| t.Duration as f32 / 1e7);
        self.0.player.PlaybackSession().map_or((0.0, 0.0), |s| (seconds(s.Position()), seconds(s.NaturalDuration())))
    }

    pub fn seek(&self, to: f32) {
        let _ = self.0.player.PlaybackSession().and_then(|s| s.SetPosition(TimeSpan { Duration: (to as f64 * 1e7) as i64 }));
    }
}
