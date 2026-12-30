//! What is known of the account: communities, channels, people and messages. Fluxer tells it once at the beginning, and then each change.
//! After docs.fluxer.com.

use std::collections::HashMap;

use serde_json::Value;

use super::words::{self, Block};
use crate::{post, web};

/// The number of anything at Fluxer. Newer things have higher numbers.
pub type Snow = u64;

/// So many messages of a channel are kept while its newest ones are shown.
const MOST: usize = 300;
/// How many messages come at once.
pub const PAGE: usize = 50;
/// The largest size at which a picture in a message is shown.
const WIDE: f32 = 340.0;
const HIGH: f32 = 230.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mood {
    On,
    Busy,
    Away,
    #[default]
    Off,
}

#[derive(Clone, Default, Debug)]
pub struct User {
    pub name: String,
    /// The part of the address of the picture that changes with it.
    pub face: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Extra {
    /// A picture: where it comes from, its size here, and what is opened with a click.
    Picture { from: String, size: (f32, f32), name: String, link: String },
    File { name: String, size: u64, link: String },
    Link { title: String, about: String, link: String },
    /// The thread that began with this message.
    Thread(Snow, String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub name: String,
    /// The number of an emoji that a community made.
    pub own: Snow,
    pub count: u32,
    pub mine: bool,
}

impl Mark {
    /// How the emoji is written in an address.
    pub fn path(&self) -> String {
        let plain = if self.own == 0 { self.name.clone() } else { format!("{}:{}", self.name, self.own) };
        plain.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Message {
    pub id: Snow,
    pub who: Snow,
    /// The name that a program gave itself.
    pub alias: Option<String>,
    /// Seconds since 1970.
    pub at: u64,
    pub text: String,
    /// The same with what is bold and so on, if anything is.
    pub words: Vec<Block>,
    /// As it was written, for changing it. Not everything can be changed.
    pub raw: Option<String>,
    pub edited: bool,
    /// Said by Fluxer, such as that someone came.
    pub told: bool,
    /// At the beginning of a thread, a message of the channel that it is about.
    pub begins: bool,
    /// It calls the user.
    pub calls: bool,
    /// The message this one answers.
    pub reply: Option<(Snow, String)>,
    pub extras: Vec<Extra>,
    pub marks: Vec<Mark>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Load {
    #[default]
    Comes,
    Here,
    Failed(String),
}

#[derive(Default)]
pub struct Talk {
    pub messages: Vec<Message>,
    /// There are older ones, and they were asked for.
    pub more: bool,
    pub asked: bool,
    pub load: Load,
}

#[derive(Clone, Default, Debug)]
pub struct Channel {
    pub id: Snow,
    pub guild: Snow,
    pub name: String,
    pub topic: String,
    pub kind: i64,
    pub parent: Snow,
    place: i64,
    /// The newest message.
    pub last: Snow,
    /// The others in a private channel.
    pub people: Vec<Snow>,
    /// Who began this thread, and how many messages it has.
    pub owner: Snow,
    pub count: u64,
    pub joined: bool,
    muted: bool,
    /// Nobody wrote in it for a while, or it was closed. Writing opens it again, unless it is locked.
    pub closed: bool,
    pub locked: bool,
    /// Stays above the others.
    pub pinned: bool,
    /// The labels of this post.
    pub labels: Vec<Snow>,
    /// Those that posts of this forum can have, and whether they need one.
    pub choices: Vec<Label>,
    pub needs_label: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Label {
    pub id: Snow,
    pub name: String,
    /// Only moderators can give it.
    pub moderated: bool,
}

pub fn is_forum(kind: i64) -> bool {
    matches!(kind, 15 | 16)
}

/// The threads of a channel that were asked for. They are kept with the channels.
#[derive(Default)]
pub struct Board {
    pub load: Load,
    pub more: bool,
    pub asked: bool,
    /// How many came, so that the next ones can be asked for.
    pub came: usize,
}

impl Channel {
    pub fn is_text(&self) -> bool {
        matches!(self.kind, 0 | 5)
    }

    pub fn is_voice(&self) -> bool {
        matches!(self.kind, 2 | 13)
    }

    pub fn is_forum(&self) -> bool {
        is_forum(self.kind)
    }

    pub fn is_thread(&self) -> bool {
        matches!(self.kind, 10..=12)
    }

    fn read(d: &Value, guild: Snow) -> Channel {
        let (state, flags) = (&d["thread_metadata"], d["flags"].as_u64().unwrap_or(0));
        let label = |t: &Value| Label { id: id(&t["id"]), name: format!("{} {}", word(&t["emoji_name"]), word(&t["name"])).trim().into(), moderated: flag(&t["moderated"]) };
        Channel {
            id: id(&d["id"]),
            guild: if guild == 0 { id(&d["guild_id"]) } else { guild },
            name: word(&d["name"]),
            topic: word(&d["topic"]),
            kind: d["type"].as_i64().unwrap_or(-1),
            parent: id(&d["parent_id"]),
            place: d["position"].as_i64().unwrap_or(0),
            last: id(&d["last_message_id"]),
            people: list(&d["recipients"]).iter().map(|u| id(&u["id"])).collect(),
            owner: id(&d["owner_id"]),
            count: d["message_count"].as_u64().unwrap_or(0),
            joined: d["member"].is_object(),
            muted: flag(&d["member"]["muted"]),
            closed: flag(&state["archived"]),
            locked: flag(&state["locked"]),
            pinned: flags & 2 != 0,
            labels: list(&d["applied_tags"]).iter().map(id).collect(),
            choices: list(&d["available_tags"]).iter().map(label).collect(),
            needs_label: flags & 16 != 0,
        }
    }
}

#[derive(Default)]
pub struct Guild {
    pub id: Snow,
    pub name: String,
    pub icon: Option<String>,
    pub channels: Vec<Channel>,
    roles: HashMap<Snow, String>,
    /// Who is in which voice channel.
    voice: Vec<(Snow, Snow)>,
}

impl Guild {
    /// The text and voice channels by their groups. The first group has no name.
    pub fn groups(&self) -> Vec<(&str, Vec<&Channel>)> {
        let some = |parent: Snow| {
            let mut all: Vec<_> = self.channels.iter().filter(|c| c.parent == parent && (c.is_text() || c.is_voice() || c.is_forum())).collect();
            all.sort_by_key(|c| (c.is_voice(), c.place, c.id));
            all
        };
        let mut heads: Vec<_> = self.channels.iter().filter(|c| c.kind == 4).collect();
        heads.sort_by_key(|c| (c.place, c.id));
        let mut all = vec![("", some(0))];
        all.extend(heads.iter().map(|c| (&c.name[..], some(c.id))));
        all.retain(|g| !g.1.is_empty());
        all
    }

    /// The channel that is shown first.
    pub fn first(&self) -> Option<Snow> {
        self.groups().iter().flat_map(|g| &g.1).find(|c| c.is_text()).map(|c| c.id)
    }

    /// The threads of a channel: the pinned ones, and then those with the newest messages.
    pub fn threads(&self, channel: Snow) -> Vec<&Channel> {
        let mut all: Vec<_> = self.channels.iter().filter(|c| c.parent == channel && c.is_thread()).collect();
        all.sort_by_key(|c| std::cmp::Reverse((c.pinned, c.last.max(c.id))));
        all
    }

    pub fn voices(&self, channel: Snow) -> impl Iterator<Item = Snow> + '_ {
        self.voice.iter().filter(move |v| v.1 == channel).map(|v| v.0)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Row {
    Head(String, u64),
    One(Snow),
}

pub const FRIEND: i64 = 1;
pub const BLOCKED: i64 = 2;
pub const ASKS: i64 = 3;
pub const ASKED: i64 = 4;

#[derive(Default)]
pub struct State {
    /// Where pictures come from. No other address is asked for one, so that nobody learns who reads what.
    pub media: String,
    pub me: Snow,
    pub users: HashMap<Snow, User>,
    /// Names in a community.
    nicks: HashMap<(Snow, Snow), String>,
    pub moods: HashMap<Snow, (Mood, String)>,
    pub guilds: Vec<Guild>,
    pub directs: Vec<Channel>,
    /// Friends, those who ask to be one, and those the user blocked.
    pub ties: HashMap<Snow, i64>,
    /// Up to which message a channel was read, and how many of the others call the user.
    reads: HashMap<Snow, (Snow, u32)>,
    pub talks: HashMap<Snow, Talk>,
    pub boards: HashMap<Snow, Board>,
    /// The first message of each post.
    pub firsts: HashMap<Snow, Message>,
    /// The members beside a channel.
    pub members: (Snow, Vec<Row>),
    /// Who writes where, and until when that is shown.
    pub typing: Vec<(Snow, Snow, f64)>,
    /// What the user wants to hear of a community, or of private channels, which have the number 0.
    quiet: HashMap<Snow, Value>,
}

pub fn id(v: &Value) -> Snow {
    v.as_str().and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

/// One line without signs that hide something.
fn word(v: &Value) -> String {
    post::one_line(v.as_str().unwrap_or_default())
}

fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

/// The seconds since 1970 of a time such as `2026-12-26T18:17:45.123Z`.
fn seconds(v: &Value) -> u64 {
    let n = |from: usize, to: usize| v.as_str().and_then(|s| s.get(from..to)?.parse::<i64>().ok()).unwrap_or(0);
    let (y, m, d) = (n(0, 4), n(5, 7), n(8, 10));
    // The year begins in March, so that the leap day is its last one.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1 - 719_468;
    (days * 86_400 + n(11, 13) * 3600 + n(14, 16) * 60 + n(17, 19)).max(0) as u64
}

/// The addresses in a text.
pub fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '|' | '"')).filter_map(|w| {
        let w = &w[w.find("https://").or_else(|| w.find("http://"))?..];
        let w = w.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', ']']);
        // A bracket belongs to it only if it was opened in it.
        let w = if w.contains('(') { w } else { w.trim_end_matches(')') };
        (w.len() > 10 && web::is_link(w)).then_some(w)
    })
}

/// How large a picture is shown, without making it larger.
fn sized(d: &Value) -> Option<(f32, f32)> {
    let (w, h) = (d["width"].as_f64()? as f32, d["height"].as_f64()? as f32);
    let scale = (WIDE / w).min(HIGH / h).min(1.0);
    (w >= 1.0 && h >= 1.0).then(|| ((w * scale).max(8.0).round(), (h * scale).max(8.0).round()))
}

impl State {
    pub fn name(&self, guild: Snow, who: Snow) -> String {
        self.nicks.get(&(guild, who)).cloned().or_else(|| self.users.get(&who).map(|u| u.name.clone())).unwrap_or_else(|| "Someone".into())
    }

    pub fn guild(&self, guild: Snow) -> Option<&Guild> {
        self.guilds.iter().find(|g| g.id == guild)
    }

    pub fn channel(&self, id: Snow) -> Option<&Channel> {
        self.directs.iter().chain(self.guilds.iter().flat_map(|g| &g.channels)).find(|c| c.id == id)
    }

    fn channel_mut(&mut self, id: Snow) -> Option<&mut Channel> {
        self.directs.iter_mut().chain(self.guilds.iter_mut().flat_map(|g| &mut g.channels)).find(|c| c.id == id)
    }

    /// The name of any channel.
    pub fn title(&self, c: &Channel) -> String {
        match c.kind {
            999 => "My Notes".into(),
            _ if !c.name.is_empty() => c.name.clone(),
            _ => c.people.iter().map(|p| self.name(0, *p)).collect::<Vec<_>>().join(", "),
        }
    }

    /// The channel in which a thread is, and else the channel itself.
    pub fn base(&self, channel: Snow) -> Snow {
        self.channel(channel).filter(|c| c.is_thread()).map_or(channel, |c| c.parent)
    }

    pub fn is_new(&self, c: &Channel) -> bool {
        // Of the threads, only those count that the user takes part in.
        (!c.is_thread() || c.joined) && self.reads.get(&c.id).is_some_and(|r| c.last > r.0)
    }

    pub fn calls(&self, channel: Snow) -> u32 {
        self.reads.get(&channel).map_or(0, |r| r.1)
    }

    /// The private channels, the one with the newest message first.
    pub fn directs(&self) -> Vec<&Channel> {
        let mut all: Vec<_> = self.directs.iter().collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.last));
        all
    }

    /// Those with this tie, by their names.
    pub fn tied(&self, tie: i64) -> Vec<Snow> {
        let mut all: Vec<_> = self.ties.iter().filter(|t| *t.1 == tie).map(|t| *t.0).collect();
        all.sort_by_cached_key(|w| (self.name(0, *w).to_lowercase(), *w));
        all
    }

    pub fn face(&self, who: Snow) -> Option<String> {
        self.users.get(&who)?.face.as_ref().map(|f| format!("{}/avatars/{who}/{f}.png?size=128&animated=false", self.media))
    }

    pub fn icon(&self, guild: &Guild) -> Option<String> {
        guild.icon.as_ref().map(|i| format!("{}/icons/{}/{i}.png?size=256&animated=false", self.media, guild.id))
    }

    pub fn emoji(&self, own: Snow) -> String {
        format!("{}/emojis/{own}.png?size=48", self.media)
    }

    /// The user has seen all of a channel. Returns the newest message if it was new.
    pub fn seen(&mut self, channel: Snow) -> Option<Snow> {
        let last = self.channel(channel)?.last;
        let r = self.reads.entry(channel).or_default();
        let new = last > r.0 || r.1 > 0;
        *r = (last.max(r.0), 0);
        (new && last > 0).then_some(last)
    }

    fn meet(&mut self, u: &Value) -> Snow {
        let who = id(&u["id"]);
        // At the beginning, some come with nothing but their number.
        if who != 0 && u["username"].is_string() {
            let name = [&u["global_name"], &u["username"]].map(word).into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            let face = u["avatar"].as_str().filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).map(Into::into);
            self.users.insert(who, User { name, face });
        }
        who
    }

    fn member(&mut self, guild: Snow, who: Snow, m: &Value) {
        let nick = word(&m["nick"]);
        if !nick.is_empty() {
            self.nicks.insert((guild, who), nick);
        } else if !m.is_null() {
            self.nicks.remove(&(guild, who));
        }
    }

    fn mood(&mut self, p: &Value) {
        let who = self.meet(&p["user"]);
        self.moods.insert(who, mood(p));
    }

    fn tie(&mut self, r: &Value) {
        self.meet(&r["user"]);
        self.ties.insert(id(&r["id"]), r["type"].as_i64().unwrap_or(0));
    }

    fn direct(&mut self, d: &Value) {
        list(&d["recipients"]).iter().for_each(|u| _ = self.meet(u));
        let c = Channel::read(d, 0);
        self.directs.retain(|o| o.id != c.id);
        self.reads.entry(c.id).or_insert((c.last, 0));
        self.directs.push(c);
    }

    fn join(&mut self, d: &Value) {
        let guild = id(&d["id"]);
        if flag(&d["unavailable"]) || guild == 0 {
            return;
        }
        for m in list(&d["members"]) {
            let who = self.meet(&m["user"]);
            self.member(guild, who, m);
        }
        let g = Guild {
            id: guild,
            name: word(&d["properties"]["name"]),
            icon: d["properties"]["icon"].as_str().filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).map(Into::into),
            channels: list(&d["channels"]).iter().chain(list(&d["threads"])).map(|c| Channel::read(c, guild)).collect(),
            roles: list(&d["roles"]).iter().map(|r| (id(&r["id"]), word(&r["name"]))).collect(),
            voice: list(&d["voice_states"]).iter().map(|v| (id(&v["user_id"]), id(&v["channel_id"]))).collect(),
        };
        for c in &g.channels {
            // A channel that was never opened isn't new, else a large community would be full of new ones.
            self.reads.entry(c.id).or_insert((c.last, 0));
        }
        match self.guilds.iter_mut().find(|o| o.id == guild) {
            Some(o) => {
                // Threads that aren't in use are not told of again.
                let old = std::mem::take(&mut o.channels).into_iter().filter(|c| c.is_thread() && g.channels.iter().all(|n| n.id != c.id) && g.channels.iter().any(|n| n.id == c.parent));
                let old: Vec<_> = old.map(|c| Channel { closed: true, joined: false, ..c }).collect();
                *o = g;
                o.channels.extend(old);
            }
            None => self.guilds.push(g),
        }
    }

