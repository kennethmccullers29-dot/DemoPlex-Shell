//! The connection to Fluxer, on threads of its own: signing in with a code, requests, and the socket through which it tells what happens.
//! After docs.fluxer.com. The key of the user is kept in the Credential Manager of Windows and goes only to the addresses that Fluxer names.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_glass::Waker;
use serde_json::{Value, json};

use super::state::{PAGE, Snow};
use crate::picture::{self, Picture};
use crate::post::{self, Account};
use crate::shell;
use crate::web::{self, Socket};

/// The name under which Windows keeps the key.
const KEY: &str = "Fluxer";
/// How often is asked whether the code was entered.
const LOOK: Duration = Duration::from_millis(2500);

pub enum News {
    /// What to enter, the page for that, and for how many seconds it is valid.
    Code(String, String, f64),
    /// The key is there. Pictures come from this address.
    In(String),
    /// There is no key any more, and why.
    Out(String),
    Event(String, Value),
    /// The connection is lost, or it is back.
    Trouble(Option<String>),
    Page(Snow, Option<Snow>, Result<Value, String>),
    Picture(String, Option<Picture>),
    /// A private channel to go to.
    Opened(Value),
    /// Something the user wanted didn't work.
    Failed(String),
    /// This was not sent, and why.
    Unsent(Draft, String),
    /// The files were read and sent.
    Sent,
    /// What an invite leads to.
    Invite(String, Value),
    /// The user is in this community now.
    Joined(Snow),
    /// Threads of a channel, or posts of a forum, from this one on.
    Posts(Snow, Option<Snow>, usize, Result<Value, String>),
    /// The thread that the user began is there, or why it isn't.
    Began(Value),
    NotBegun(String),
}

/// What the user wrote.
#[derive(Clone, Default, Debug)]
pub struct Draft {
    pub channel: Snow,
    pub text: String,
    /// The message it answers, or the own one that it replaces.
    pub reply: Option<Snow>,
    pub change: Option<Snow>,
    pub files: Vec<PathBuf>,
}

/// A thread that the user begins, or a post in a forum.
pub struct Begin {
    pub name: String,
    /// The channel with its kind, and what is written first.
    pub kind: i64,
    pub draft: Draft,
    /// The message it is about.
    pub from: Option<Snow>,
    pub labels: Vec<Snow>,
}

pub enum Ask {
    /// The channel, a label they shall have, and how many are here already.
    Posts(Snow, Option<Snow>, usize),
    Begin(Begin),
    /// Joins a thread, or leaves it.
    Thread(Snow, bool),
    /// Forums and threads, with the newest message of each.
    ReadAll(Vec<(Snow, Snow)>),
    Page(Snow, Option<Snow>),
    Send(Draft),
    Delete(Snow, Snow),
    /// Where an invite leads, and going there.
    Invite(String),
    Join(String),
    /// The name and the number of someone who shall be asked to be a friend.
    Friend(String, String),
    /// The channel, the message, the emoji, and whether it is added.
    React(Snow, Snow, String, bool),
    Typing(Snow),
    Read(Snow, Snow),
    Open(Snow),
    /// Someone who asked to be a friend, and whether that is wanted.
    Befriend(Snow, bool),
    SignOut,
}

enum Come {
    Got(u32, Value),
    Shut(u32, u16),
    Say(Value),
    Stop,
}

/// Ends the threads when it is dropped.
pub struct Link {
    pub news: Receiver<News>,
    pub asks: Sender<Ask>,
    pub pictures: Sender<String>,
    live: Sender<Come>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.live.send(Come::Stop);
    }
}

#[derive(Clone)]
struct Tell(Sender<News>, Option<Waker>);

impl Tell {
    fn say(&self, n: News) -> bool {
        let heard = self.0.send(n).is_ok();
        if let Some(w) = &self.1 {
            w.wake();
        }
        heard
    }
}

/// The addresses that Fluxer names.
#[derive(Clone, Default)]
struct Places {
    api: String,
    gateway: String,
    media: String,
    page: String,
}

/// The pretend server of the tests.
#[cfg(test)]
pub static PRETEND: Mutex<Option<u16>> = Mutex::new(None);

