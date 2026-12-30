//! A pretend Fluxer for the tests, on this computer: made-up people, and what the real one answers according to docs.fluxer.com.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

#[derive(Default)]
pub struct Seen {
    /// Each request: how, where, the key, and the body.
    pub asked: Vec<(String, String, String, Value)>,
    /// What came through the socket.
    pub said: Vec<Value>,
    /// Whether the code was entered.
    pub allowed: bool,
    /// The key is not valid any more.
    pub refuse: bool,
    /// The next message is refused with this, or not answered at first.
    pub no: Option<(u16, Value)>,
    socket: Option<TcpStream>,
    seq: u64,
    sent: u64,
}

#[derive(Clone)]
pub struct Pretend(pub Arc<Mutex<Seen>>);

const KEY: &str = "flx_made_up";

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = [0x67452301u32, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut all = data.to_vec();
    all.push(0x80);
    all.resize((all.len() + 8).next_multiple_of(64) - 8, 0);
    all.extend((data.len() as u64 * 8).to_be_bytes());
    for block in all.chunks(64) {
        let mut w = [0u32; 80];
        (0..16).for_each(|i| w[i] = u32::from_be_bytes(block[i * 4..][..4].try_into().unwrap()));
        (16..80).for_each(|i| w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1));
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A827999),
                20..40 => (b ^ c ^ d, 0x6ED9EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    let mut out = [0; 20];
    h.iter().enumerate().for_each(|(i, v)| out[i * 4..][..4].copy_from_slice(&v.to_be_bytes()));
    out
}