    /// The names in place of the numbers in a text.
    fn plain(&self, guild: Snow, text: &str) -> String {
        let (mut out, mut rest) = (String::new(), text);
        while let Some(at) = rest.find('<') {
            out += &rest[..at];
            rest = &rest[at..];
            let Some(end) = rest.find('>') else { break };
            let inner = &rest[1..end];
            let number = |s: &str| s.parse::<Snow>().ok();
            let name = if let Some(role) = inner.strip_prefix("@&").and_then(number) {
                Some(format!("@{}", self.guild(guild).and_then(|g| g.roles.get(&role)).map_or("a role", |r| r)))
            } else if let Some(who) = inner.strip_prefix('@').and_then(|s| number(s.trim_start_matches('!'))) {
                Some(format!("@{}", self.name(guild, who)))
            } else if let Some(c) = inner.strip_prefix('#').and_then(number) {
                Some(format!("#{}", self.channel(c).map_or("a channel", |c| &c.name)))
            } else if let Some((name, own)) = inner.trim_start_matches("a:").trim_start_matches(':').split_once(':')
                && number(own).is_some()
            {
                Some(format!(":{name}:"))
            } else {
                None
            };
            match name {
                Some(n) => {
                    out += &n;
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push('<');
                    rest = &rest[1..];
                }
            }
        }
        out + rest
    }

