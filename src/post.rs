//! The mail of the user, read from Gmail with IMAP. The connection is encrypted by Windows, which also checks that it
//! really is Gmail. The app password is kept in the Credential Manager of Windows, and mail is only held in memory.

use std::fmt::Display;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use mail_parser::MessageParser;
use schannel::schannel_cred::{Direction, SchannelCred};
use schannel::tls_stream::{self, HandshakeError};
use windows::Win32::Security::Credentials::*;
use windows::core::{HSTRING, PWSTR};

use crate::mail::{self, Letter};
use crate::shelf;

pub const HOST: &str = "imap.gmail.com";
/// Gmail takes no letter that is longer, with all that is attached.
const WHOLE: usize = 40_000_000;
pub const INBOX: &str = "INBOX";
/// So many letters are listed at first, and more each time the user asks for older ones.
pub const PAGE: usize = 200;
/// Of a longer letter, only the beginning is read. What is cut off are attachments, for they come last.
const MOST: usize = 3_000_000;
/// No letter is that long, but a page that shows all of it would be slow.
const MOST_TEXT: usize = 60_000;
const LOOK: Duration = Duration::from_secs(15);

/// Has no `Debug`, so that the password is never printed.
#[derive(Clone)]
pub struct Account {
    pub address: String,
    pub password: String,
}

/// The name of the login for Gmail, in the credentials of Windows.
const MAIL: &str = "Mail";

fn kept(app: &str, what: &str) -> HSTRING {
    // Tests run side by side, and must not see what is really kept.
    if cfg!(test) { format!("{app} {what} Test {}", std::process::id()).into() } else { format!("{app} {what}").into() }
}

/// Moves the logins that were kept under the old name of this program. One that is there under the new name stays.
pub fn move_in() {
    for what in [MAIL, "Fluxer"] {
        let (old, new) = (kept(shelf::OLD_NAME, what), kept(shelf::NAME, what));
        if let Some(a) = read(&old)
            && (read(&new).is_some() || write(&new, &a).is_ok())
        {
            delete(&old);
        }
    }
}

pub fn account() -> Option<Account> {
    secret(MAIL)
}

pub fn keep(a: &Account) -> windows::core::Result<()> {
    keep_secret(MAIL, a)
}

pub fn forget() {
    forget_secret(MAIL);
}

/// Reads a login that Windows keeps encrypted for this user.
pub fn secret(what: &str) -> Option<Account> {
    read(&kept(shelf::NAME, what))
}

fn read(name: &HSTRING) -> Option<Account> {
    let mut found = std::ptr::null_mut();
    // SAFETY: Windows gives a credential that lives until `CredFree`, and what is in it is copied before.
    unsafe {
        CredReadW(name, CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let c = &*found;
        let password = if c.CredentialBlobSize == 0 { &[][..] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize) };
        let account = Account { address: c.UserName.to_string().unwrap_or_default(), password: String::from_utf8_lossy(password).into_owned() };
        CredFree(found as _);
        Some(account)
    }
}

pub fn keep_secret(what: &str, a: &Account) -> windows::core::Result<()> {
    write(&kept(shelf::NAME, what), a)
}

fn write(name: &HSTRING, a: &Account) -> windows::core::Result<()> {
    let (user, mut password) = (HSTRING::from(&a.address), a.password.clone().into_bytes());
    let c = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr() as _),
        CredentialBlobSize: password.len() as u32,
        CredentialBlob: password.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_ptr() as _),
        ..Default::default()
    };
    // SAFETY: all texts live until the call returns, which only reads them.
    unsafe { CredWriteW(&c, 0) }
}

pub fn forget_secret(what: &str) {
    delete(&kept(shelf::NAME, what));
}

fn delete(name: &HSTRING) {
    // SAFETY: a plain call. It fails if there is none.
    let _ = unsafe { CredDeleteW(name, CRED_TYPE_GENERIC, None) };
}

#[derive(Debug)]
pub enum Fail {
    /// Gmail doesn't know this address with this password.
    Login,
    /// Gmail doesn't do what it was asked.
    No(String),
    Net(String),
}

