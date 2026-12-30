//! What is bold, a quote, code or a link in a message. Fluxer doesn't describe its signs, so this knows the usual ones of Markdown.

use super::state;
use crate::{post, web};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub code: bool,
    /// Only shown when it is clicked.
    pub hidden: bool,
    pub link: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plain,
    /// A headline, 1 is the largest.
    Head(usize),
    Quote,
    Item,
    Code,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub kind: Kind,
    pub spans: Vec<(String, Look)>,
}

/// The blocks of a text, or none if there is nothing special in it.
/// shortcut: what is bold ends with its line, except in code. For more, the lines would have to be read together.
pub fn read(text: &str) -> Vec<Block> {
    let mut all = Vec::new();
    let mut rest = text;
    while let Some(from) = rest.find("```") {
        let Some(long) = rest[from + 3..].find("```") else { break };
        let code = &rest[from + 3..][..long];
        // The first line may name the language.
        let code = code.split_once('\n').filter(|(l, c)| !c.trim().is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || "+-#_".contains(c))).map_or(code, |c| c.1);
        if code.trim().is_empty() {
            break;
        }
        lines(rest[..from].trim_end_matches('\n'), &mut all);
        all.push(Block { kind: Kind::Code, spans: vec![(code.trim_matches('\n').into(), Look::default())] });
        rest = rest[from + 6 + long..].trim_start_matches('\n');
    }
    lines(rest, &mut all);
    let plain = all.iter().all(|b| b.kind == Kind::Plain && b.spans.iter().all(|s| s.1 == Look::default()));
    let same = || all.iter().map(|b| b.spans.iter().map(|s| &s.0[..]).collect()).collect::<Vec<String>>().join("\n") == text;
    if plain && same() { Vec::new() } else { all }
}

/// In one line, without the signs, and without what is hidden.
pub fn flat(text: &str) -> String {
    let all = read(text);
    if all.is_empty() {
        return post::one_line(text);
    }
    let words = |b: &Block| b.spans.iter().map(|(t, l)| if l.hidden { "\u{2588}\u{2588}\u{2588}" } else { &t[..] }).collect::<String>();
    post::one_line(&all.iter().map(words).collect::<Vec<_>>().join(" "))
}

fn lines(text: &str, all: &mut Vec<Block>) {
    if text.is_empty() {
        return;
    }
    let mut quote = false;
    for line in text.split('\n') {
        let (kind, inner) = if quote {
            (Kind::Quote, line)
        } else if let Some(l) = line.strip_prefix(">>> ") {
            quote = true;
            (Kind::Quote, l)
        } else if let Some(l) = line.strip_prefix("> ") {
            (Kind::Quote, l)
        } else if let Some((n, l)) = [(1, "# "), (2, "## "), (3, "### ")].iter().find_map(|(n, s)| Some((*n, line.strip_prefix(s)?))) {
            (Kind::Head(n), l)
        } else if let Some(l) = line.trim_start().strip_prefix("- ").or_else(|| line.trim_start().strip_prefix("* ")) {
            (Kind::Item, l)
        } else {
            (Kind::Plain, line)
        };
        let mut spans = Vec::new();
        inline(inner, &Look::default(), 0, &mut spans);
        all.push(Block { kind, spans });
    }
}

fn inline(text: &str, look: &Look, deep: usize, out: &mut Vec<(String, Look)>) {
    let (mut plain, mut at) = (String::new(), 0);
    while let Some(c) = text[at..].chars().next() {
        let (rest, before) = (&text[at..], text[..at].chars().next_back());
        if c == '\\'
            && let Some(sign) = rest[1..].chars().next().filter(char::is_ascii_punctuation)
        {
            plain.push(sign);
            at += 2;
        } else if let Some((long, inner, own)) = marked(rest, before, look, deep) {
            if !plain.is_empty() {
                out.push((std::mem::take(&mut plain), look.clone()));
            }
            if own.code || own.link != look.link { out.push((inner.into(), own)) } else { inline(inner, &own, deep + 1, out) }
            at += long;
        } else {
            plain.push(c);
            at += c.len_utf8();
        }
    }
    if !plain.is_empty() {
        out.push((plain, look.clone()));
    }
}