    /// The address of a small version of a picture, if it is one of Fluxer.
    fn small(&self, url: &str, (w, h): (f32, f32)) -> Option<String> {
        let ours = !self.media.is_empty() && url.strip_prefix(&self.media).is_some_and(|r| r.starts_with('/')) && web::is_link(url);
        // Twice as large, for screens with small pixels.
        ours.then(|| format!("{url}{}format=png&animated=false&width={}&height={}", if url.contains('?') { '&' } else { '?' }, w * 2.0, h * 2.0))
    }

    fn extras(&self, d: &Value, text: &str, out: &mut Vec<Extra>) {
        for a in list(&d["attachments"]) {
            let (name, link) = (word(&a["filename"]), a["url"].as_str().unwrap_or_default().to_string());
            let picture = a["content_type"].as_str().is_some_and(|t| t.starts_with("image/")) && !flag(&a["nsfw"]) && !name.starts_with("SPOILER_");
            out.push(match sized(a).filter(|_| picture).and_then(|s| Some((s, self.small(&link, s)?))) {
                Some((size, from)) => Extra::Picture { from, size, name, link },
                None => Extra::File { name, size: a["size"].as_u64().unwrap_or(0), link },
            });
        }
        for s in list(&d["stickers"]) {
            out.push(Extra::Link { title: format!("Sticker: {}", word(&s["name"])), about: String::new(), link: String::new() });
        }
        let mut shown = Vec::new();
        for e in list(&d["embeds"]) {
            let link = e["url"].as_str().unwrap_or_default().to_string();
            let media = [&e["image"], &e["thumbnail"]].into_iter().find(|m| m.is_object());
            let picture = media.filter(|_| !flag(&e["nsfw"])).and_then(|m| {
                let size = sized(m)?;
                Some(Extra::Picture { from: self.small(m["proxy_url"].as_str()?, size)?, size, name: word(&e["title"]), link: link.clone() })
            });
            let title = [&e["title"], &e["author"]["name"], &e["provider"]["name"]].map(word).into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            let about = word(&e["description"]);
            shown.push(link.clone());
            if !title.is_empty() || !about.is_empty() {
                out.push(Extra::Link { title: if title.is_empty() { link.clone() } else { title }, about, link });
            }
            out.extend(picture);
        }
        for l in links(text) {
            if !shown.iter().any(|s| s == l) {
                shown.push(l.into());
                out.push(Extra::Link { title: l.split_once("://").map_or(l, |s| s.1).trim_end_matches('/').into(), about: String::new(), link: l.into() });
            }
        }
        // Nobody can fill the page with one message.
        out.truncate(12);
    }