pub fn net(e: impl Display) -> Fail {
    Fail::Net(e.to_string())
}

pub trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

pub struct Session {
    io: BufReader<Box<dyn Wire>>,
    count: u32,
    /// The folder that is open.
    open: String,
    letters: u32,
    /// Letters came or went since they were last listed.
    changed: bool,
}

/// The pretend server of the tests.
#[cfg(test)]
pub static PRETEND: std::sync::Mutex<Option<u16>> = std::sync::Mutex::new(None);

pub fn connect(a: &Account) -> Result<Session, Fail> {
    #[cfg(test)]
    return Session::over(Box::new(TcpStream::connect(("127.0.0.1", PRETEND.lock().unwrap().expect("a pretend server"))).map_err(net)?), a);
    #[cfg(not(test))]
    Session::over(encrypted(HOST, 993)?, a)
}

/// A connection to Gmail. It fails if Windows doesn't trust the certificate, or if that is not for Gmail.
pub fn encrypted(host: &str, port: u16) -> Result<Box<dyn Wire>, Fail> {
    let mut last = net("the address of Gmail was not found");
    for to in (host, port).to_socket_addrs().map_err(net)? {
        let tcp = match TcpStream::connect_timeout(&to, Duration::from_secs(5)) {
            Ok(tcp) => tcp,
            Err(e) => {
                last = net(e);
                continue;
            }
        };
        // After the computer slept, nobody answers any more.
        // Taking a letter with files can last longer.
        let wait = Some(Duration::from_secs(if host == HOST { 30 } else { 120 }));
        tcp.set_read_timeout(wait).map_err(net)?;
        tcp.set_write_timeout(wait).map_err(net)?;
        let cred = SchannelCred::builder().acquire(Direction::Outbound).map_err(net)?;
        return match tls_stream::Builder::new().domain(host).connect(cred, tcp) {
            Ok(tls) => Ok(Box::new(tls)),
            Err(HandshakeError::Failure(e)) => Err(net(e)),
            Err(HandshakeError::Interrupted(_)) => Err(net("Gmail didn\u{2019}t answer")),
        };
    }
    Err(last)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    /// As the server calls it.
    pub name: String,
    pub title: String,
    /// Those with a known use come first.
    rank: usize,
}

impl Folder {
    pub const SENT: usize = 1;
    pub const DRAFTS: usize = 2;
    pub const TRASH: usize = 3;
    pub const JUNK: usize = 4;