fn home() -> String {
    #[cfg(test)]
    return format!("http://127.0.0.1:{}", PRETEND.lock().unwrap().expect("a pretend server"));
    #[cfg(not(test))]
    "https://fluxer.com".into()
}

pub fn has_key() -> bool {
    post::secret(KEY).is_some()
}

/// Asks the server, and once more if it wants a pause or can't be reached.
fn request(places: &Places, key: &str, method: &str, path: &str, body: Option<&Value>) -> Result<Value, (u16, String)> {
    let text = body.map(Value::to_string).unwrap_or_default();
    request_with(places, key, method, path, if body.is_some() { "application/json" } else { "" }, text.as_bytes())
}

fn request_with(places: &Places, key: &str, method: &str, path: &str, kind: &str, body: &[u8]) -> Result<Value, (u16, String)> {
    let mut headers = String::new();
    if !key.is_empty() {
        // Without the second one, Fluxer keeps threads and forums to itself.
        headers += &format!("Authorization: {key}\r\nX-Fluxer-Features: channel_threads\r\n");
    }
    if !kind.is_empty() {
        headers += &format!("Content-Type: {kind}\r\n");
    }
    let mut again = true;
    loop {
        let a = match web::ask(method, &format!("{}{path}", places.api), &headers, body, 32 << 20) {
            Ok(a) => a,
            Err(_) if again => {
                again = false;
                std::thread::sleep(Duration::from_millis(600));
                continue;
            }
            Err(e) => return Err((0, e)),
        };
        let v: Value = serde_json::from_slice(&a.body).unwrap_or(Value::Null);
        if (200..300).contains(&a.status) {
            return Ok(v);
        }
        let wait = a.wait.unwrap_or(0).max(v["retry_after"].as_f64().unwrap_or(0.0).ceil() as u32);
        if matches!(a.status, 429 | 503) && again && wait <= 5 {
            again = false;
            std::thread::sleep(Duration::from_secs(wait.max(1) as u64));
            continue;
        }
        let said = post::one_line(v["message"].as_str().unwrap_or_default());
        return Err((
            a.status,
            match a.status {
                429 => format!("Fluxer wants a pause of {} seconds.", wait.max(1)),
                _ if said.is_empty() => format!("Fluxer gave the answer {}.", a.status),
                _ => said,
            },
        ));
    }
}

fn discover(home: &str) -> Result<Places, String> {
    let a = web::ask("GET", &format!("{home}/.well-known/fluxer"), "", &[], 4 << 20)?;
    let v: Value = serde_json::from_slice(&a.body).map_err(|_| format!("Fluxer gave the answer {}.", a.status))?;
    let at = |name: &str| v["endpoints"][name].as_str().unwrap_or_default().trim_end_matches('/').to_string();
    let p = Places { api: at("api_public"), gateway: at("gateway"), media: at("media"), page: at("webapp") };
    if [&p.api, &p.gateway, &p.media, &p.page].iter().any(|a| a.is_empty()) { Err("Fluxer doesn\u{2019}t name its addresses.".into()) } else { Ok(p) }
}

/// Gets a key with a code that the user enters where they are signed in. No password is asked for here.
fn sign_in(places: &Places, tell: &Tell, stop: &Receiver<Come>) -> Result<Account, String> {
    let begin = request(places, "", "POST", "/v1/auth/handoff/initiate", Some(&json!({}))).map_err(|e| e.1)?;
    let (Some(code), Some(secret)) = (begin["code"].as_str(), begin["poll_secret"].as_str()) else { return Err("Fluxer gave no code.".into()) };
    let plain: String = code.chars().filter(char::is_ascii_alphanumeric).collect();
    if plain.is_empty() {
        return Err("Fluxer gave no code.".into());
    }
    let until = Instant::now() + Duration::from_secs(300);
    tell.say(News::Code(plain.clone(), format!("{}/login?handoff=1", places.page), 300.0));
    let (path, body) = (format!("/v1/auth/handoff/{plain}"), json!({"poll_secret": secret}));
    while Instant::now() < until {
        if !matches!(stop.recv_timeout(LOOK), Err(RecvTimeoutError::Timeout)) {
            let _ = request(places, "", "DELETE", &path, Some(&body));
            return Err(String::new());
        }
        let now = match request(places, "", "POST", &format!("{path}/status"), Some(&body)) {
            Ok(v) => v,
            // The next look may go well.
            Err((0 | 429 | 500.., _)) => continue,
            Err((_, e)) => return Err(e),
        };
        match now["status"].as_str() {
            Some("completed") => {
                let Some(key) = now["token"].as_str().filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic())) else { return Err("Fluxer gave no key.".into()) };
                return Ok(Account { address: post::one_line(now["user"]["username"].as_str().unwrap_or_default()), password: key.into() });
            }
            Some("denied") => return Err("Signing in was declined.".into()),
            Some("expired") => break,
            _ => {}
        }
    }
    Err("The code is not valid any more.".into())
}