    fn message(&mut self, guild: Snow, d: &Value) -> Message {
        if d["type"] == 21 && d["referenced_message"].is_object() {
            let m = self.message(guild, &d["referenced_message"]);
            let extras = m.extras.into_iter().filter(|e| !matches!(e, Extra::Thread(..))).collect();
            return Message { id: id(&d["id"]), begins: true, raw: None, marks: Vec::new(), calls: false, extras, ..m };
        }
        let who = self.meet(&d["author"]);
        let hook = d["webhook_id"].is_string();
        if !hook {
            self.member(guild, who, &d["member"]);
        }
        for u in list(&d["mentions"]).iter().chain(list(&d["users"])) {
            self.meet(u);
        }
        let first = d["referenced_message"].is_object().then(|| {
            let r = &d["referenced_message"];
            let who = self.meet(&r["author"]);
            (who, words::flat(&self.plain(guild, r["content"].as_str().unwrap_or_default())))
        });
        let raw = d["content"].as_str().unwrap_or_default();
        let mut text = post::clean(&self.plain(guild, raw));
        let mut extras = Vec::new();
        self.extras(d, raw, &mut extras);
        for s in list(&d["message_snapshots"]) {
            let more = s["content"].as_str().unwrap_or_default();
            text = format!("{text}\nForwarded: {}", post::clean(&self.plain(guild, more))).trim().into();
            self.extras(s, more, &mut extras);
        }
        let kind = d["type"].as_i64().unwrap_or(0);
        let told = match kind {
            0 | 19 => "",
            1 => "added someone.",
            2 => "left, or removed someone.",
            3 => "started a call.",
            4 => "changed the name.",
            5 => "changed the picture.",
            6 => "pinned a message.",
            7 => "is here now. Say hello!",
            18 => "began a thread:",
            21 => "began this thread.",
            27..=31 => "did something on the stage.",
            46 => "\u{2019}s poll has ended.",
            _ => "did something this program doesn\u{2019}t know yet.",
        };
        if !told.is_empty() {
            text = if kind == 18 { format!("{told} {}", post::one_line(&text)) } else { told.into() };
        } else if d["poll"].is_object() {
            text = format!("{text}\nPoll: {} (vote in Fluxer)", word(&d["poll"]["question"]["text"])).trim().into();
        }
        if d["thread"].is_object() {
            let t = &d["thread"];
            self.put(guild, t);
            extras.push(Extra::Thread(id(&t["id"]), word(&t["name"])));
        }
        let same = matches!(kind, 0 | 19) && !hook && !d["poll"].is_object() && list(&d["message_snapshots"]).is_empty();
        Message {
            words: if told.is_empty() { words::read(&text) } else { Vec::new() },
            raw: same.then(|| raw.to_string()),
            id: id(&d["id"]),
            who,
            alias: hook.then(|| word(&d["author"]["username"])),
            at: seconds(&d["timestamp"]),
            text,
            edited: d["edited_timestamp"].is_string(),
            told: !told.is_empty(),
            begins: false,
            calls: who != self.me && (flag(&d["mention_everyone"]) || list(&d["mentions"]).iter().any(|u| id(&u["id"]) == self.me)),
            reply: first,
            extras,
            marks: list(&d["reactions"])
                .iter()
                .map(|r| Mark { name: word(&r["emoji"]["name"]), own: id(&r["emoji"]["id"]), count: r["count"].as_u64().unwrap_or(1) as u32, mine: flag(&r["me"]) })
                .collect(),
        }
    }

    /// Messages that were asked for, the newest first. `before` is where older ones were wanted.
    pub fn page(&mut self, channel: Snow, before: Option<Snow>, got: Result<Value, String>) {
        let guild = self.channel(channel).map_or(0, |c| c.guild);
        let got = got.map(|v| list(&v).iter().rev().map(|m| self.message(guild, m)).collect::<Vec<_>>());
        let talk = self.talks.entry(channel).or_default();
        talk.asked = false;
        match got {
            Ok(mut new) => {
                talk.more = new.len() >= PAGE;
                talk.load = Load::Here;
                // What came in the meantime is newer.
                let from = if before.is_some() { talk.messages.first().map(|m| m.id) } else { None };
                let last = new.last().map_or(0, |m| m.id);
                if let Some(from) = from {
                    new.retain(|m| m.id < from);
                    new.append(&mut talk.messages);
                } else {
                    new.extend(std::mem::take(&mut talk.messages).into_iter().filter(|m| m.id > last));
                }
                talk.messages = new;
            }
            // Older ones are asked for again by scrolling.
            Err(_) if before.is_some() => {}
            Err(e) => talk.load = Load::Failed(e),
        }
    }

    /// Threads that were asked for, after the first `from` ones.
    pub fn board(&mut self, channel: Snow, from: usize, got: Result<Value, String>) {
        let guild = self.channel(channel).map_or(0, |c| c.guild);
        let got = got.map(|v| {
            list(&v["threads"]).iter().for_each(|t| self.put(guild, t));
            self.joined(&v["members"]);
            for m in list(&v["first_messages"]) {
                self.first(guild, m);
            }
            (list(&v["threads"]).len(), flag(&v["has_more"]))
        });
        let b = self.boards.entry(channel).or_default();
        b.asked = false;
        match got {
            Ok((n, more)) => *b = Board { load: Load::Here, more: more && n > 0, asked: false, came: from + n },
            Err(_) if from > 0 => b.more = false,
            Err(e) => b.load = Load::Failed(e),
        }
    }

    fn first(&mut self, guild: Snow, m: &Value) {
        let one = self.message(guild, m);
        self.firsts.insert(id(&m["channel_id"]), one);
    }

    /// The threads in which the user takes part.
    fn joined(&mut self, members: &Value) {
        for m in list(members) {
            let mine = m["user_id"].is_null() || id(&m["user_id"]) == self.me;
            if let Some(c) = self.channel_mut(id(&m["id"])).filter(|_| mine) {
                (c.joined, c.muted) = (true, flag(&m["muted"]));
            }
        }
    }