    pub fn is(&self, rank: usize) -> bool {
        self.rank == rank
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub uid: u32,
    pub from: String,
    pub address: String,
    /// Where an answer goes.
    pub reply: String,
    pub to: String,
    pub subject: String,
    /// Local time, in the 100 nanoseconds of Windows.
    pub at: u64,
    pub size: u64,
    pub new: bool,
    /// The number of the conversation in Gmail.
    pub thread: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    pub text: String,
    /// The names of what is attached.
    pub files: Vec<String>,
}

/// A part of an answer of the server.
#[derive(Debug, PartialEq)]
pub enum Item {
    Text(Vec<u8>),
    List(Vec<Item>),
}

impl Item {
    fn text(&self) -> String {
        if let Item::Text(t) = self { String::from_utf8_lossy(t).into_owned() } else { String::new() }
    }
}

/// How many bytes follow this line, if it says so at its end.
fn literal(line: &[u8]) -> Option<usize> {
    let line = line.trim_ascii_end().strip_suffix(b"}")?;
    let from = line.iter().rposition(|b| *b == b'{')?;
    std::str::from_utf8(&line[from + 1..]).ok()?.parse().ok()
}

/// Takes an answer apart, up to its end or the end of this list.
pub fn items(b: &[u8], at: &mut usize, deep: usize) -> Vec<Item> {
    let mut all = Vec::new();
    while let Some(c) = b.get(*at) {
        match c {
            b' ' | b'\r' | b'\n' => *at += 1,
            b')' => {
                *at += 1;
                break;
            }
            b'(' if deep < 20 => {
                *at += 1;
                all.push(Item::List(items(b, at, deep + 1)));
            }
            b'"' => {
                let mut text = Vec::new();
                *at += 1;
                while let Some(c) = b.get(*at).filter(|c| **c != b'"') {
                    *at += (*c == b'\\') as usize;
                    text.extend(b.get(*at));
                    *at += 1;
                }
                *at += 1;
                all.push(Item::Text(text));
            }
            b'{' => {
                let end = b[*at..].iter().position(|c| *c == b'\n').map_or(b.len(), |n| *at + n + 1);
                let n = literal(&b[*at..end]).unwrap_or(0).min(b.len() - end);
                all.push(Item::Text(b[end..end + n].into()));
                *at = end + n;
            }
            _ => {
                let (from, mut inside) = (*at, 0);
                while let Some(c) = b.get(*at) {
                    match c {
                        b'[' => inside += 1,
                        b']' => inside -= 1,
                        b'\r' | b'\n' => break,
                        b' ' | b'(' | b')' if inside <= 0 && *at > from => break,
                        _ => {}
                    }
                    *at += 1;
                }
                let text = &b[from..*at];
                all.push(Item::Text(if text == b"NIL" { Vec::new() } else { text.into() }));
            }
        }
    }
    all
}

/// The names of folders are in an encoding of their own.
pub fn folder_name(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('&') {
        out += before;
        let Some((code, more)) = after.split_once('-') else { return out + "&" + after };
        if code.is_empty() {
            out.push('&');
        }
        let (mut bits, mut n, mut units) = (0u32, 0, Vec::new());
        for c in code.bytes() {
            let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,".iter().position(|b| *b == c).unwrap_or(0);
            (bits, n) = (bits << 6 | v as u32, n + 6);
            if n >= 16 {
                n -= 16;
                units.push((bits >> n) as u16);
                bits &= (1 << n) - 1;
            }
        }
        out += &String::from_utf16_lossy(&units);
        rest = more;
    }
    out + rest
}

/// Signs that can't be seen, or turn around what follows them. Letters use them for hiding what they are.
pub fn hidden(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !hidden(*c)).take(500).collect()
}

/// The text of a letter without the empty space that many have.
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut empty = 0;
    for line in text.lines() {
        let line: String = line.replace('\t', "    ").chars().filter(|c| !hidden(*c)).collect();
        let line = line.trim_end();
        empty = if line.trim().is_empty() { empty + 1 } else { 0 };
        if empty < 2 && !(empty == 1 && out.is_empty()) {
            out += line;
            out.push('\n');
        }
        if out.len() > MOST_TEXT {
            out += "\n\u{2026} This letter goes on. Open it in Gmail to see all of it.";
            break;
        }
    }
    out.trim_end().into()
}

/// What a letter says, and what is attached to it.
pub fn body(raw: &[u8]) -> Body {
    let Some(m) = MessageParser::default().parse(raw) else { return Body::default() };
    let text = m.text_bodies().collect::<Vec<_>>().join("\n");
    Body { text: clean(&text), files: m.attachments().filter_map(|a| a.attachment_name()).map(one_line).collect() }
}