fn base64(data: &[u8]) -> String {
    let signs = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | *c.get(i).unwrap_or(&0) as u32);
        (0..4).for_each(|i| out.push(if i <= c.len() { signs[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' }));
    }
    out
}

const NAMES: [&str; 7] = ["You", "Ella", "Marco", "June", "Theo", "Priya", "Sam"];

/// Someone, by the place in `NAMES`. The numbers are as long as the real ones, and give each their color.
pub fn who(n: usize) -> u64 {
    1_000_000_000_000_000_000 / (7 << 22) * (7 << 22) + ((n as u64) << 22)
}

fn user(n: usize) -> Value {
    json!({"id": who(n).to_string(), "username": NAMES[n].to_lowercase(), "discriminator": "0001", "global_name": NAMES[n], "avatar": if n == 1 { json!("abc") } else { Value::Null }, "flags": 0})
}

/// A message at a time of today or before.
fn message(id: u64, channel: u64, n: usize, ago: u64, text: &str) -> Value {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - ago;
    let day = now / 86_400;
    // A day of this month is enough here.
    let (mut y, mut d) = (1970, day);
    let leap = |y: u64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    while d >= 365 + leap(y) as u64 {
        d -= 365 + leap(y) as u64;
        y += 1;
    }
    let mut m = 0;
    let days = [31, 28 + leap(y) as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    while d >= days[m] {
        d -= days[m];
        m += 1;
    }
    let s = now % 86_400;
    json!({
        "id": id.to_string(), "channel_id": channel.to_string(), "author": user(n), "type": 0, "flags": 0, "content": text,
        "timestamp": format!("{y}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z", m + 1, d + 1, s / 3600, s / 60 % 60, s % 60), "edited_timestamp": null,
        "mentions": if text.contains(&format!("<@{}>", who(0))) { json!([user(0)]) } else { json!([]) }, "embeds": [], "attachments": [], "stickers": []
    })
}

fn messages(home: &str, channel: u64, before: Option<u64>) -> Value {
    match (channel, before) {
        (200, None) => {
            let mut all: Vec<Value> = (0..44).map(|n| message(5000 + n, channel, 1 + n as usize % 6, 90_000 - n * 60, &format!("Yesterday\u{2019}s message number {}", n + 1))).collect();
            all.push(message(5100, channel, 2, 900, "Morning! Has anyone tried the new pictures page yet?"));
            let mut m = message(5101, channel, 3, 800, "Yes, the albums look like real spiral books. I love it.");
            m["reactions"] = json!([{"emoji": {"name": "\u{1F4D6}"}, "count": 3}, {"emoji": {"name": "\u{1F499}"}, "count": 5, "me": true}, {"emoji": {"name": "party", "id": "77"}, "count": 2}]);
            (m["flags"], m["thread"]) = (json!(32), thread(200, 5101, 3, "Spiral books", 4));
            all.push(m);
            let mut m = message(5102, channel, 3, 700, "Here is the frame from the banner:");
            m["attachments"] = json!([{"id": "1", "filename": "banner.png", "content_type": "image/png", "size": 420_000, "url": format!("{home}/attachments/200/1/banner.png?ex=1&hm=2"), "width": 1600, "height": 900}, {"id": "2", "filename": "longdays.zip", "content_type": "application/zip", "size": 19_800_000, "url": format!("{home}/attachments/200/2/x.zip")}]);
            all.push(m);
            let mut m = message(5103, channel, 1, 600, &format!("<@{}> is that the original artwork, or did you redraw it?", who(0)));
            (m["type"], m["referenced_message"]) = (json!(19), message(5102, channel, 3, 700, "Here is the frame from the banner:"));
            all.push(m);
            let mut m = message(5104, channel, 0, 500, "Original artwork from the 2002 demo, new code around it: https://example.com/longdays");
            m["embeds"] = json!([{"type": "link", "url": "https://example.com/longdays", "title": "LongDays", "description": "A shell that looks like the concept of 2002"}]);
            all.push(m);
            all.push(message(5105, channel, 6, 400, "This one is from someone who is blocked."));
            all.reverse();
            assert_eq!(all.len(), super::state::PAGE);
            all.into()
        }
        (200, Some(b)) if b == 5000 => json!([message(4001, channel, 5, 200_000, "This was the second message ever."), message(4000, channel, 4, 200_100, "This was the first message ever.")]),
        (201, _) => json!([message(6000, channel, 5, 7000, "Sidebar with the city tile and my music:")]),
        (5101, None) => {
            let mut first = message(5101, channel, 3, 800, "");
            (first["type"], first["referenced_message"]) = (json!(21), message(5101, 200, 3, 800, "Yes, the albums look like real spiral books. I love it."));
            json!([message(5151, channel, 1, 600, "The rings even move when you turn the page."), first])
        }
        (2059, None) => json!([message(2159, channel, 4, 80_000, "Yes please!"), message(2059, channel, 1, 90_000, "It would help everyone with friends **far away**. The second one could be smaller.")]),
        (2150, None) => json!([message(2151, channel, 1, 100, "Hills or sea?")]),
        (300, _) => json!([message(7001, channel, 1, 300, "Perfect."), message(7000, channel, 1, 400, "Are you coming on Saturday?")]),
        _ => json!([]),
    }
}

/// A thread of the club: its channel, its number, who began it, and how many messages it has.
fn thread(parent: u64, id: u64, n: usize, name: &str, count: u64) -> Value {
    json!({
        "id": id.to_string(), "type": 11, "guild_id": (100 + (1u64 << 22)).to_string(), "parent_id": parent.to_string(), "owner_id": who(n).to_string(), "name": name, "last_message_id": id.to_string(),
        "flags": 0, "message_count": count, "member_count": 2, "applied_tags": [], "thread_metadata": {"archived": false, "locked": false, "auto_archive_duration": 4320}
    })
}

/// The posts of the forum, or the threads of a channel, 25 at a time.
fn posts(channel: u64, label: Option<&str>, from: usize) -> Value {
    let mut all: Vec<(Value, Value)> = Vec::new();
    if channel == 205 {
        for (id, n, name, count, label, text) in [
            (2059, 1, "A clock tile with two time zones", 12, "31", "It would help everyone with friends **far away**. The second one could be smaller."),
            (2058, 4, "Rounder corners for the task buttons", 3, "31", "Like in the banner picture."),
            (2057, 2, "The sidebar forgets its order", 5, "32", "After I moved the tiles and restarted, they were back."),
        ] {
            let mut t = thread(channel, id, n, name, count);
            t["applied_tags"] = json!([label]);
            (t["flags"], t["thread_metadata"]["archived"]) = (json!(if id == 2057 { 2 } else { 0 }), json!(id == 2058));
            all.push((t, message(id, id, n, 90_000, text)));
        }
        for n in 0..27 {
            all.push((thread(channel, 2050 - n, 5, &format!("Older post {}", n + 1), n), message(2050 - n, 2050 - n, 5, 900_000, "Something from long ago")));
        }
    } else if channel == 200 {
        all.push((thread(200, 5101, 3, "Spiral books", 4), Value::Null));
        all.push((thread(200, 2150, 1, "Which wallpaper?", 2), Value::Null));
    }
    all.retain(|t| label.is_none_or(|l| t.0["applied_tags"] == json!([l])));
    let some: Vec<_> = all.iter().skip(from).take(25).collect();
    json!({
        "threads": some.iter().map(|t| &t.0).collect::<Vec<_>>(), "first_messages": some.iter().map(|t| &t.1).filter(|m| !m.is_null()).collect::<Vec<_>>(),
        "members": [], "has_more": all.len() > from + 25, "total_results": all.len()
    })
}

fn guild(id: u64, name: &str, icon: Value, channels: Value) -> Value {
    json!({
        "id": id.to_string(), "properties": {"id": id.to_string(), "name": name, "icon": icon}, "roles": [{"id": id.to_string(), "name": "@everyone"}, {"id": "900", "name": "Crew"}],
        "channels": channels, "emojis": [], "members": [{"user": {"id": who(0).to_string()}, "nick": null, "roles": []}], "member_count": 7, "online_count": 5, "presences": [], "voice_states": []
    })
}

fn ready() -> Value {
    let text = |id: u64, name: &str, parent: u64, place: u64, last: u64| json!({"id": id.to_string(), "type": 0, "name": name, "topic": format!("All about {name}"), "position": place, "parent_id": if parent == 0 { Value::Null } else { json!(parent.to_string()) }, "last_message_id": last.to_string()});
    let voice = |id: u64, name: &str, parent: u64| json!({"id": id.to_string(), "type": 2, "name": name, "position": 1, "parent_id": parent.to_string()});
    let head = |id: u64, name: &str, place: u64| json!({"id": id.to_string(), "type": 4, "name": name, "position": place});
    let step = |n: u64| 100 + (n << 22);
    let mut club = guild(step(1), "Longhorn Club", json!("clubicon"), json!([
        text(200, "general", 0, 0, 5105), text(201, "screenshots", 0, 1, 6000), text(202, "help-desk", 0, 2, 0),
        head(210, "Workshop", 1), text(203, "downloads", 210, 0, 0), voice(204, "Lounge", 210),
        {"id": "205", "type": 15, "name": "ideas", "topic": "One wish in each post", "position": 9, "last_message_id": "2059", "flags": 16, "available_tags": [{"id": "31", "name": "Look", "moderated": false, "emoji_name": "\u{1F3A8}"}, {"id": "32", "name": "Bug", "moderated": false}, {"id": "33", "name": "Planned", "moderated": true}]}
    ]));
    club["voice_states"] = json!([{"user_id": who(4).to_string(), "channel_id": "204"}, {"user_id": who(5).to_string(), "channel_id": "204"}]);
    let mut mine = thread(200, 2150, 1, "Which wallpaper?", 2);
    mine["member"] = json!({"join_timestamp": "2026-01-01T00:00:00Z", "flags": 0});
    club["threads"] = json!([mine]);
    json!({
        "session_id": "made-up", "version": 1, "user": user(0), "users": (1..7).map(user).collect::<Vec<_>>(),
        "guilds": [club, guild(step(2), "Friday Game Night", Value::Null, json!([text(220, "lobby", 0, 0, 8000)])), guild(step(3), "Movie Room", Value::Null, json!([text(230, "next-movie", 0, 0, 0)])), guild(step(4), "Pixel & Paint", Value::Null, json!([])), {"id": "105", "unavailable": true}],
        "private_channels": [{"id": "300", "type": 1, "recipients": [user(1)], "last_message_id": "7001"}, {"id": "301", "type": 3, "name": null, "recipients": [user(2), user(3)], "last_message_id": "10"}],
        "relationships": [{"id": who(1).to_string(), "type": 1}, {"id": who(2).to_string(), "type": 1}, {"id": who(3).to_string(), "type": 1}, {"id": who(5).to_string(), "type": 3}, {"id": who(6).to_string(), "type": 2}],
        "presences": [{"user": {"id": who(1).to_string()}, "status": "online", "custom_status": {"text": "Listening to music"}}, {"user": {"id": who(2).to_string()}, "status": "idle", "custom_status": null}],
        "sessions": [{"session_id": "all", "status": "online"}],
        "read_states": [{"id": "205", "last_message_id": "2058", "mention_count": 0}, {"id": "200", "last_message_id": "5105", "mention_count": 0}, {"id": "201", "last_message_id": "5999", "mention_count": 0}, {"id": "220", "last_message_id": "7999", "mention_count": 2}, {"id": "300", "last_message_id": "7001", "mention_count": 0}],
        "user_settings": {"guild_folders": [{"id": -1, "guild_ids": [step(1).to_string(), step(2).to_string(), step(3).to_string(), step(4).to_string()]}]}
    })
}

fn members(channel: &str) -> Value {
    let one = |n: usize, status: &str| json!({"member": {"user": user(n), "nick": if n == 4 { json!("Theo the Great") } else { Value::Null }, "roles": [], "presence": {"status": status}}});
    let head = |id: &str, count: u32| json!({"group": {"id": id, "count": count}});
    json!({"guild_id": (100 + (1u64 << 22)).to_string(), "id": channel, "channel_id": channel, "member_count": 7, "online_count": 5, "groups": [], "ops": [{"op": "SYNC", "range": [0, 99], "items": [
        head("900", 1), one(4, "dnd"), head("online", 4), one(0, "online"), one(1, "online"), one(2, "idle"), one(3, "online"), head("offline", 2), one(5, "offline"), one(6, "offline")
    ]}]})
}

fn frame(s: &mut TcpStream, kind: u8, data: &[u8]) {
    let mut b = vec![0x80 | kind];
    match data.len() {
        n @ 0..126 => b.push(n as u8),
        n @ 126..65536 => {
            b.push(126);
            b.extend((n as u16).to_be_bytes());
        }
        n => {
            b.push(127);
            b.extend((n as u64).to_be_bytes());
        }
    }
    b.extend(data);
    let _ = s.write_all(&b);
}

impl Pretend {
    pub fn start() -> Pretend {
        let all = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = all.local_addr().unwrap().port();
        *super::link::PRETEND.lock().unwrap() = Some(port);
        let p = Pretend(Arc::default());
        let mine = p.clone();
        std::thread::spawn(move || {
            for s in all.incoming().flatten() {
                let p = mine.clone();
                std::thread::spawn(move || p.serve(s, port));
            }
        });
        p
    }

    /// Tells the program that something happened.
    pub fn event(&self, kind: &str, d: Value) {
        let mut a = self.0.lock().unwrap();
        a.seq += 1;
        let text = json!({"op": 0, "s": a.seq, "t": kind, "d": d}).to_string();
        if let Some(s) = &mut a.socket {
            frame(s, 1, text.as_bytes());
        }
    }

    pub fn write(&self, id: u64, channel: u64, n: usize, text: &str) {
        let mut m = message(id, channel, n, 0, text);
        if channel < 300 || channel > 2000 {
            m["guild_id"] = (100 + (if channel < 220 || channel > 2000 { 1u64 } else { 2 } << 22)).to_string().into();
        }
        self.event("MESSAGE_CREATE", m);
    }

    /// Breaks the connection, with a code or without one.
    pub fn cut(&self, code: Option<u16>) {
        if let Some(mut s) = self.0.lock().unwrap().socket.take() {
            if let Some(c) = code {
                frame(&mut s, 8, &c.to_be_bytes());
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }

    pub fn count(&self, how: &str, path: &str) -> usize {
        self.0.lock().unwrap().asked.iter().filter(|a| a.0 == how && a.1.contains(path)).count()
    }

    fn serve(&self, s: TcpStream, port: u16) {
        let mut to = s.try_clone().unwrap();
        let mut from = BufReader::new(s);
        loop {
            let mut line = String::new();
            if from.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let (how, path) = (line.split(' ').next().unwrap_or("").to_string(), line.split(' ').nth(1).unwrap_or("").to_string());
            let (mut long, mut key, mut own, mut knows) = (0, String::new(), String::new(), false);
            loop {
                let mut h = String::new();
                if from.read_line(&mut h).unwrap_or(0) < 3 {
                    break;
                }
                let (name, value) = h.trim().split_once(": ").unwrap_or_default();
                match &name.to_ascii_lowercase()[..] {
                    "content-length" => long = value.parse().unwrap_or(0),
                    "authorization" => key = value.into(),
                    "x-fluxer-features" => knows = value == "channel_threads",
                    "sec-websocket-key" => own = value.into(),
                    _ => {}
                }
            }
            if !own.is_empty() {
                let sign = base64(&sha1(format!("{own}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
                let _ = write!(to, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {sign}\r\n\r\n");
                assert_eq!(path, "/gateway?v=1&encoding=json");
                return self.socket(from, to);
            }
            let mut body = vec![0; long];
            let _ = from.read_exact(&mut body);
            let body = serde_json::from_slice(&body).unwrap_or_else(|_| {
                // A form: the message, and after it the files as they came.
                let text = String::from_utf8_lossy(&body);
                let Some((_, rest)) = text.split_once("name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n") else { return Value::Null };
                let (message, files) = rest.split_once("\r\n").unwrap();
                let mut v: Value = serde_json::from_str(message).unwrap();
                v["form"] = files.into();
                v
            });
            // Threads are only there for programs that say they know them.
            assert!(knows || !path.contains("/thread"));
            self.0.lock().unwrap().asked.push((how.clone(), path.clone(), key.clone(), body));
            let (status, kind, answer) = self.answer(&how, &path, &key, port);
            let _ = write!(to, "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n", answer.len());
            let _ = to.write_all(&answer);
        }
    }

    fn answer(&self, how: &str, path: &str, key: &str, port: u16) -> (u16, &'static str, Vec<u8>) {
        let home = format!("http://127.0.0.1:{port}");
        let json = |status: u16, v: Value| (status, "application/json", if status == 204 { Vec::new() } else { v.to_string().into_bytes() });
        let plain = path.split('?').next().unwrap();
        if plain == "/.well-known/fluxer" {
            return json(200, json!({"endpoints": {"api_public": format!("{home}/api"), "gateway": format!("ws://127.0.0.1:{port}/gateway"), "media": home, "webapp": "https://pretend.example"}}));
        }
        if ["/avatars/", "/icons/", "/emojis/", "/attachments/"].iter().any(|p| plain.starts_with(p)) {
            // The key must never go to where the pictures are.
            assert!(key.is_empty());
            let picture: &[u8] = if plain.starts_with("/attachments") { include_bytes!("../../docs/photo.jpg") } else { include_bytes!("../../assets/fluxer-icon.png") };
            return (200, "image/png", picture.to_vec());
        }
        let Some(path) = plain.strip_prefix("/api/v1") else { return json(404, json!({"code": "NOT_FOUND", "message": "Not found."})) };
        let mut a = self.0.lock().unwrap();
        if path.starts_with("/auth/handoff") {
            assert!(key.is_empty());
            return match (how, path) {
                (_, "/auth/handoff/initiate") => json(200, json!({"code": "K7QM2XR9TW4B", "expires_at": "2030-01-01T00:00:00Z", "poll_secret": "made-up", "return_method": "code"})),
                ("DELETE", _) => json(204, Value::Null),
                _ if a.allowed => json(200, json!({"status": "completed", "token": KEY, "user_id": who(0).to_string(), "user": user(0)})),
                _ => json(200, json!({"status": "pending"})),
            };
        }
        if key != KEY || a.refuse {
            return json(401, json!({"code": "UNAUTHORIZED", "message": "Unauthorized."}));
        }
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (how, &parts[..]) {
            ("GET", ["channels", c, "messages"]) => {
                let before = older(&a.asked.last().unwrap().1);
                json(200, messages(&home, c.parse().unwrap(), before))
            }
            ("POST", ["channels", c, "messages"]) => {
                if let Some((status, v)) = a.no.take() {
                    return json(status, v);
                }
                a.sent += 1;
                let (id, text) = (9000 + a.sent, a.asked.last().unwrap().3["content"].as_str().unwrap().to_string());
                let m = message(id, c.parse().unwrap(), 0, 0, &text);
                drop(a);
                self.event("MESSAGE_CREATE", m.clone());
                json(200, m)
            }
            ("GET", ["channels", c, "threads", "search"]) => {
                let of = |name: &str| a.asked.last().unwrap().1.split(&format!("{name}=")).nth(1).map(|v| v.split('&').next().unwrap().to_string());
                json(200, posts(c.parse().unwrap(), of("tag").as_deref(), of("offset").unwrap().parse().unwrap()))
            }
            ("POST", ["channels", c, "threads"] | ["channels", c, "messages", _, "threads"]) => {
                if let Some((status, v)) = a.no.take() {
                    return json(status, v);
                }
                a.sent += 1;
                let body = a.asked.last().unwrap().3.clone();
                let id = parts.get(3).map_or(9000 + a.sent, |m| m.parse().unwrap());
                let mut t = thread(c.parse().unwrap(), id, 0, body["name"].as_str().unwrap(), 0);
                t["applied_tags"] = body["applied_tags"].clone();
                t["member"] = json!({"join_timestamp": "2026-01-01T00:00:00Z", "flags": 1});
                drop(a);
                self.event("THREAD_CREATE", t.clone());
                json(201, t)
            }
            ("PUT" | "DELETE", ["channels", c, "thread-members", "@me"]) => {
                let c = c.to_string();
                drop(a);
                let me = who(0).to_string();
                let (added, gone) = if how == "PUT" { (json!([{"id": c, "user_id": me}]), json!([])) } else { (json!([]), json!([me])) };
                self.event("THREAD_MEMBERS_UPDATE", json!({"id": c, "member_count": 2, "added_members": added, "removed_member_ids": gone}));
                json(204, Value::Null)
            }
            ("POST", ["read-states", "ack-bulk"]) => json(204, Value::Null),
            ("PATCH", ["channels", c, "messages", m]) => {
                let mut v = message(m.parse().unwrap(), c.parse().unwrap(), 0, 0, a.asked.last().unwrap().3["content"].as_str().unwrap());
                v["edited_timestamp"] = v["timestamp"].clone();
                json(200, v)
            }
            ("DELETE", ["channels", c, "messages", m]) => {
                let gone = json!({"id": m, "channel_id": c});
                drop(a);
                self.event("MESSAGE_DELETE", gone);
                json(204, Value::Null)
            }
            ("GET", ["invites", "aB3dEf7h"]) => json(200, json!({"code": "aB3dEf7h", "type": 0, "guild": {"id": "777", "name": "Aero Fans"}, "member_count": 120, "presence_count": 31})),
            ("POST", ["invites", "aB3dEf7h"]) => {
                drop(a);
                self.event("GUILD_CREATE", guild(777, "Aero Fans", Value::Null, json!([{"id": "240", "type": 0, "name": "welcome", "position": 0}])));
                json(200, json!({"code": "aB3dEf7h", "type": 0, "guild": {"id": "777", "name": "Aero Fans"}}))
            }
            ("POST", ["users", "@me", "relationships"]) => json(200, json!({"id": "555", "type": 4, "user": {"id": "555", "username": "quinn", "global_name": "Quinn"}})),
            ("POST", ["users", "@me", "channels"]) => json(200, json!({"id": "302", "type": 1, "recipients": [user(2)], "last_message_id": null})),
            ("PUT" | "DELETE" | "POST", ["channels" | "users" | "auth", ..]) => json(204, Value::Null),
            _ => json(404, json!({"code": "NOT_FOUND", "message": "Not found."})),
        }
    }

    fn socket(&self, mut from: BufReader<TcpStream>, mut to: TcpStream) {
        frame(&mut to, 1, json!({"op": 10, "d": {"heartbeat_interval": 1000}}).to_string().as_bytes());
        loop {
            let mut head = [0; 2];
            if from.read_exact(&mut head).is_err() {
                return;
            }
            let mut long = (head[1] & 127) as usize;
            if long == 126 {
                let mut n = [0; 2];
                let _ = from.read_exact(&mut n);
                long = u16::from_be_bytes(n) as usize;
            }
            let mut mask = [0; 4];
            let _ = from.read_exact(&mut mask);
            let mut data = vec![0; long];
            let _ = from.read_exact(&mut data);
            data.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
            if head[0] & 15 == 8 {
                frame(&mut to, 8, &data);
                return;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&data) else { continue };
            self.0.lock().unwrap().said.push(v.clone());
            match v["op"].as_u64() {
                Some(1) => frame(&mut to, 1, br#"{"op":11}"#),
                Some(2) => {
                    assert_eq!(v["d"]["flags"], 4);
                    if v["d"]["token"] != KEY || self.0.lock().unwrap().refuse {
                        frame(&mut to, 8, &4004u16.to_be_bytes());
                        return;
                    }
                    let mut a = self.0.lock().unwrap();
                    (a.socket, a.seq) = (to.try_clone().ok(), 0);
                    drop(a);
                    self.event("READY", ready());
                }
                Some(6) => {
                    let mut a = self.0.lock().unwrap();
                    if a.refuse {
                        frame(&mut to, 8, &4004u16.to_be_bytes());
                        return;
                    }
                    assert!(v["d"]["session_id"] == "made-up" && v["d"]["seq"].as_u64() == Some(a.seq));
                    a.socket = to.try_clone().ok();
                    drop(a);
                    self.event("RESUMED", Value::Null);
                }
                Some(14) => {
                    let all = v["d"]["subscriptions"].as_object().unwrap();
                    let channel = all.values().next().unwrap()["member_list_channels"].as_object().unwrap().keys().next().unwrap().clone();
                    self.event("GUILD_MEMBER_LIST_UPDATE", members(&channel));
                }
                _ => {}
            }
        }
    }
}

/// The number after `before=` in the address that was asked for.
fn older(whole: &str) -> Option<u64> {
    whole.split("before=").nth(1)?.split('&').next()?.parse().ok()
}