    fn react(&mut self, d: &Value, e: &Value, who: Snow, add: bool) {
        let mine = who == self.me;
        let Some(m) = self.talks.get_mut(&id(&d["channel_id"])).and_then(|t| t.messages.iter_mut().find(|m| m.id == id(&d["message_id"]))) else { return };
        let (name, own) = (word(&e["name"]), id(&e["id"]));
        match m.marks.iter_mut().find(|k| k.own == own && (own != 0 || k.name == name)) {
            // The own ones were already shown when they were clicked.
            Some(k) if mine && k.mine == add => {}
            Some(k) => {
                k.count = if add { k.count + 1 } else { k.count.saturating_sub(1) };
                k.mine = if mine { add } else { k.mine };
            }
            None if add => m.marks.push(Mark { name, own, count: 1, mine }),
            None => {}
        }
        m.marks.retain(|k| k.count > 0);
    }

    /// Takes in what Fluxer told, at this time of the window.
    pub fn take(&mut self, kind: &str, d: &Value, time: f64) {
        let guild = id(&d["guild_id"]);
        match kind {
            "READY" => {
                *self = State { media: std::mem::take(&mut self.media), ..State::default() };
                self.me = self.meet(&d["user"]);
                list(&d["users"]).iter().for_each(|u| _ = self.meet(u));
                for r in list(&d["read_states"]) {
                    self.reads.insert(id(&r["id"]), (id(&r["last_message_id"]), r["mention_count"].as_u64().unwrap_or(0) as u32));
                }
                list(&d["guilds"]).iter().for_each(|g| self.join(g));
                list(&d["private_channels"]).iter().for_each(|c| self.direct(c));
                list(&d["relationships"]).iter().for_each(|r| self.tie(r));
                list(&d["presences"]).iter().for_each(|p| self.mood(p));
                list(&d["user_guild_settings"]).iter().for_each(|s| self.hush(s));
                self.sort(&d["user_settings"]);
                if let Some(s) = list(&d["sessions"]).first() {
                    self.moods.insert(self.me, mood(s));
                }
            }
            "SESSIONS_REPLACE" => {
                if let Some(s) = list(d).first() {
                    self.moods.insert(self.me, mood(s));
                }
            }
            "USER_GUILD_SETTINGS_UPDATE" => self.hush(d),
            "USER_UPDATE" => _ = self.meet(d),
            "USER_SETTINGS_UPDATE" => self.sort(d),
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => self.tie(d),
            "RELATIONSHIP_REMOVE" => _ = self.ties.remove(&id(&d["id"])),
            "PRESENCE_UPDATE" => self.mood(d),
            "GUILD_CREATE" | "GUILD_SYNC" => self.join(d),
            "GUILD_UPDATE" => {
                if let Some(g) = self.guilds.iter_mut().find(|g| g.id == id(&d["id"])) {
                    g.name = word(&d["name"]);
                    g.icon = d["icon"].as_str().filter(|a| a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).map(Into::into);
                }
            }
            "GUILD_DELETE" => self.guilds.retain(|g| g.id != id(&d["id"])),
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" if guild == 0 => self.direct(d),
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => self.put(guild, d),
            "CHANNEL_UPDATE_BULK" => list(&d["channels"]).iter().for_each(|c| self.put(guild, c)),
            "CHANNEL_DELETE" | "THREAD_DELETE" => {
                let gone = id(&d["id"]);
                self.directs.retain(|c| c.id != gone);
                // Its threads go with it.
                self.guilds.iter_mut().for_each(|g| g.channels.retain(|c| c.id != gone && !(c.is_thread() && c.parent == gone)));
                self.talks.remove(&gone);
            }
            "THREAD_CREATE" => {
                self.put(guild, d);
                if let Some(f) = self.channel_mut(id(&d["parent_id"])).filter(|f| f.is_forum()) {
                    f.last = f.last.max(id(&d["id"]));
                }
            }
            "THREAD_UPDATE" => self.put(guild, d),
            "THREAD_LIST_SYNC" => {
                let (now, some) = (list(&d["threads"]), list(&d["channel_ids"]));
                if let Some(g) = self.guilds.iter_mut().find(|g| g.id == guild) {
                    for c in g.channels.iter_mut().filter(|c| c.is_thread() && (some.is_empty() || some.iter().any(|s| id(s) == c.parent))) {
                        c.closed |= now.iter().all(|t| id(&t["id"]) != c.id);
                    }
                }
                now.iter().for_each(|t| self.put(guild, t));
                self.joined(&d["members"]);
            }
            "THREAD_MEMBER_UPDATE" => self.joined(&Value::Array(vec![d.clone()])),
            "THREAD_MEMBERS_UPDATE" => {
                let me = self.me;
                if let Some(c) = self.channel_mut(id(&d["id"])) {
                    c.joined |= list(&d["added_members"]).iter().any(|m| id(&m["user_id"]) == me);
                    c.joined &= !list(&d["removed_member_ids"]).iter().any(|w| id(w) == me);
                }
            }
            "VOICE_STATE_UPDATE" => {
                let (who, to) = (id(&d["user_id"]), id(&d["channel_id"]));
                let known = self.meet(&d["member"]["user"]);
                self.member(guild, known, &d["member"]);
                if let Some(g) = self.guilds.iter_mut().find(|g| g.id == guild) {
                    g.voice.retain(|v| v.0 != who);
                    if to != 0 {
                        g.voice.push((who, to));
                    }
                }
            }
            "GUILD_MEMBER_LIST_UPDATE" => self.seat(guild, d),
            "PASSIVE_UPDATES" => {
                for (c, last) in d["channels"].as_object().into_iter().flatten() {
                    if let Some(c) = self.channel_mut(c.parse().unwrap_or(0)) {
                        c.last = c.last.max(id(last));
                    }
                }
            }
            // The own message, as the answer to sending it.
            "MESSAGE_CREATE" | "SENT" => {
                let channel = id(&d["channel_id"]);
                let guild = self.channel(channel).map_or(guild, |c| c.guild);
                let m = self.message(guild, d);
                self.typing.retain(|t| (t.0, t.1) != (channel, m.who));
                if let Some(c) = self.channel_mut(channel) {
                    c.count += (c.is_thread() && m.id > c.last && m.id != channel) as u64;
                    c.last = c.last.max(m.id);
                }
                // The first message of a post has its number.
                if m.id == channel {
                    self.firsts.insert(channel, m.clone());
                }
                let (me, blocked) = (m.who == self.me, self.ties.get(&m.who) == Some(&BLOCKED));
                let r = self.reads.entry(channel).or_default();
                if me || (blocked && r.1 == 0) {
                    *r = (m.id, 0);
                } else if (m.calls || guild == 0) && !blocked {
                    r.1 += 1;
                }
                if let Some(t) = self.talks.get_mut(&channel)
                    && t.messages.iter().all(|o| o.id != m.id)
                {
                    t.messages.push(m);
                    if t.messages.len() > 2 * MOST {
                        t.messages.drain(..MOST);
                        t.more = true;
                    }
                }
            }
            "MESSAGE_UPDATE" => {
                let guild = self.channel(id(&d["channel_id"])).map_or(guild, |c| c.guild);
                let mut m = self.message(guild, d);
                if let Some(o) = self.talks.get_mut(&id(&d["channel_id"])).and_then(|t| t.messages.iter_mut().find(|o| o.id == m.id)) {
                    if !d["reactions"].is_array() {
                        m.marks = std::mem::take(&mut o.marks);
                    }
                    *o = m;
                }
            }
            "MESSAGE_DELETE" => {
                if let Some(t) = self.talks.get_mut(&id(&d["channel_id"])) {
                    t.messages.retain(|m| m.id != id(&d["id"]));
                }
            }
            "MESSAGE_DELETE_BULK" => {
                if let Some(t) = self.talks.get_mut(&id(&d["channel_id"])) {
                    t.messages.retain(|m| !list(&d["ids"]).iter().any(|i| id(i) == m.id));
                }
            }
            "MESSAGE_ACK" => {
                self.reads.insert(id(&d["channel_id"]), (id(&d["message_id"]), d["mention_count"].as_u64().unwrap_or(0) as u32));
            }
            "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => self.react(d, &d["emoji"], id(&d["user_id"]), kind.ends_with("ADD")),
            "MESSAGE_REACTION_ADD_MANY" => list(&d["reactions"]).iter().for_each(|r| self.react(d, &r["emoji"], id(&r["user_id"]), true)),
            "MESSAGE_REACTION_REMOVE_ALL" => {
                if let Some(m) = self.talks.get_mut(&id(&d["channel_id"])).and_then(|t| t.messages.iter_mut().find(|m| m.id == id(&d["message_id"]))) {
                    m.marks.clear();
                }
            }
            "TYPING_START" => {
                let (channel, who) = (id(&d["channel_id"]), id(&d["user_id"]));
                let known = self.meet(&d["member"]["user"]);
                self.member(guild, known, &d["member"]);
                self.typing.retain(|t| (t.0, t.1) != (channel, who) && t.2 > time);
                if who != self.me && self.ties.get(&who) != Some(&BLOCKED) {
                    self.typing.push((channel, who, time + 9.0));
                }
            }
            _ => {}
        }
    }

