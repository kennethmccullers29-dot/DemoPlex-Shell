//! New mail, as Windows announces it. No account and no password is needed, for the mail program of the user has them:
//! it shows a notification for each new letter, and this reads those. Nothing of it is written anywhere.

use std::collections::HashMap;

use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Access};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
use windows::core::{PCWSTR, PWSTR, Result, w};

use crate::apps;

/// As many as the tile of 2002 had.
pub const MOST: usize = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    /// The number of its notification.
    pub id: u32,
    pub from: String,
    pub subject: String,
    /// It is still among the notifications.
    pub new: bool,
    /// When it came.
    pub at: i64,
}

/// Whether this program sends mail notifications. `usual` is the one that opens mail addresses.
pub fn is_mail(id: &str, usual: Option<&str>) -> bool {
    let id = id.to_lowercase();
    usual.is_some_and(|u| u.eq_ignore_ascii_case(&id)) || ["outlook", "windowscommunicationsapps", "thunderbird", "emclient", "mailbird"].iter().any(|m| id.contains(m))
}

/// The newest first. Those whose notification is gone were read, or at least seen.
pub fn merge(before: &[Letter], now: Vec<Letter>) -> Vec<Letter> {
    let gone = before.iter().filter(|b| !now.iter().any(|n| n.id == b.id)).map(|b| Letter { new: false, ..b.clone() });
    let mut all: Vec<Letter> = gone.chain(now.iter().cloned()).collect();
    all.sort_by_key(|l| std::cmp::Reverse(l.at));
    all.truncate(MOST);
    all
}

/// What Windows opens mail addresses with.
fn usual(what: ASSOCSTR) -> Option<String> {
    let (mut text, mut n) = ([0u16; 1024], 1024);
    // SAFETY: `n` is the size of the buffer, and becomes the length of the text with its zero.
    unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, what, w!("mailto"), PCWSTR::null(), Some(PWSTR(text.as_mut_ptr())), &mut n) }.ok().ok()?;
    let text = String::from_utf16_lossy(&text[..(n as usize).saturating_sub(1)]);
    (!text.is_empty()).then_some(text)
}

/// Opens the mail program.
pub fn open() {
    match (usual(ASSOCSTR_APPID), usual(ASSOCSTR_EXECUTABLE)) {
        (Some(id), _) => apps::start(&apps::App { name: "Mail".into(), id }),
        (_, Some(exe)) => apps::open(&exe),
        _ => apps::open("mailto:"),
    }
}

/// Changes whenever Windows writes down a notification, for reading them all takes long.
pub fn state() -> [Option<(std::time::SystemTime, u64)>; 2] {
    let folder = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Microsoft\\Windows\\Notifications");
    ["wpndatabase.db", "wpndatabase.db-wal"].map(|f| std::fs::metadata(folder.join(f)).ok().and_then(|m| Some((m.modified().ok()?, m.len()))))
}

/// What reads the notifications, or `None` if the user doesn't let programs see them.
pub fn listener() -> Option<UserNotificationListener> {
    let listener = UserNotificationListener::Current().ok()?;
    let access = match listener.GetAccessStatus().ok()? {
        Access::Unspecified => listener.RequestAccessAsync().ok()?.join().ok()?,
        known => known,
    };
    (access == Access::Allowed).then_some(listener)
}

/// On one line, with single spaces.
pub fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The texts of a notification. The first is its title.
pub fn texts(n: &UserNotification) -> Result<Vec<String>> {
    let texts = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?.GetTextElements()?;
    Ok(texts.into_iter().filter_map(|t| t.Text().ok()).map(|t| tidy(&t.to_string())).collect())
}

pub struct Box {
    listener: UserNotificationListener,
    usual: Option<String>,
    /// What each notification turned out to be, for finding that out takes long.
    known: HashMap<u32, Option<Letter>>,
}

impl Box {
    /// `None` if the user doesn't let programs see the notifications.
    pub fn new() -> Option<Box> {
        Some(Box { listener: listener()?, usual: usual(ASSOCSTR_APPID), known: HashMap::new() })
    }

    pub fn letters(&mut self) -> Result<Vec<Letter>> {
        let usual = self.usual.clone();
        let letter = |id: u32, n: &UserNotification| -> Option<Letter> {
            if !is_mail(&n.AppInfo().ok()?.AppUserModelId().ok()?.to_string(), usual.as_deref()) {
                return None;
            }
            let mut texts = texts(n).ok()?.into_iter();
            let from = texts.next()?;
            let subject = texts.next().filter(|s| !s.is_empty()).unwrap_or_else(|| from.clone());
            Some(Letter { id, from, subject, new: true, at: n.CreationTime().ok()?.UniversalTime })
        };
        let mut now = HashMap::new();
        for n in self.listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
            let id = n.Id()?;
            now.insert(id, self.known.remove(&id).unwrap_or_else(|| letter(id, &n)));
        }
        self.known = now;
        Ok(self.known.values().flatten().cloned().collect())
    }

    #[cfg(test)]
    pub fn taking(mut self, program: &str) -> Box {
        self.usual = Some(program.into());
        self
    }

    #[cfg(test)]
    pub fn programs(&self) -> Result<Vec<String>> {
        let all = self.listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
        Ok(all.into_iter().filter_map(|n| Some(n.AppInfo().ok()?.AppUserModelId().ok()?.to_string())).collect())
    }
}