/// The form in which files go with a message.
fn form(message: &Value, files: &[(String, String, Vec<u8>)], edge: &str) -> Vec<u8> {
    let mut all = format!("--{edge}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{message}\r\n").into_bytes();
    for (n, (name, kind, data)) in files.iter().enumerate() {
        all.extend(format!("--{edge}\r\nContent-Disposition: form-data; name=\"files[{n}]\"; filename=\"{name}\"\r\nContent-Type: {kind}\r\n\r\n").bytes());
        all.extend(data);
        all.extend(b"\r\n");
    }
    all.extend(format!("--{edge}--\r\n").bytes());
    all
}

/// The name of a file without what would end it in the form.
fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_control() || c == '"' || c == '\\' { '_' } else { c }).collect()
}

/// Sends files with a message, which is this part of the body.
fn post_files(places: &Places, key: &str, path: &str, mut body: Value, files: &[PathBuf], message: fn(&mut Value) -> &mut Value) -> Result<Value, (u16, String)> {
    let read = |p: &PathBuf| Ok((file_name(p), shell::mime(p), std::fs::read(p).map_err(|e| (0, format!("{} can\u{2019}t be read: {e}.", file_name(p))))?));
    let files = files.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    message(&mut body)["attachments"] = files.iter().enumerate().map(|(n, f)| json!({"id": n, "filename": f.0})).collect();
    let edge = format!("LongDays{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    request_with(places, key, "POST", path, &format!("multipart/form-data; boundary={edge}"), &form(&body, &files, &edge))
}

/// Begins a thread. In a forum the first message belongs to it, elsewhere it is sent after that.
fn begin(places: &Places, key: &str, b: Begin, tell: &Tell) {
    let (c, forum) = (b.draft.channel, super::state::is_forum(b.kind));
    let path = format!("/v1/channels/{c}/threads");
    let got = if let Some(m) = b.from {
        request(places, key, "POST", &format!("/v1/channels/{c}/messages/{m}/threads"), Some(&json!({"name": b.name})))
    } else if forum {
        let labels: Vec<String> = b.labels.iter().map(Snow::to_string).collect();
        let body = json!({"name": b.name, "applied_tags": labels, "message": {"content": b.draft.text}});
        if b.draft.files.is_empty() { request(places, key, "POST", &path, Some(&body)) } else { post_files(places, key, &path, body, &b.draft.files, |b| &mut b["message"]) }
    } else {
        // In a channel with announcements, threads are of another kind.
        request(places, key, "POST", &path, Some(&json!({"name": b.name, "type": if b.kind == 5 { 10 } else { 11 }})))
    };
    match got {
        Ok(v) => {
            let channel = super::state::id(&v["id"]);
            tell.say(News::Began(v));
            if !forum && !(b.draft.text.is_empty() && b.draft.files.is_empty()) {
                send(places, key, Draft { channel, ..b.draft }, tell);
            }
        }
        Err((_, e)) => _ = tell.say(News::NotBegun(e)),
    }
}

/// Threads of a channel, those with the newest messages first.
fn posts(places: &Places, key: &str, c: Snow, label: Option<Snow>, from: usize) -> Result<Value, String> {
    let label = label.map(|l| format!("&tag={l}")).unwrap_or_default();
    let mut tries = 0;
    loop {
        match request(places, key, "GET", &format!("/v1/channels/{c}/threads/search?limit=25&offset={from}{label}"), None) {
            Ok(v) if v["code"] == "SEARCH_INDEX_NOT_READY" => {
                tries += 1;
                if tries > 4 {
                    return Err("Fluxer is still putting them in order. Try again in a moment.".into());
                }
                std::thread::sleep(Duration::from_secs(v["retry_after"].as_u64().unwrap_or(2).clamp(1, 5)));
            }
            // The search can be turned off. Those that are in use are known without it, and these are the others.
            Err((403, _)) if from == 0 => {
                let mut v = request(places, key, "GET", &format!("/v1/channels/{c}/threads/archived/public?limit=50"), None).map_err(|e| e.1)?;
                v["has_more"] = false.into();
                return Ok(v);
            }
            got => return got.map_err(|e| e.1),
        }
    }
}

/// Sends what the user wrote, or puts it in the place of a message.
fn send(places: &Places, key: &str, draft: Draft, tell: &Tell) -> Option<u16> {
    let c = draft.channel;
    let path = format!("/v1/channels/{c}/messages");
    // With its own number, a message that is sent again after an error arrives only once.
    let own = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos().to_string();
    let mut body = json!({"content": draft.text, "nonce": own});
    if let Some(m) = draft.reply {
        body["message_reference"] = json!({"message_id": m.to_string()});
    }
    let got = if let Some(m) = draft.change {
        request(places, key, "PATCH", &format!("{path}/{m}"), Some(&json!({"content": draft.text})))
    } else if draft.files.is_empty() {
        request(places, key, "POST", &path, Some(&body))
    } else {
        post_files(places, key, &path, body, &draft.files, |b| b)
    };
    if !draft.files.is_empty() {
        tell.say(News::Sent);
    }
    match got {
        Ok(mut m) => {
            // The same comes through the socket, but that may be broken.
            m["channel_id"] = c.to_string().into();
            tell.say(News::Event(if draft.change.is_some() { "MESSAGE_UPDATE" } else { "SENT" }.into(), m));
            None
        }
        Err((status, e)) => {
            tell.say(News::Unsent(draft, e));
            Some(status)
        }
    }
}

/// Connects with the key that is kept, or signs in, if the user wants that now.
pub fn start(waker: Option<Waker>, asks_user: bool) -> Link {
    let (to, news) = channel();
    let (asks, asked) = channel();
    let (pictures, wanted) = channel::<String>();
    let (live, from) = channel();
    let (tell, back) = (Tell(to, waker), live.clone());
    std::thread::spawn(move || {
        let kept = post::secret(KEY);
        let mut tries = 0;
        let places = loop {
            match discover(&home()) {
                Ok(p) => break p,
                Err(e) if kept.is_none() => {
                tell.say(News::Out(e));
                return;
            }
                Err(e) => {
                    if !tell.say(News::Trouble(Some(e))) || !pause(&from, &mut tries) {
                        return;
                    }
                }
            }
        };
        let new = kept.is_none();
        if new && !asks_user {
            tell.say(News::Out(String::new()));
            return;
        }
        let account = match kept.map_or_else(|| sign_in(&places, &tell, &from), Ok) {
            Ok(a) => a,
            Err(e) => {
                tell.say(News::Out(e));
                return;
            }
        };
        if new && let Err(e) = post::keep_secret(KEY, &account) {
            eprintln!("can't keep the key: {e}");
            tell.say(News::Failed("Windows doesn\u{2019}t keep the sign-in, so it is needed again next time.".into()));
        }
        tell.say(News::In(places.media.clone()));
        let key = account.password;
        {
            let (places, tell, key, live) = (places.clone(), tell.clone(), key.clone(), back.clone());
            std::thread::spawn(move || {
                for a in asked {
                    if !answer(&places, &key, a, &tell) {
                        let _ = live.send(Come::Stop);
                        break;
                    }
                }
            });
        }
        let wanted = Arc::new(Mutex::new(wanted));
        for _ in 0..3 {
            let (wanted, tell) = (wanted.clone(), tell.clone());
            std::thread::spawn(move || {
                loop {
                    let Ok(url) = wanted.lock().unwrap().recv() else { break };
                    let p = web::ask("GET", &url, "", &[], 12 << 20).ok().filter(|a| a.status == 200).and_then(|a| picture::from_png(&a.body).ok());
                    if !tell.say(News::Picture(url, p)) {
                        break;
                    }
                }
            });
        }
        listen(&places, &key, &tell, &back, &from);
    });
    Link { news, asks, pictures, live }
}

/// The key is not valid any more.
fn lost(tell: &Tell, key: &str, why: &str) {
    // The user may have signed in anew in the meantime.
    if post::secret(KEY).is_some_and(|a| a.password == key) {
        post::forget_secret(KEY);
    }
    tell.say(News::Out(why.into()));
}

/// Says to Fluxer that this program knows threads and forums.
const THREADS: u32 = 1 << 2;

const ELSEWHERE: &str = "This computer was signed out of Fluxer.";

/// Does what the user wants. Returns whether the key is still valid.
fn answer(places: &Places, key: &str, a: Ask, tell: &Tell) -> bool {
    let ask = |method: &str, path: &str, body: Option<Value>| request(places, key, method, path, body.as_ref());
    let failed = match a {
        Ask::Page(c, before) => {
            let older = before.map(|b| format!("&before={b}")).unwrap_or_default();
            let got = ask("GET", &format!("/v1/channels/{c}/messages?limit={PAGE}{older}"), None);
            let status = got.as_ref().err().map(|e| e.0);
            tell.say(News::Page(c, before, got.map_err(|e| e.1)));
            status
        }
        Ask::Send(draft) if draft.files.is_empty() => send(places, key, draft, tell),
        Ask::Send(draft) => {
            // Everything else goes on in the meantime.
            let (places, key, tell) = (places.clone(), key.to_string(), tell.clone());
            std::thread::spawn(move || send(&places, &key, draft, &tell));
            None
        }
        Ask::Begin(b) => {
            let (places, key, tell) = (places.clone(), key.to_string(), tell.clone());
            std::thread::spawn(move || begin(&places, &key, b, &tell));
            None
        }
        Ask::Posts(c, label, from) => {
            let (places, key, tell) = (places.clone(), key.to_string(), tell.clone());
            std::thread::spawn(move || tell.say(News::Posts(c, label, from, posts(&places, &key, c, label, from))));
            None
        }
        Ask::Thread(c, join) => told(ask(if join { "PUT" } else { "DELETE" }, &format!("/v1/channels/{c}/thread-members/@me"), None), tell),
        Ask::ReadAll(all) => all
            .chunks(100)
            .map(|some| {
                let some: Value = some.iter().map(|(c, m)| json!({"channel_id": c.to_string(), "message_id": m.to_string()})).collect();
                ask("POST", "/v1/read-states/ack-bulk", Some(json!({"read_states": some}))).err().map(|e| e.0)
            })
            .fold(None, Option::or),
        Ask::React(c, m, emoji, add) => {
            let path = format!("/v1/channels/{c}/messages/{m}/reactions/{emoji}/@me");
            told(ask(if add { "PUT" } else { "DELETE" }, &path, None), tell)
        }
        Ask::Typing(c) => ask("POST", &format!("/v1/channels/{c}/typing"), None).err().map(|e| e.0),
        Ask::Read(c, m) => ask("POST", &format!("/v1/channels/{c}/messages/{m}/ack"), Some(json!({}))).err().map(|e| e.0),
        Ask::Open(who) => match ask("POST", "/v1/users/@me/channels", Some(json!({"recipient_id": who.to_string()}))) {
            Ok(c) => {
                tell.say(News::Opened(c));
                None
            }
            e => told(e, tell),
        },
        Ask::Delete(c, m) => told(ask("DELETE", &format!("/v1/channels/{c}/messages/{m}"), None), tell),
        Ask::Invite(code) => match ask("GET", &format!("/v1/invites/{code}"), None) {
            Ok(v) => {
                tell.say(News::Invite(code, v));
                None
            }
            Err((404, _)) => {
                tell.say(News::Failed("There is no such invite, or it has ended. For a friend, write the number too, as in Marco#0001.".into()));
                None
            }
            e => told(e, tell),
        },
        Ask::Join(code) => match ask("POST", &format!("/v1/invites/{code}"), None) {
            Ok(v) => {
                tell.say(News::Joined(super::state::id(&v["guild"]["id"])));
                None
            }
            e => told(e, tell),
        },
        Ask::Friend(name, number) => match ask("POST", "/v1/users/@me/relationships", Some(json!({"username": name, "discriminator": number}))) {
            Ok(r) => {
                tell.say(News::Event("RELATIONSHIP_ADD".into(), r));
                tell.say(News::Failed(format!("{name} was asked to be your friend.")));
                None
            }
            e => told(e, tell),
        },
        Ask::Befriend(who, yes) => told(ask(if yes { "PUT" } else { "DELETE" }, &format!("/v1/users/@me/relationships/{who}"), yes.then(|| json!({}))), tell),
        Ask::SignOut => {
            // Without a connection, the key is only forgotten here.
            let why = if ask("POST", "/v1/auth/logout", None).is_ok() { "" } else { "Signed out here, but Fluxer wasn\u{2019}t reached. Remove this computer in Fluxer too, under User Settings, Devices." };
            lost(tell, key, why);
            return false;
        }
    };
    if failed == Some(401) {
        lost(tell, key, ELSEWHERE);
        return false;
    }
    true
}

fn told(r: Result<Value, (u16, String)>, tell: &Tell) -> Option<u16> {
    let (status, e) = r.err()?;
    tell.say(News::Failed(e));
    Some(status)
}

/// Waits longer each time, up to a minute. Returns `false` if the window was closed.
fn pause(from: &Receiver<Come>, tries: &mut u32) -> bool {
    let part = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_millis() as u64;
    let until = Instant::now() + Duration::from_millis((1000 << (*tries).min(6)).min(60_000) + part);
    *tries += 1;
    loop {
        match from.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) | Ok(Come::Stop) => return false,
            Ok(_) => {}
        }
    }
}