    fn hush(&mut self, d: &Value) {
        let old = self.quiet.entry(id(&d["guild_id"])).or_default();
        if d["version"].as_i64() >= old["version"].as_i64() {
            *old = d.clone();
        }
    }

    /// Whether the user wants to hear nothing of a channel.
    fn is_quiet(&self, guild: Snow, channel: Snow) -> bool {
        let all = self.quiet.get(&guild).unwrap_or(&Value::Null);
        let quiet = |s: &Value| {
            let end = &s["mute_config"]["end_time"];
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
            s["message_notifications"] == 2 || (flag(&s["muted"]) && (!end.is_string() || seconds(end) > now))
        };
        let up = |c: Snow| self.channel(c).map_or(0, |c| c.parent);
        let muted = self.channel(channel).is_some_and(|c| c.muted);
        // A thread, its channel, and the group of that.
        muted || quiet(all) || [channel, up(channel), up(up(channel))].iter().any(|c| quiet(&all["channel_overrides"][c.to_string()]))
    }

    /// Who writes and what, if this new message is one that the user wants to hear of: a private one, or one that calls them.
    pub fn ring(&mut self, d: &Value) -> Option<(String, String)> {
        let channel = id(&d["channel_id"]);
        let guild = self.channel(channel).map_or(id(&d["guild_id"]), |c| c.guild);
        let m = self.message(guild, d);
        let all_only = flag(&d["mention_everyone"]) && !list(&d["mentions"]).iter().any(|u| id(&u["id"]) == self.me);
        let calls = m.calls && !(all_only && self.quiet.get(&guild).is_some_and(|q| flag(&q["suppress_everyone"])));
        let busy = self.moods.get(&self.me).is_some_and(|m| m.0 == Mood::Busy);
        if m.told || m.who == self.me || busy || !(guild == 0 || calls) || self.ties.get(&m.who) == Some(&BLOCKED) || self.is_quiet(guild, channel) {
            return None;
        }
        let name = m.alias.unwrap_or_else(|| self.name(guild, m.who));
        let place = self.channel(channel).filter(|_| guild != 0).map_or(String::new(), |c| format!(" (#{})", c.name));
        let text = match m.extras.first() {
            _ if !m.text.is_empty() => words::flat(&m.text),
            Some(Extra::Picture { .. }) => "Sent a picture.".into(),
            _ => "Sent a file.".into(),
        };
        Some((name + &place, text))
    }

    /// Those who can be called in a channel: who is in it, is listed beside it, or wrote there.
    pub fn around(&self, guild: Snow, channel: Snow) -> Vec<(String, Snow)> {
        let mut all: Vec<Snow> = self.channel(channel).map(|c| c.people.clone()).unwrap_or_default();
        if self.members.0 == self.base(channel) {
            all.extend(self.members.1.iter().filter_map(|r| if let Row::One(w) = r { Some(*w) } else { None }));
        }
        all.extend(self.talks.get(&channel).into_iter().flat_map(|t| &t.messages).filter(|m| m.alias.is_none()).map(|m| m.who));
        all.sort();
        all.dedup();
        let mut all: Vec<_> = all.into_iter().filter(|w| *w != self.me).map(|w| (self.name(guild, w), w)).collect();
        all.sort();
        all
    }

    /// The numbers in place of the names after an @, which is how Fluxer wants them.
    pub fn call(&self, guild: Snow, channel: Snow, text: &str) -> String {
        let mut names = if text.contains('@') { self.around(guild, channel) } else { Vec::new() };
        // "Ann Lee" comes before "Ann".
        names.sort_by_key(|n| std::cmp::Reverse(n.0.len()));
        let (mut out, mut rest) = (String::new(), text);
        while let Some(at) = rest.find('@') {
            out += &rest[..at];
            rest = &rest[at + 1..];
            let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            let found = names.iter().find(|n| !word(out.chars().next_back()) && rest.strip_prefix(&n.0[..]).is_some_and(|r| !word(r.chars().next())));
            match found {
                Some((name, who)) => {
                    out += &format!("<@{who}>");
                    rest = &rest[name.len()..];
                }
                None => out.push('@'),
            }
        }
        out + rest
    }

