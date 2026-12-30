//! Balloons for messages of Fluxer, also while its window is closed. It has a connection of its own, as other messengers have in the
//! notification area. With "No more balloons from my Fluxer", there is none.

use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

use super::link::{self, News};
use super::state::{State, id};
use crate::balloons::Message;
use crate::{apps, pins};

const LOOK: Duration = Duration::from_secs(10);

/// Whether the user can be disturbed now: no game or film fills the screen, and my Fluxer isn't what they look at.
fn may() -> bool {
    let mut title = [0u16; 32];
    // SAFETY: plain calls, and the buffer knows its size.
    let (state, long) = unsafe { (SHQueryUserNotificationState(), GetWindowTextW(GetForegroundWindow(), &mut title)) };
    state.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS) && String::from_utf16_lossy(&title[..long as usize]) != super::TITLE
}

/// Tells of each message that calls the user, for as long as the process runs.
pub fn watch(tell: impl Fn(Message)) {
    loop {
        if link::has_key() && !quiet() {
            follow(&tell, may, quiet, LOOK);
        }
        std::thread::sleep(LOOK);
    }
}

fn quiet() -> bool {
    pins::load().is_some_and(|p| p.is_quiet(apps::FLUXER))
}

/// Until the user signs out, or wants no more balloons.
pub fn follow(tell: &impl Fn(Message), may: fn() -> bool, quiet: fn() -> bool, look: Duration) {
    let (link, mut state, mut looked) = (link::start(None, false), State::default(), Instant::now());
    loop {
        match link.news.recv_timeout(look) {
            Ok(News::Event(kind, d)) => {
                state.take(&kind, &d, 0.0);
                if kind == "MESSAGE_CREATE"
                    && let Some((title, text)) = state.ring(&d)
                    && may()
                {
                    tell(Message { id: apps::FLUXER.into(), app: super::TITLE.into(), title, text, to: id(&d["channel_id"]) });
                }
            }
            Ok(News::Out(_)) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
        }
        if looked.elapsed() >= look {
            looked = Instant::now();
            if quiet() || !link::has_key() {
                return;
            }
        }
    }
}
