//! Letters that the user writes: how they are put together, sent through Gmail with SMTP, and kept there as drafts.

use std::io::{BufRead, BufReader, Read, Write};

use encodify::base64::STANDARD;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use mail_builder::headers::text::Text;
use mail_parser::{AddressList, MessageParser};

use crate::files;
use crate::pins::Person;
use crate::post::{self, Account, Fail, Folder, Wire, clean, net, one_line};
use crate::shelf;

/// Gmail takes 25 MB, and what is attached grows by a third on the way.
pub const MOST: usize = 18_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    /// Such as "image/png".
    pub kind: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub text: String,
    pub files: Vec<File>,
    /// The names of the letters that this one answers, the last one last.
    pub before: Vec<String>,
    /// Above zero is important, and below is not.
    pub level: i8,
}

/// What to do with a letter that is there already.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Reply,
    ReplyAll,
    Forward,
    /// Goes on with a draft.
    Edit,
}

/// An address that can be told to a server, on which every sign counts.
pub fn is_address(a: &str) -> bool {
    let good = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic() && !b"<>()[]\\,;:\"@".contains(&b));
    a.len() < 255 && a.split_once('@').is_some_and(|(who, at)| good(who) && good(at) && !at.starts_with('.') && !at.ends_with('.') && !at.contains(".."))
}

/// `Ann Example <ann@example.com>`
pub fn named(name: &str, address: &str) -> String {
    let name = name.replace(['"', '\\', '<', '>'], "");
    match name.trim() {
        n if n.is_empty() || n == address => address.into(),
        n if n.contains([',', ';', '@']) => format!("\"{n}\" <{address}>"),
        n => format!("{n} <{address}>"),
    }
}

/// Where in the text the last name begins.
pub fn last(text: &str) -> usize {
    let mut quoted = false;
    let ends = text.char_indices().filter(|(_, c)| {
        quoted ^= *c == '"';
        matches!(c, ',' | ';') && !quoted
    });
    ends.last().map_or(0, |e| e.0 + 1)
}

/// Names and addresses, with commas between them. A name alone is looked for in the contacts.
pub fn people(text: &str, known: &[Person]) -> Result<Vec<(String, String)>, String> {
    let (mut rest, mut all) = (text, Vec::new());
    loop {
        let at = last(rest);
        let p = rest[at..].trim();
        if !p.is_empty() {
            let (name, address) = p.rsplit_once('<').map_or(("", p), |(n, a)| (n.trim().trim_matches('"').trim(), a.trim_end_matches('>').trim()));
            let found = || known.iter().find(|k| k.name.to_lowercase() == p.to_lowercase() && is_address(&k.mail));
            all.push(match found() {
                _ if is_address(address) => (name.to_string(), address.to_string()),
                Some(k) => (k.name.clone(), k.mail.clone()),
                None => return Err(format!("\u{201c}{p}\u{201d} is not a mail address.")),
            });
        }
        if at == 0 {
            break;
        }
        rest = &rest[..at - 1];
    }
    all.reverse();
    Ok(all)
}

/// The letter as it travels, and the addresses that it goes to.
pub fn compose(d: &Draft, name: &str, from: &str, known: &[Person]) -> Result<(Vec<u8>, Vec<String>), String> {
    let (to, cc) = (people(&d.to, known)?, people(&d.cc, known)?);
    let list = |p: &[(String, String)]| Address::new_list(p.iter().map(|(n, a)| Address::new_address((!n.is_empty()).then(|| one_line(n)), a.clone())).collect());
    // A number that no other letter has. It says nothing about this computer.
    let random = || std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0);
    let text = d.text.replace("\r\n", "\n").replace('\n', "\r\n");
    let mut m = MessageBuilder::new()
        .from(Address::new_address((!name.is_empty()).then_some(name), from))
        .subject(one_line(&d.subject))
        .message_id(format!("{:016x}{:016x}@gmail.com", random(), random()))
        .text_body(text);
    if !to.is_empty() {
        m = m.to(list(&to));
    }
    if !cc.is_empty() {
        m = m.cc(list(&cc));
    }
    if let Some(last) = d.before.last() {
        m = m.in_reply_to(last.clone()).references(d.before.clone());
    }
    if d.level != 0 {
        let (word, n) = if d.level > 0 { ("High", "1") } else { ("Low", "5") };
        m = m.header("Importance", Text::new(word)).header("X-Priority", Text::new(n));
    }
    for f in &d.files {
        m = m.attachment(f.kind.clone(), f.name.clone(), f.data.clone());
    }
    let raw = m.write_to_vec().map_err(|e| e.to_string())?;
    let mut all: Vec<String> = Vec::new();
    for (_, a) in to.into_iter().chain(cc) {
        if !all.iter().any(|b| b.eq_ignore_ascii_case(&a)) {
            all.push(a);
        }
    }
    Ok((raw, all))
}

/// "Re: " before a subject that doesn't have it yet.
fn again(word: &str, subject: &str) -> String {
    let has = subject.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word));
    if has { subject.into() } else { format!("{word} {subject}") }
}