    fn put(&mut self, guild: Snow, d: &Value) {
        let mut c = Channel::read(d, guild);
        self.reads.entry(c.id).or_insert((c.last, 0));
        if let Some(g) = self.guilds.iter_mut().find(|g| g.id == guild) {
            // Whether the user takes part isn't told each time.
            if let Some(o) = g.channels.iter().find(|o| o.id == c.id && c.is_thread() && !d["member"].is_object()) {
                (c.joined, c.muted) = (o.joined, o.muted);
            }
            g.channels.retain(|o| o.id != c.id);
            g.channels.push(c);
        }
    }

    /// The members as Fluxer lists them, of which the first hundred lines were asked for.
    fn seat(&mut self, guild: Snow, d: &Value) {
        let channel = id(&d["channel_id"]);
        let mut rows = Vec::new();
        for i in list(&d["ops"]).iter().filter(|o| o["op"] == "SYNC").flat_map(|o| list(&o["items"])) {
            let (g, m) = (&i["group"], &i["member"]);
            if g.is_object() {
                let name = match g["id"].as_str().unwrap_or_default() {
                    w @ ("online" | "offline") => w.to_string(),
                    role => self.guild(guild).and_then(|g| g.roles.get(&role.parse().ok()?)).cloned().unwrap_or_default(),
                };
                rows.push(Row::Head(name, g["count"].as_u64().unwrap_or(0)));
            } else {
                let who = self.meet(&m["user"]);
                self.member(guild, who, m);
                self.moods.insert(who, mood(&m["presence"]));
                rows.push(Row::One(who));
            }
        }
        self.members = (channel, rows);
    }

    /// The communities in the order that the user gave them.
    fn sort(&mut self, settings: &Value) {
        let order: Vec<Snow> = list(&settings["guild_folders"]).iter().flat_map(|f| list(&f["guild_ids"])).map(id).collect();
        self.guilds.sort_by_key(|g| order.iter().position(|o| *o == g.id).unwrap_or(0));
    }
}