/// What a sign at the beginning of `rest` marks: the length with the signs, what is inside, and how that looks.
fn marked<'a>(rest: &'a str, before: Option<char>, look: &Look, deep: usize) -> Option<(usize, &'a str, Look)> {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    if rest.starts_with('`') {
        let n = rest.len() - rest.trim_start_matches('`').len();
        let long = rest[n..].find(&rest[..n]).filter(|l| *l > 0)?;
        return Some((2 * n + long, &rest[n..][..long], Look { code: true, ..look.clone() }));
    }
    if rest.starts_with("http") && !word(before) {
        let link = state::links(rest).next().filter(|l| rest.starts_with(l))?;
        return Some((link.len(), link, Look { link: Some(link.into()), ..look.clone() }));
    }
    if rest.starts_with('[') {
        let (label, after) = rest[1..].split_once("](")?;
        let (link, _) = after.split_once(')')?;
        // Words that look like another address would lie about where they lead.
        let honest = !label.trim().is_empty() && !label.contains("://") && !label.contains('[');
        return (honest && web::is_link(link)).then(|| (label.len() + link.len() + 4, label, Look { link: Some(link.into()), ..look.clone() }));
    }
    // Nobody needs more, and it would take long.
    if deep > 4 {
        return None;
    }
    let sign = ["||", "**", "__", "~~", "*", "_"].into_iter().find(|s| rest.starts_with(s))?;
    let inner = &rest[sign.len()..];
    let one = &sign[..1];
    if inner.starts_with(char::is_whitespace) || (one == "_" && word(before)) {
        return None;
    }
    let mut from = 0;
    loop {
        let mut end = from + inner[from..].find(sign)?;
        if sign.len() == 1 && inner[end + 1..].starts_with(one) {
            // Two of them are another sign.
            from = end + 2;
            continue;
        }
        while inner[end + sign.len()..].starts_with(one) {
            end += 1;
        }
        let after = &inner[end + sign.len()..];
        if end == 0 || inner[..end].ends_with(char::is_whitespace) || (one == "_" && word(after.chars().next())) {
            from = end + sign.len();
            continue;
        }
        let mut own = look.clone();
        match sign {
            "||" => own.hidden = true,
            "**" => own.bold = true,
            "__" => own.under = true,
            "~~" => own.strike = true,
            _ => own.italic = true,
        }
        return Some((2 * sign.len() + end, &inner[..end], own));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words with letters for how they look.
    fn short(text: &str) -> String {
        let one = |(t, l): &(String, Look)| {
            let signs = [(l.bold, 'b'), (l.italic, 'i'), (l.under, 'u'), (l.strike, 's'), (l.code, 'c'), (l.hidden, 'h'), (l.link.is_some(), 'l')];
            format!("{}<{t}>", signs.iter().filter(|s| s.0).map(|s| s.1).collect::<String>())
        };
        read(text).iter().map(|b| format!("{:?} {}", b.kind, b.spans.iter().map(one).collect::<String>())).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn reads_marks() {
        assert_eq!(short("a **b *c*** ~~d~~ __e__ _f_"), "Plain <a >b<b >bi<c>< >s<d>< >u<e>< >i<f>");
        assert_eq!(short("`**x**` ||no *way*||"), "Plain c<**x**>< >h<no >ih<way>");
        assert_eq!(short("# One\n> two\n- three\nfour"), "Head(1) <One>\nQuote <two>\nItem <three>\nPlain <four>");
        assert_eq!(short("see\n```rust\nlet a = *b;\n```\nok"), "Plain <see>\nCode <let a = *b;>\nPlain <ok>");
        assert_eq!(short("[here](https://a.example/x) https://a.example/a_b_c."), "Plain l<here>< >l<https://a.example/a_b_c><.>");
        assert_eq!(short(r"\*no\*"), "Plain <*no*>");
        // These are only words.
        for plain in ["snake_case_name", "2 * 3 * 4", "**", "****", "a\n\nb", "``", "```", "_", "[x](file:///c)", "\u{1F642} ** \u{1F642}"] {
            assert_eq!(short(plain), "", "{plain}");
        }
        assert!(!read("[https://good.example](https://bad.example/x)").iter().flat_map(|b| &b.spans).any(|s| s.0.contains("good") && s.1.link.as_deref() == Some("https://bad.example/x")));
        assert_eq!(flat("**a** ||secret||\n`b`"), "a \u{2588}\u{2588}\u{2588} b");
        // The worst that fits into a message must not take long.
        let begin = std::time::Instant::now();
        ["*a ", "[", "`a", "||_*", "**__~~"].iter().for_each(|s| _ = read(&s.repeat(4000 / s.len())));
        assert!(begin.elapsed().as_secs() < 2, "{:?}", begin.elapsed());
    }
}