/// What the window begins with, made from the letter it is about.
pub fn begin(raw: &[u8], how: How, own: &str) -> Draft {
    let Some(m) = MessageParser::default().parse(raw) else { return Draft::default() };
    let list = |a: Option<AddressList>| -> Vec<(String, String)> {
        let all = a.into_iter().flat_map(|a| a.mailboxes().map(|b| (one_line(b.name().unwrap_or_default()), one_line(b.address().unwrap_or_default()))).collect::<Vec<_>>());
        all.filter(|p| is_address(&p.1)).collect()
    };
    let line = |p: &[(String, String)]| p.iter().map(|(n, a)| named(n, a)).collect::<Vec<_>>().join(", ");
    let is_own = |a: &str| a.eq_ignore_ascii_case(own);
    let subject = one_line(m.subject().unwrap_or_default());
    let text = m.text_bodies().collect::<Vec<_>>().join("\n").replace("\r\n", "\n");
    let mut before: Vec<String> = m.references().or(m.in_reply_to()).into_iter().flat_map(|r| r.iter().map(one_line).collect::<Vec<_>>()).collect();
    let files = || -> Vec<File> {
        let kind = |p: &mail_parser::MessagePart| p.content_type().and_then(|t| Some(format!("{}/{}", t.ctype(), t.subtype()?)));
        let named = m.attachments().enumerate().map(|(n, p)| File {
            name: p.attachment_name().map(one_line).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("attachment {}", n + 1)),
            kind: kind(&p).unwrap_or_else(|| "application/octet-stream".into()),
            data: p.decoded().into_owned(),
        });
        named.collect()
    };
    let from = list(m.from());
    let who = from.first().map_or("(nobody)".into(), |(n, a)| if n.is_empty() { a.clone() } else { n.clone() });
    let when = m.date().map_or(String::new(), |d| files::when(shelf::from_unix(d.to_timestamp().max(0) as u64)));
    match how {
        How::Edit => {
            let level = match m.headers().value("Importance").and_then(|h| h.as_text()) {
                Some("High") => 1,
                Some("Low") => -1,
                _ => 0,
            };
            Draft { to: line(&list(m.to())), cc: line(&list(m.cc())), subject, text: text.trim_end().into(), files: files(), before, level }
        }
        How::Forward => {
            let head = format!("\n\n---------- Forwarded message ----------\nFrom: {}\nDate: {when}\nSubject: {subject}\nTo: {}\n\n", line(&from), line(&list(m.to())));
            Draft { subject: again("Fwd:", &subject), text: head + &clean(&text), files: files(), ..Default::default() }
        }
        How::Reply | How::ReplyAll => {
            let on = if when.is_empty() { String::new() } else { format!("On {when}, ") };
            before.extend(m.message_id().map(one_line));
            let mut to = list(m.reply_to());
            if to.is_empty() {
                to = from.clone();
            }
            // An answer to what one wrote oneself goes to the same people again.
            if from.iter().any(|f| is_own(&f.1)) {
                to = list(m.to());
            }
            let mut cc = Vec::new();
            if how == How::ReplyAll {
                cc = list(m.to());
                cc.extend(list(m.cc()));
                cc.retain(|c| !is_own(&c.1) && !to.iter().any(|t| t.1.eq_ignore_ascii_case(&c.1)));
            }
            let quote: String = clean(&text).lines().map(|l| format!("\n> {l}")).collect();
            Draft { to: line(&to), cc: line(&cc), subject: again("Re:", &subject), text: format!("\n\n{on}{who} wrote:{quote}"), before, ..Default::default() }
        }
    }
}

/// The name that the user writes with, as in the last letters that were sent, and what the window begins with.
pub fn load(a: &Account, about: Option<(How, u32, String)>) -> Result<(String, Option<Draft>), Fail> {
    let mut s = post::connect(a)?;
    let mut draft = None;
    if let Some((how, uid, folder)) = about {
        s.select(&folder)?;
        draft = Some(begin(&s.whole(uid)?, how, &a.address));
    }
    let sent = s.folders()?.into_iter().find(|f| f.is(Folder::SENT));
    let last = sent.map(|f| s.select(&f.name).and_then(|_| s.heads(5))).transpose().unwrap_or_default().unwrap_or_default();
    let name = last.into_iter().find(|h| h.address.eq_ignore_ascii_case(&a.address) && h.from != h.address).map(|h| h.from);
    Ok((name.unwrap_or_default(), draft))
}

/// Keeps a draft in Gmail, in place of the one with the number `old`. Returns its number.
pub fn save(a: &Account, raw: &[u8], old: Option<u32>) -> Result<Option<u32>, Fail> {
    let mut s = post::connect(a)?;
    let drafts = s.folders()?.into_iter().find(|f| f.is(Folder::DRAFTS)).ok_or_else(|| Fail::No("Gmail shows no folder for drafts. Its settings for IMAP can hide it.".into()))?;
    let new = s.append(&drafts.name, "\\Draft \\Seen", raw)?;
    if let Some(old) = old {
        discard(a, old);
    }
    Ok(new)
}