/// Follows what happens, and connects again whenever that breaks.
fn listen(places: &Places, key: &str, tell: &Tell, to: &Sender<Come>, from: &Receiver<Come>) {
    let url = format!("{}{}v=1&encoding=json", places.gateway, if places.gateway.contains('?') { '&' } else { '?' });
    // With these, Fluxer goes on where a broken connection ended.
    let mut session: Option<String> = None;
    let mut seq: Option<u64> = None;
    let (mut tries, mut count) = (0, 0);
    loop {
        count += 1;
        let code = match Socket::open(&url) {
            Err(e) => {
                tell.say(News::Trouble(Some(e)));
                0
            }
            Ok(s) => {
                let s = Arc::new(s);
                {
                    let (s, to) = (s.clone(), to.clone());
                    std::thread::spawn(move || {
                        loop {
                            let next = match s.receive() {
                                Ok(b) => serde_json::from_slice(&b).map_or(Come::Shut(count, 0), |v| Come::Got(count, v)),
                                Err(code) => Come::Shut(count, code),
                            };
                            let end = matches!(next, Come::Shut(..));
                            if to.send(next).is_err() || end {
                                break;
                            }
                        }
                    });
                }
                let hello = |session: &Option<String>, seq: Option<u64>| {
                    let v = match session {
                        Some(id) => json!({"op": 6, "d": {"token": key, "session_id": id, "seq": seq}}),
                        None => json!({"op": 2, "d": {"token": key, "properties": {"os": "Windows", "browser": "Unofficial Client", "device": "desktop"}, "flags": THREADS}}),
                    };
                    s.send(&v.to_string())
                };
                let (mut beat, mut heard, mut ready) = (None, true, false);
                let mut next = Instant::now() + Duration::from_secs(30);
                let code = loop {
                    match from.recv_timeout(next.saturating_duration_since(Instant::now())) {
                        Err(RecvTimeoutError::Timeout) => {
                            let Some(b) = beat.filter(|_| heard) else { break 0 };
                            heard = false;
                            next = Instant::now() + b;
                            s.send(&json!({"op": 1, "d": seq}).to_string());
                        }
                        Err(RecvTimeoutError::Disconnected) | Ok(Come::Stop) => return s.end(1000),
                        Ok(Come::Say(v)) if ready => _ = s.send(&v.to_string()),
                        Ok(Come::Shut(n, code)) if n == count => break code,
                        Ok(Come::Got(n, mut v)) if n == count => match v["op"].as_u64() {
                            Some(10) => {
                                let every = Duration::from_millis(v["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250).clamp(1000, 60_000));
                                beat = Some(every);
                                next = Instant::now() + every;
                                hello(&session, seq);
                            }
                            Some(1) => _ = s.send(&json!({"op": 1, "d": seq}).to_string()),
                            Some(11) => heard = true,
                            Some(7) => break 4000,
                            Some(9) => {
                                (session, seq, ready) = (None, None, false);
                                if !pause(from, &mut tries) {
                                    return s.end(1000);
                                }
                                hello(&session, seq);
                            }
                            Some(0) => {
                                let kind = v["t"].as_str().unwrap_or_default().to_string();
                                if kind == "READY" {
                                    session = v["d"]["session_id"].as_str().map(Into::into);
                                }
                                if kind == "READY" || kind == "RESUMED" {
                                    (ready, tries) = (true, 0);
                                    tell.say(News::Trouble(None));
                                }
                                if !tell.say(News::Event(kind, v["d"].take())) {
                                    return s.end(1000);
                                }
                                seq = v["s"].as_u64().or(seq);
                            }
                            _ => {}
                        },
                        // Something of an older connection, or said too early.
                        Ok(_) => {}
                    }
                };
                // With another number than 1000, the session stays for a minute.
                s.end(4000);
                code
            }
        };
        match code {
            // The session may be the reason. If the next try without it fails too, it is the key.
            4004 if session.is_none() => return lost(tell, key, ELSEWHERE),
            4004 | 4007 => (session, seq) = (None, None),
            4010..=4012 => {
                tell.say(News::Trouble(Some("Fluxer has changed, and this program needs an update.".into())));
                return;
            }
            4008 => tries = tries.max(5),
            _ => {}
        }
        if code != 4000 {
            tell.say(News::Trouble(Some("The connection to Fluxer is lost.".into())));
        }
        if !pause(from, &mut tries) {
            return;
        }
    }
}

impl Link {
    /// Tells Fluxer which channel is open, for only then it sends all that happens there, who writes, and the members.
    pub fn look(&self, guild: Snow, channel: Snow) {
        let mut lists = json!({});
        lists[channel.to_string()] = json!([[0, 99]]);
        let mut all = json!({});
        all[guild.to_string()] = json!({"active": true, "typing": true, "threads": true, "member_list_channels": lists});
        let _ = self.live.send(Come::Say(json!({"op": 14, "d": {"subscriptions": all}})));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_files_into_a_form() {
        let all = form(&json!({"content": "x"}), &[("a.txt".into(), "text/plain".into(), b"one".to_vec())], "edge");
        let want = "--edge\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{\"content\":\"x\"}\r\n--edge\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\none\r\n--edge--\r\n";
        assert_eq!(String::from_utf8(all).unwrap(), want);
        assert_eq!(file_name(Path::new("C:/x/a\"b.txt")), "a_b.txt");
    }

    /// Asks the real Fluxer for a code, looks whether it was entered, and gives it back. Nobody is signed in.
    #[test]
    #[ignore = "needs the internet"]
    fn fluxer_answers() {
        let p = discover("https://fluxer.com").unwrap();
        assert!([&p.api, &p.media, &p.page].iter().all(|a| a.starts_with("https://")) && p.gateway.starts_with("wss://"));
        let begin = request(&p, "", "POST", "/v1/auth/handoff/initiate", Some(&json!({}))).unwrap();
        let (code, secret) = (begin["code"].as_str().unwrap().replace('-', ""), json!({"poll_secret": begin["poll_secret"].as_str().unwrap()}));
        assert_eq!((code.len(), begin["return_method"].as_str()), (12, Some("code")));
        let now = request(&p, "", "POST", &format!("/v1/auth/handoff/{code}/status"), Some(&secret)).unwrap();
        assert_eq!(now["status"], "pending");
        request(&p, "", "DELETE", &format!("/v1/auth/handoff/{code}"), Some(&secret)).unwrap();
        let now = request(&p, "", "POST", &format!("/v1/auth/handoff/{code}/status"), Some(&secret)).unwrap();
        assert_ne!(now["status"], "completed");
        let s = Socket::open(&format!("{}?v=1&encoding=json", p.gateway)).unwrap();
        let hello: Value = serde_json::from_slice(&s.receive().unwrap()).unwrap();
        assert!(hello["op"] == 10 && hello["d"]["heartbeat_interval"].as_u64().unwrap() > 1000);
        s.end(1000);
        assert!(s.receive().is_err());
        // What needs a key is refused without one, with a sentence for the user.
        assert_eq!(request(&p, "", "GET", "/v1/users/@me/channels", None).unwrap_err().0, 401);
    }
}