/// From the parts of an answer about one letter.
pub fn head(parts: &[Item]) -> Option<Head> {
    let get = |name: &str| parts.chunks(2).find(|c| c[0].text().to_ascii_uppercase().starts_with(name)).and_then(|c| c.get(1));
    let word = |name: &str| get(name).map(Item::text).unwrap_or_default();
    let Some(Item::Text(fields)) = get("BODY[") else { return None };
    // The time at which Gmail got it, for the date in the letter can be anything.
    let mut raw = format!("Date: {}\r\n", word("INTERNALDATE").trim().replacen('-', " ", 2)).into_bytes();
    raw.extend(fields);
    raw.extend(b"\r\n\r\n");
    let m = MessageParser::default().parse(&raw)?;
    let from = m.from().and_then(|a| a.first());
    let address = one_line(from.and_then(|a| a.address()).unwrap_or_default());
    let name = |n: Option<&str>, address: &str| n.map(one_line).filter(|n| !n.is_empty()).unwrap_or_else(|| address.into());
    let to = m.to().map(|a| a.mailboxes().map(|b| name(b.name(), b.address().unwrap_or_default())).take(20).collect::<Vec<_>>().join(", "));
    let new = !matches!(get("FLAGS"), Some(Item::List(f)) if f.iter().any(|f| f.text().eq_ignore_ascii_case("\\Seen")));
    Some(Head {
        uid: word("UID").parse().ok()?,
        from: match name(from.and_then(|a| a.name()), &address) {
            n if n.is_empty() => "(nobody)".into(),
            n => n,
        },
        reply: m.reply_to().and_then(|a| a.first()).and_then(|a| a.address()).map_or_else(|| address.clone(), one_line),
        address,
        to: to.unwrap_or_default(),
        subject: Some(one_line(m.subject().unwrap_or_default())).filter(|s| !s.is_empty()).unwrap_or_else(|| "(no subject)".into()),
        at: m.date().map_or(0, |d| shelf::from_unix(d.to_timestamp().max(0) as u64)),
        size: word("RFC822.SIZE").parse().unwrap_or(0),
        new,
        thread: word("X-GM-THRID").parse().unwrap_or(0),
    })
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn numbers(all: &[u32]) -> String {
    all.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

impl Session {
    pub fn over(wire: Box<dyn Wire>, a: &Account) -> Result<Session, Fail> {
        let mut s = Session { io: BufReader::new(wire), count: 0, open: String::new(), letters: 0, changed: false };
        s.answer()?;
        // Google shows the password with spaces.
        let password: String = a.password.split_whitespace().collect();
        match s.ask(&format!("LOGIN {} {}", quoted(&a.address), quoted(&password))) {
            Ok(_) => Ok(s),
            // Other reasons, such as too many connections, go away.
            Err(Fail::No(why)) if ["AUTHENTICATIONFAILED", "ALERT", "CREDENTIALS"].iter().any(|w| why.to_uppercase().contains(w)) && !why.to_lowercase().contains("too many") => Err(Fail::Login),
            Err(Fail::No(why)) => Err(Fail::Net(why)),
            Err(e) => Err(e),
        }
    }

    /// One answer, with the bytes that belong to it.
    fn answer(&mut self) -> Result<Vec<u8>, Fail> {
        let mut all = Vec::new();
        loop {
            let from = all.len();
            self.io.by_ref().take(1 << 20).read_until(b'\n', &mut all).map_err(net)?;
            if !all[from..].ends_with(b"\n") {
                return Err(net("Gmail ended the connection"));
            }
            let Some(n) = literal(&all[from..]) else { return Ok(all) };
            if n > 2 * WHOLE || self.io.by_ref().take(n as u64).read_to_end(&mut all).map_err(net)? < n {
                return Err(net("Gmail\u{2019}s answer can\u{2019}t be read"));
            }
        }
    }

    /// Asks the server for something, and returns what it says to that.
    fn ask(&mut self, what: &str) -> Result<Vec<Vec<u8>>, Fail> {
        // Another line would be another order.
        if what.contains(['\r', '\n', '\0']) || !what.is_ascii() {
            return Err(Fail::No("it has a sign that can\u{2019}t be sent".into()));
        }
        self.count += 1;
        self.say(format!("a{} {what}\r\n", self.count).as_bytes())?;
        self.end().map(|e| e.0)
    }

    fn say(&mut self, what: &[u8]) -> Result<(), Fail> {
        let wire = self.io.get_mut();
        wire.write_all(what).and_then(|_| wire.flush()).map_err(net)
    }

    /// All up to the end of the last order, and what the server says there.
    fn end(&mut self) -> Result<(Vec<Vec<u8>>, String), Fail> {
        let tag = format!("a{} ", self.count);
        let mut all = Vec::new();
        loop {
            let a = self.answer()?;
            if let Some(end) = a.strip_prefix(tag.as_bytes()) {
                let end = String::from_utf8_lossy(end).trim().to_string();
                return if end.starts_with("OK") { Ok((all, end)) } else { Err(Fail::No(end)) };
            }
            let words: Vec<&[u8]> = a.split(|b| *b == b' ' || *b == b'\r').take(3).collect();
            if let [b"*", n, what] = words[..] {
                match what {
                    b"EXISTS" => self.letters = std::str::from_utf8(n).ok().and_then(|n| n.parse().ok()).unwrap_or(0),
                    b"EXPUNGE" => self.letters = self.letters.saturating_sub(1),
                    _ => {}
                }
                self.changed |= matches!(what, b"EXISTS" | b"EXPUNGE");
            }
            all.push(a);
        }
    }

    /// Puts a letter that was read into a folder. Returns its number there, if the server says it.
    pub fn append(&mut self, folder: &str, flags: &str, raw: &[u8]) -> Result<Option<u32>, Fail> {
        self.count += 1;
        self.say(format!("a{} APPEND {} ({flags}) {{{}}}\r\n", self.count, quoted(folder), raw.len()).as_bytes())?;
        loop {
            let a = self.answer()?;
            if a.starts_with(b"+") {
                break;
            }
            if a.starts_with(format!("a{} ", self.count).as_bytes()) {
                return Err(Fail::No(String::from_utf8_lossy(&a).trim().into()));
            }
        }
        self.say(&[raw, b"\r\n"].concat())?;
        let end = self.end()?.1;
        Ok(end.split_once("[APPENDUID ").and_then(|e| e.1.split([' ', ']']).nth(1)?.parse().ok()))
    }

    pub fn shift(&mut self, from: &str, uids: &[u32], to: &str) -> Result<(), Fail> {
        self.select(from)?;
        self.ask(&format!("UID MOVE {} {}", numbers(uids), quoted(to))).map(|_| ())
    }

    pub fn folders(&mut self) -> Result<Vec<Folder>, Fail> {
        let mut all = Vec::new();
        for a in self.ask("LIST \"\" \"*\"")? {
            let parts = items(&a, &mut 0, 0);
            let [_, what, Item::List(flags), _, name, ..] = &parts[..] else { continue };
            let is = |f: &str| flags.iter().any(|g| g.text().eq_ignore_ascii_case(f));
            if what.text() != "LIST" || is("\\Noselect") || is("\\Important") {
                continue;
            }
            let name = name.text();
            let known = [("\\Inbox", "Inbox"), ("\\Sent", "Sent Messages"), ("\\Drafts", "Drafts"), ("\\Trash", "Trash Can"), ("\\Junk", "Junk Mail"), ("\\All", "All Mail"), ("\\Flagged", "Starred")];
            let rank = known.iter().position(|k| is(k.0) || (k.0 == "\\Inbox" && name.eq_ignore_ascii_case(INBOX)));
            all.push(Folder { title: rank.map_or_else(|| one_line(&folder_name(&name)), |r| known[r].1.into()), rank: rank.unwrap_or(known.len()), name });
        }
        all.sort_by_key(|f| (f.rank, f.title.to_lowercase()));
        Ok(all)
    }

    /// Opens a folder, unless it is open already.
    /// shortcut: Gmail keeps the numbers of letters, so that others may give them anew is not looked at, until another provider is added.
    pub fn select(&mut self, name: &str) -> Result<(), Fail> {
        if self.open != name {
            self.open.clear();
            self.ask(&format!("SELECT {}", quoted(name)))?;
            self.open = name.into();
            self.changed = true;
        }
        Ok(())
    }

    /// Whether anything is different in the open folder.
    fn look(&mut self) -> Result<bool, Fail> {
        let all = self.ask("NOOP")?;
        // Read somewhere else.
        self.changed |= all.iter().any(|a| a.windows(7).any(|w| w == b" FETCH "));
        Ok(self.changed)
    }

    /// The newest letters of the open folder, the newest first.
    pub fn heads(&mut self, most: usize) -> Result<Vec<Head>, Fail> {
        self.changed = false;
        if self.letters == 0 {
            return Ok(Vec::new());
        }
        let from = (self.letters as usize).saturating_sub(most) + 1;
        self.list(&format!("FETCH {from}:*"))
    }

    fn list(&mut self, which: &str) -> Result<Vec<Head>, Fail> {
        let all = self.ask(&format!("{which} (UID FLAGS INTERNALDATE RFC822.SIZE X-GM-THRID BODY.PEEK[HEADER.FIELDS (FROM TO REPLY-TO SUBJECT)])"))?;
        let mut heads: Vec<Head> = all.iter().filter_map(|a| parts(a).and_then(|p| head(&p))).collect();
        heads.reverse();
        Ok(heads)
    }

    pub fn letter(&mut self, uid: u32) -> Result<Body, Fail> {
        self.raw(uid, MOST).map(|raw| body(&raw))
    }

    /// A letter with all that is attached.
    pub fn whole(&mut self, uid: u32) -> Result<Vec<u8>, Fail> {
        self.raw(uid, WHOLE)
    }

    /// The newest letters in the open folder from this address.
    pub fn from(&mut self, address: &str, most: usize) -> Result<Vec<Head>, Fail> {
        let mut found: Vec<u32> = Vec::new();
        for a in self.ask(&format!("UID SEARCH FROM {}", quoted(address)))? {
            let a = String::from_utf8_lossy(&a).into_owned();
            found.extend(a.strip_prefix("* SEARCH").into_iter().flat_map(str::split_whitespace).filter_map(|n| n.parse::<u32>().ok()));
        }
        found.sort_by_key(|n| std::cmp::Reverse(*n));
        found.truncate(most);
        if found.is_empty() {
            return Ok(Vec::new());
        }
        self.list(&format!("UID FETCH {}", numbers(&found)))
    }

    fn raw(&mut self, uid: u32, most: usize) -> Result<Vec<u8>, Fail> {
        for a in self.ask(&format!("UID FETCH {uid} (UID BODY.PEEK[]<0.{most}>)"))? {
            let Some(p) = parts(&a) else { continue };
            if let Some([_, Item::Text(raw)]) = p.chunks(2).find(|c| c[0].text().starts_with("BODY[")) {
                return Ok(raw.clone());
            }
        }
        Err(Fail::No("This letter is gone.".into()))
    }
}

/// The parts of an answer about one letter.
fn parts(answer: &[u8]) -> Option<Vec<Item>> {
    let mut all = items(answer, &mut 0, 0);
    if all.get(2)?.text() != "FETCH" || all.len() < 4 {
        return None;
    }
    if let Item::List(p) = all.swap_remove(3) { Some(p) } else { None }
}

/// What the page wants. Letters are named with their folder, for their numbers count only there.
pub enum Ask {
    Open(String),
    Older,
    Read(String, u32),
    Seen(String, Vec<u32>, bool),
    Move(String, Vec<u32>, String),
    Check,
}

pub enum Tell {
    /// Signed in, with the folders there are.
    In(Vec<Folder>),
    /// The letters of a folder, and how many it has in all.
    Heads(String, Vec<Head>, usize),
    Body(String, u32, Body),
    /// All that was asked for is done.
    Done,
    Failed(String),
    /// The password is wrong.
    Refused,
}

/// Signs in and then does what is asked, on a thread of its own. A new account is kept once Gmail has accepted it.
pub fn follow(a: Account, new: bool, tell: impl Fn(Tell) -> bool + Send + 'static) -> Sender<Ask> {
    let (to, asks) = channel();
    std::thread::spawn(move || {
        let (mut new, mut session, mut asked) = (new, None::<Session>, None);
        let (mut folder, mut most, mut fails) = (INBOX.to_string(), PAGE, 0);
        loop {
            let mut work = || -> Result<(), Fail> {
                let s = match &mut session {
                    Some(s) => s,
                    None => {
                        let mut s = connect(&a)?;
                        if std::mem::take(&mut new)
                            && let Err(e) = keep(&a)
                        {
                            tell(Tell::Failed(format!("Windows can\u{2019}t keep the password: {e}")));
                        }
                        tell(Tell::In(s.folders()?));
                        session.insert(s)
                    }
                };
                match &asked {
                    Some(Ask::Open(f)) => (folder, most) = (f.clone(), PAGE),
                    Some(Ask::Older) => {
                        most += PAGE;
                        s.changed = true;
                    }
                    Some(Ask::Read(f, uid)) => {
                        s.select(f)?;
                        tell(Tell::Body(f.clone(), *uid, s.letter(*uid)?));
                    }
                    Some(Ask::Seen(f, uids, on)) => {
                        s.select(f)?;
                        s.ask(&format!("UID STORE {} {}FLAGS.SILENT (\\Seen)", numbers(uids), if *on { '+' } else { '-' }))?;
                    }
                    Some(Ask::Move(f, uids, to)) => {
                        s.shift(f, uids, to)?;
                    }
                    Some(Ask::Check) | None => {}
                }
                s.select(&folder)?;
                if s.changed || (matches!(asked, Some(Ask::Check) | None) && s.look()?) {
                    let heads = s.heads(most)?;
                    tell(Tell::Heads(folder.clone(), heads, s.letters as usize));
                }
                Ok(())
            };
            let wait = match work() {
                Ok(()) => {
                    fails = 0;
                    LOOK
                }
                Err(Fail::Login) => {
                    tell(Tell::Refused);
                    return;
                }
                Err(Fail::No(why)) => {
                    // This folder can't be opened.
                    if session.as_ref().is_some_and(|s| s.open.is_empty()) {
                        folder = INBOX.into();
                    }
                    tell(Tell::Failed(why));
                    LOOK
                }
                Err(Fail::Net(why)) => {
                    session = None;
                    fails += 1;
                    // Gmail ends a connection now and then. All of the above can be done twice.
                    if fails == 1 {
                        continue;
                    }
                    tell(Tell::Failed(format!("There is no connection to Gmail: {why}")));
                    LOOK * 2
                }
            };
            if !tell(Tell::Done) {
                return;
            }
            asked = match asks.recv_timeout(wait) {
                Ok(ask) => Some(ask),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    });
    to
}

/// New mail for the sidebar.
#[derive(Default)]
pub struct Watch {
    session: Option<Session>,
    next: Option<Instant>,
}

impl Watch {
    /// The unread letters in the inbox, or `None` if nothing changed or it isn't time to look yet.
    pub fn letters(&mut self, a: &Account) -> Option<Result<Vec<Letter>, Fail>> {
        if self.next.is_some_and(|n| Instant::now() < n) {
            return None;
        }
        let mut work = || -> Result<Option<Vec<Letter>>, Fail> {
            let s = match &mut self.session {
                Some(s) => s,
                None => self.session.insert(connect(a)?),
            };
            s.select(INBOX)?;
            if !s.changed && !s.look()? {
                return Ok(None);
            }
            let heads = s.heads(50)?.into_iter().filter(|h| h.new).take(mail::MOST);
            Ok(Some(heads.map(|h| Letter { id: h.uid, from: h.from, subject: h.subject, new: true, at: h.at as i64 }).collect()))
        };
        let result = work();
        let wait = match &result {
            Ok(_) => LOOK,
            // Asking again and again with a wrong password would lock the account.
            Err(Fail::Login) => LOOK * 60,
            Err(_) => LOOK * 2,
        };
        if result.is_err() {
            self.session = None;
        }
        self.next = Some(Instant::now() + wait);
        result.transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_move_to_the_new_name() {
        let one = |p: &str| Account { address: "sondra@example.com".into(), password: p.into() };
        let old = kept(shelf::OLD_NAME, "Fluxer");
        write(&old, &one("made up")).unwrap();
        move_in();
        assert!(read(&old).is_none() && secret("Fluxer").is_some_and(|a| a.address == "sondra@example.com" && a.password == "made up"));
        // One under the new name is newer.
        write(&old, &one("older")).unwrap();
        move_in();
        assert!(read(&old).is_none() && secret("Fluxer").is_some_and(|a| a.password == "made up"));
        forget_secret("Fluxer");
        assert!(secret("Fluxer").is_none());
    }
}