/// Moves an old draft to the trash. The new one is safe already, so nothing is lost if this fails.
fn discard(a: &Account, old: u32) {
    let work = || -> Result<(), Fail> {
        let mut s = post::connect(a)?;
        let all = s.folders()?;
        let name = |rank| all.iter().find(|f| f.is(rank)).map(|f| f.name.clone());
        if let (Some(drafts), Some(trash)) = (name(Folder::DRAFTS), name(Folder::TRASH)) {
            s.shift(&drafts, &[old], &trash)?;
        }
        Ok(())
    };
    if let Err(e) = work() {
        eprintln!("the old draft is still there: {e:?}");
    }
}

/// Sends a letter, once. Then its draft goes to the trash.
pub fn send(a: &Account, raw: &[u8], to: &[String], draft: Option<u32>) -> Result<(), Fail> {
    #[cfg(test)]
    let wire: Box<dyn Wire> = Box::new(std::net::TcpStream::connect(("127.0.0.1", tests::PRETEND.lock().unwrap().expect("a pretend server"))).map_err(net)?);
    #[cfg(not(test))]
    let wire = post::encrypted("smtp.gmail.com", 465)?;
    smtp(wire, a, raw, to)?;
    if let Some(draft) = draft {
        discard(a, draft);
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    pub static PRETEND: std::sync::Mutex<Option<u16>> = std::sync::Mutex::new(None);
}

/// Reads an answer, which begins with a number that has to begin with `want`.
fn answer(io: &mut BufReader<Box<dyn Wire>>, want: u8) -> Result<(), Fail> {
    let mut all = String::new();
    loop {
        let mut line = Vec::new();
        io.by_ref().take(4096).read_until(b'\n', &mut line).map_err(net)?;
        let line = String::from_utf8_lossy(&line).into_owned();
        if !line.ends_with('\n') || all.len() > 100_000 {
            return Err(net("Gmail ended the connection"));
        }
        let more = line.as_bytes().get(3) == Some(&b'-');
        all += line.get(4..).unwrap_or_default().trim();
        all.push(' ');
        if !more {
            return match line.as_bytes()[0] {
                n if n == want => Ok(()),
                _ if line.starts_with("535") || line.starts_with("534") => Err(Fail::Login),
                _ => Err(Fail::No(format!("Gmail doesn\u{2019}t take this letter: {}", all.trim()))),
            };
        }
    }
}

fn smtp(wire: Box<dyn Wire>, a: &Account, raw: &[u8], to: &[String]) -> Result<(), Fail> {
    // Another line would be another order.
    if !is_address(&a.address) || to.is_empty() || !to.iter().all(|t| is_address(t)) {
        return Err(Fail::No("One of the addresses can\u{2019}t be used.".into()));
    }
    let mut io = BufReader::new(wire);
    let say = |io: &mut BufReader<Box<dyn Wire>>, what: &str, want: u8| {
        let w = io.get_mut();
        w.write_all(format!("{what}\r\n").as_bytes()).and_then(|_| w.flush()).map_err(net)?;
        answer(io, want)
    };
    answer(&mut io, b'2')?;
    // The name of this computer is nobody's business.
    say(&mut io, "EHLO [127.0.0.1]", b'2')?;
    let password: String = a.password.split_whitespace().collect();
    say(&mut io, &format!("AUTH PLAIN {}", STANDARD.encode(format!("\0{}\0{password}", a.address))), b'2')?;
    say(&mut io, &format!("MAIL FROM:<{}>", a.address), b'2')?;
    for t in to {
        say(&mut io, &format!("RCPT TO:<{t}>"), b'2')?;
    }
    say(&mut io, "DATA", b'3')?;
    // A line with only a dot ends the letter, so lines that begin with one get another.
    let mut body = Vec::with_capacity(raw.len() + 100);
    for line in raw.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            body.push(b'.');
        }
        body.extend(line);
    }
    if !body.ends_with(b"\r\n") {
        body.extend(b"\r\n");
    }
    body.extend(b".\r\n");
    let w = io.get_mut();
    let sent = w.write_all(&body).and_then(|_| w.flush()).map_err(net).and_then(|_| answer(&mut io, b'2'));
    if let Err(Fail::Net(why)) = sent {
        // Sending it again could send it twice.
        return Err(Fail::No(format!("The connection ended at the last moment ({why}). Look in Sent Messages before you send it again.")));
    }
    sent?;
    let _ = say(&mut io, "QUIT", b'2');
    Ok(())
}

/// What the user is told.
pub fn words(e: Fail) -> String {
    match e {
        Fail::Login => "Gmail doesn\u{2019}t accept the password any more. Sign in again on the page my Mail.".into(),
        Fail::No(why) => why,
        Fail::Net(why) => format!("There is no connection to Gmail: {why}"),
    }
}