fn mood(p: &Value) -> (Mood, String) {
    let mood = match p["status"].as_str() {
        Some("online") => Mood::On,
        Some("idle") => Mood::Away,
        Some("dnd") => Mood::Busy,
        _ => Mood::Off,
    };
    let own = &p["custom_status"];
    let sign = if own["emoji_id"].is_string() { String::new() } else { word(&own["emoji_name"]) };
    (mood, format!("{sign} {}", word(&own["text"])).trim().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_times_and_links() {
        assert_eq!(seconds(&json!("1970-01-01T00:00:00Z")), 0);
        assert_eq!(seconds(&json!("2024-02-29T12:30:05.123Z")), 1_709_209_805);
        assert_eq!((seconds(&json!("no time")), seconds(&json!(null))), (0, 0));
        let all: Vec<_> = links("see https://a.example/x, (http://b.example/y) and <https://c.example/z_(1)> ftp://no").collect();
        assert_eq!(all, ["https://a.example/x", "http://b.example/y", "https://c.example/z_(1)"]);
        let heart = Mark { name: "\u{2764}".into(), own: 0, count: 1, mine: false };
        assert_eq!((heart.path(), Mark { name: "a_b".into(), own: 7, ..heart }.path()), ("%E2%9D%A4".into(), "a%5Fb%3A7".into()));
    }

    fn known() -> State {
        let mut s = State { media: "https://media.example".into(), ..State::default() };
        let user = |n: u64, name: &str| json!({"id": n.to_string(), "username": name, "global_name": null, "avatar": null});
        s.take(
            "READY",
            &json!({
                "user": user(1, "me"), "users": [user(2, "ella"), user(3, "marco")],
                "guilds": [
                    {"id": "10", "properties": {"name": "One", "icon": "abc"}, "roles": [{"id": "40", "name": "Crew"}], "channels": [
                        {"id": "20", "type": 0, "name": "late", "position": 2, "last_message_id": "100"},
                        {"id": "21", "type": 0, "name": "early", "position": 1, "last_message_id": "90"},
                        {"id": "22", "type": 4, "name": "Group", "position": 0},
                        {"id": "23", "type": 2, "name": "Talk", "position": 0, "parent_id": "22"},
                        {"id": "24", "type": 0, "name": "inside", "position": 5, "parent_id": "22"}
                    ], "members": [{"user": {"id": "2"}, "nick": "Ella B."}], "voice_states": [{"user_id": "2", "channel_id": "23"}]},
                    {"id": "11", "properties": {"name": "Two"}}, {"id": "12", "unavailable": true}
                ],
                "private_channels": [{"id": "30", "type": 1, "recipients": [user(2, "ella")], "last_message_id": "50"}],
                "relationships": [{"id": "2", "type": 1}, {"id": "3", "type": 2}],
                "presences": [{"user": {"id": "2"}, "status": "dnd", "custom_status": {"text": "busy"}}],
                "read_states": [{"id": "20", "last_message_id": "99", "mention_count": 2}],
                "sessions": [{"session_id": "all", "status": "online"}],
                "user_settings": {"guild_folders": [{"id": -1, "guild_ids": ["11", "10"]}]}
            }),
            0.0,
        );
        s
    }

    #[test]
    fn knows_threads() {
        let mut s = known();
        let thread = |id: u64, last: u64, closed: bool| json!({"id": id.to_string(), "type": 11, "guild_id": "10", "parent_id": "20", "name": "t", "last_message_id": last.to_string(), "thread_metadata": {"archived": closed}});
        let names = |s: &State| s.guild(10).unwrap().threads(20).iter().map(|t| t.id).collect::<Vec<_>>();
        s.take("THREAD_CREATE", &thread(60, 70, false), 0.0);
        let mut mine = thread(61, 65, false);
        mine["member"] = json!({"muted": false});
        s.take("THREAD_CREATE", &mine, 0.0);
        assert_eq!((names(&s), s.base(60), s.base(20)), (vec![60, 61], 20, 20));
        // Only the one that the user is in is new, also after something of it changed.
        s.take("THREAD_UPDATE", &thread(61, 90, false), 0.0);
        s.take("THREAD_UPDATE", &thread(60, 80, false), 0.0);
        assert!(s.channel(61).unwrap().joined && s.is_new(s.channel(61).unwrap()) && !s.is_new(s.channel(60).unwrap()));
        assert_eq!(names(&s), [61, 60]);
        s.take("THREAD_MEMBERS_UPDATE", &json!({"id": "61", "removed_member_ids": ["1"]}), 0.0);
        assert!(!s.channel(61).unwrap().joined);
        // Those that aren't told of any more are closed, and only in the channels that are named.
        s.take("THREAD_LIST_SYNC", &json!({"guild_id": "10", "channel_ids": ["21"], "threads": []}), 0.0);
        assert!(!s.channel(60).unwrap().closed);
        s.take("THREAD_LIST_SYNC", &json!({"guild_id": "10", "threads": [thread(61, 90, false)], "members": [{"id": "61", "user_id": "1", "muted": true}]}), 0.0);
        assert!(s.channel(60).unwrap().closed && !s.channel(61).unwrap().closed && s.is_quiet(10, 61));
        // The label of a forum and what a search found.
        s.take("CHANNEL_CREATE", &json!({"id": "25", "type": 15, "guild_id": "10", "name": "f", "flags": 16, "available_tags": [{"id": "1", "name": "Bug", "emoji_name": "!"}]}), 0.0);
        s.board(25, 0, Ok(json!({"threads": [{"id": "70", "type": 11, "parent_id": "25", "name": "p", "applied_tags": ["1"]}], "first_messages": [{"id": "70", "channel_id": "70", "content": "hello", "author": {"id": "2"}}], "has_more": true})));
        let f = s.channel(25).unwrap();
        assert!(f.needs_label && f.choices[0].name == "! Bug" && s.firsts[&70].text == "hello" && s.boards[&25].more && s.channel(70).unwrap().labels == [1]);
        s.take("CHANNEL_DELETE", &json!({"id": "20", "guild_id": "10"}), 0.0);
        assert!(names(&s).is_empty() && s.channel(70).is_some());
    }

    #[test]
    fn knows_the_account() {
        let s = known();
        assert_eq!(s.guilds.iter().map(|g| &g.name[..]).collect::<Vec<_>>(), ["Two", "One"]);
        let g = s.guild(10).unwrap();
        let names: Vec<_> = g.groups().into_iter().map(|(n, c)| (n, c.iter().map(|c| &c.name[..]).collect::<Vec<_>>())).collect();
        assert_eq!(names, [("", vec!["early", "late"]), ("Group", vec!["inside", "Talk"])]);
        assert_eq!((g.first(), g.voices(23).collect::<Vec<_>>()), (Some(21), vec![2]));
        assert!(s.is_new(s.channel(20).unwrap()) && !s.is_new(s.channel(21).unwrap()) && s.calls(20) == 2);
        assert_eq!((s.name(10, 2), s.name(0, 2), s.name(0, 9)), ("Ella B.".into(), "ella".into(), "Someone".into()));
        assert_eq!((s.moods[&2].clone(), s.moods[&1].0), ((Mood::Busy, "busy".into()), Mood::On));
        assert_eq!((s.title(&s.directs[0]), s.tied(FRIEND), s.tied(BLOCKED)), ("ella".into(), vec![2], vec![3]));
        assert_eq!(s.icon(g).unwrap(), "https://media.example/icons/10/abc.png?size=256&animated=false");
    }

    #[test]
    fn follows_what_happens() {
        let mut s = known();
        let m = |id: u64, who: u64, text: &str| json!({"id": id.to_string(), "channel_id": "20", "guild_id": "10", "author": {"id": who.to_string(), "username": "x"}, "type": 0, "content": text, "timestamp": "2026-01-01T00:00:00Z"});
        s.talks.insert(20, Talk::default());
        // One comes while the others are still loaded.
        s.take("MESSAGE_CREATE", &m(101, 2, "<@1> <@&40> <#21> <:cat:77> a < b <b>"), 0.0);
        s.page(20, None, Ok(json!([m(101, 2, "twice"), m(100, 2, "older")])));
        let t = &s.talks[&20];
        assert_eq!((t.messages.len(), t.more, &t.load), (2, false, &Load::Here));
        s.page(20, Some(100), Ok(json!([m(100, 2, "again"), m(60, 2, "oldest")])));
        assert_eq!(s.talks[&20].messages.iter().map(|m| m.id).collect::<Vec<_>>(), [60, 100, 101]);
        s.take("MESSAGE_CREATE", &m(102, 2, "<@1> <@&40> <#21> <:cat:77> a < b <b>"), 0.0);
        assert_eq!(s.talks[&20].messages[3].text, "@me @Crew #early :cat: a < b <b>");
        assert_eq!((s.seen(20), s.seen(20), s.calls(20)), (Some(102), None, 0));
        // Reactions of others, and the own one that was shown before it is confirmed.
        let e = |who: u64| json!({"channel_id": "20", "message_id": "102", "user_id": who.to_string(), "emoji": {"name": "\u{1F525}"}});
        s.take("MESSAGE_REACTION_ADD", &e(2), 0.0);
        s.take("MESSAGE_REACTION_ADD", &e(1), 0.0);
        s.take("MESSAGE_REACTION_ADD", &e(1), 0.0);
        assert_eq!((s.talks[&20].messages[3].marks[0].count, s.talks[&20].messages[3].marks[0].mine), (2, true));
        s.take("MESSAGE_REACTION_REMOVE", &e(1), 0.0);
        s.take("MESSAGE_REACTION_REMOVE", &e(2), 0.0);
        assert!(s.talks[&20].messages[3].marks.is_empty());
        s.take("MESSAGE_DELETE", &json!({"id": "102", "channel_id": "20"}), 0.0);
        s.take("TYPING_START", &json!({"channel_id": "20", "user_id": "2"}), 1.0);
        assert_eq!((s.talks[&20].messages.len(), s.typing.len()), (3, 1));
        // Someone who is blocked calls nobody, and the own messages are read.
        s.take("MESSAGE_CREATE", &m(103, 3, "<@1>"), 0.0);
        assert_eq!((s.calls(20), s.is_new(s.channel(20).unwrap())), (0, false));
        s.take("GUILD_DELETE", &json!({"id": "10"}), 0.0);
        assert!(s.channel(20).is_none());
    }

    #[test]
    fn asks_only_fluxer_for_pictures() {
        let mut s = known();
        let mut picture = |url: &str| {
            let d = json!({"id": "1", "author": {"id": "2"}, "content": "https://a.example/page", "attachments": [{"filename": "a.png", "content_type": "image/png", "size": 5, "url": url, "width": 3400, "height": 100}]});
            s.message(10, &d).extras
        };
        let ours = picture("https://media.example/attachments/a.png?hm=1");
        assert!(matches!(&ours[0], Extra::Picture { from, size: (340.0, 10.0), .. } if from.starts_with("https://media.example/attachments/a.png?hm=1&format=png")));
        assert!(matches!(&ours[1], Extra::Link { title, .. } if title == "a.example/page"));
        for other in ["https://evil.example/a.png", "https://media.example.evil/a.png", ""] {
            assert!(matches!(picture(other)[0], Extra::File { .. }), "{other}");
        }
    }
}
