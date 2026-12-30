//! What the pieces draw in the same way: text with the shadows of the user's design, pictures cut from it, and what lights up.

use std::rc::Rc;

use rust_glass::Painter;
use rust_glass::paint::Feather;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;

pub const BLUE: Color = Color::hex(0x5087D6);
const DOWN: Vec2 = vec2(0.0, 1.0);

/// The font of the user's design, and no glass on what the library draws itself.
pub fn setup(ctx: &mut Context) {
    ctx.text.add_font(include_bytes!("../assets/LibreFranklin.ttf").to_vec());
    ctx.text.set_family("Libre Franklin");
    ctx.clear_color = Color::TRANSPARENT;
    ctx.theme.accent = BLUE;
    ctx.theme.adaptive = false;
    ctx.theme.reduce_transparency = true;
    ctx.theme.reduce_motion = crate::shell::still();
}

/// One line that ends in an ellipsis if it is wider than `room`.
pub fn fit(ui: &mut Ui, text: &str, style: &TextStyle, room: f32) -> Rc<TextLayout> {
    shorten(ui, text, style, |l| l.size.x <= room)
}

/// The text, or as much of it as `fits` allows, and then an ellipsis.
pub fn shorten(ui: &mut Ui, text: &str, style: &TextStyle, fits: impl Fn(&TextLayout) -> bool) -> Rc<TextLayout> {
    let whole = ui.layout_text(text, style);
    let ends: Vec<usize> = text.char_indices().map(|c| c.0).collect();
    if ends.is_empty() || fits(&whole) {
        return whole;
    }
    let mut short = |n: usize| ui.layout_text(&format!("{}\u{2026}", text[..ends[n]].trim_end()), style);
    let (mut good, mut over) = (0, ends.len() - 1);
    while over - good > 1 {
        let n = (good + over) / 2;
        if fits(&short(n)) { good = n } else { over = n }
    }
    short(good)
}

/// One line of text around `y`. Returns its width.
pub fn line(ui: &mut Ui, text: &str, size: f32, weight: Weight, color: Color, x: f32, y: f32) -> f32 {
    let l = ui.layout_text(text, &TextStyle::new(size).weight(weight));
    ui.painter().text(vec2(x, (y - l.size.y * 0.5).round()), &l, color);
    l.size.x
}

/// Something under the mouse, or chosen.
pub fn glow(p: &mut Painter, r: Rect, level: f32) {
    p.gradient(r, 3.0, Color::hex(0xA8D0FF).alpha(0.42 * level), Color::hex(0x5B9BEA).alpha(0.28 * level), DOWN);
    p.stroke(r.shrink(0.5), 3.0, 1.0, Color::white(0.32 * level));
}

/// Something to click, also with the keyboard and a screen reader.
pub fn press(ui: &mut Ui, id: Id, label: &str, r: Rect) -> Response {
    let res = ui.interact(id, r, Sense::Click);
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Button, r) {
        n.label(label);
    }
    if res.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    res
}

/// A button with a word on it. Returns whether it was clicked.
pub fn button(ui: &mut Ui, id: &str, label: &str, b: Rect) -> bool {
    let r = press(ui, Id::new(("button", id)), label, b);
    let mut p = ui.painter();
    p.gradient(b, 4.0, Color::hex(0xE4F1FE), Color::hex(0x86BBF5), DOWN);
    p.fill(b, 4.0, if r.held { Color::black(0.1) } else { Color::white(0.3 * r.hovered as u8 as f32) });
    p.stroke(b.shrink(0.5), 4.0, 1.0, Color::hex(0x5F9BE3));
    let l = ui.layout_text(label, &TextStyle::new(11.2).weight(Weight::Medium));
    ui.painter().text(vec2((b.center().x - l.size.x / 2.0).round(), (b.center().y - l.size.y / 2.0).round()), &l, Color::hex(0x13529D));
    ui.focus_ring(r.id, b, 4.0);
    r.clicked
}

/// A person, as in the messengers of that time.
pub fn buddy(p: &mut Painter, r: Rect) {
    p.gradient(r, 2.0, Color::hex(0x9CC4F2), Color::hex(0x5C8CCB), DOWN);
    let (c, s) = (r.center(), r.width());
    let clip = p.clip;
    p.clip = clip.intersect(r);
    let body = Rect::from_center_size(c + vec2(0.0, s * 0.42), vec2(s * 0.72, s * 0.62));
    p.gradient(body, s * 0.28, Color::WHITE, Color::hex(0xA9C7EF), DOWN);
    let head = Rect::from_center_size(c - vec2(0.0, s * 0.16), Vec2::splat(s * 0.40));
    p.fill(head.expand(1.0), Corner::Capsule, Color::hex(0x5C8CCB));
    p.gradient(head, Corner::Capsule, Color::WHITE, Color::hex(0xBDD5F4), DOWN);
    p.clip = clip;
    p.stroke(r, 2.0, 1.0, Color::hex(0x1E3A5C).alpha(0.7));
}

/// An open folder in pale blue.
pub fn folder(p: &mut Painter, r: Rect) {
    let (w, h) = (r.width(), r.height());
    let part = |x: f32, y: f32, width: f32, height: f32| rect(r.min.x + x * w, r.min.y + y * h, width * w, height * h);
    p.fill(part(0.08, 0.16, 0.42, 0.3), 1.5, Color::hex(0x9DBDE6));
    p.fill(part(0.08, 0.24, 0.80, 0.62), 1.5, Color::hex(0x9DBDE6));
    p.fill(part(0.20, 0.18, 0.62, 0.5), 1.0, Color::WHITE);
    p.gradient(part(0.02, 0.36, 0.90, 0.52), 2.0, Color::hex(0xE4EFFD), Color::hex(0x8FB4E4), DOWN);
}

/// The soft shadow of a text: its color, how far it is moved, and how far it spreads.
pub struct Shade(Color, Vec2, f32);
pub const ON_START: Shade = Shade(Color::hex(0x1030A8), vec2(0.5, 2.0), 3.0);
/// The white light around the words at the top of Start.
pub const ON_HEAD: Shade = Shade(Color::WHITE, vec2(0.0, 1.0), 3.0);
/// How much there is left of the blue of the taskbar and the sidebar, compared with the design. Less shows more of what
/// is behind them.
pub const GLASS: f32 = 0.6;

pub const ON_SIDE: Shade = Shade(Color::hex(0x00159F), vec2(0.0, 2.0), 5.0);
pub const ON_WINDOW: Shade = Shade(Color::hex(0x00287A), vec2(0.5, 2.0), 2.5);
/// Around the words of a menu, and those under the mouse.
pub const ON_MENU: Shade = Shade(Color::hex(0x0027B5), vec2(0.0, 0.0), 6.0);
pub const ON_LIGHT: Shade = Shade(Color::WHITE, vec2(0.0, 0.0), 5.0);
pub const ON_BAR: Shade = Shade(Color::hex(0x002B69), vec2(1.5, 3.0), 3.5);

pub fn shaded(p: &mut Painter, l: &Rc<TextLayout>, at: Vec2, color: Color, shade: &Shade) {
    // The painter can't blur text, so faint copies on a spiral make the shadow.
    for i in 0..24 {
        let (r, turn) = (shade.2 * ((i as f32 + 0.5) / 24.0).sqrt(), i as f32 * 2.4);
        p.text(at + shade.1 + vec2(r * turn.cos(), r * turn.sin()), l, shade.0.alpha(0.032));
    }
    p.text(at, l, color);
}

/// White text on Start, centered on the line at `y`. Returns its width.
pub fn soft(ui: &mut Ui, text: &str, size: f32, weight: Weight, x: f32, y: f32, room: f32) -> f32 {
    soft_on(ui, text, size, weight, x, y, room, &ON_START)
}

#[allow(clippy::too_many_arguments)]
pub fn soft_on(ui: &mut Ui, text: &str, size: f32, weight: Weight, x: f32, y: f32, room: f32, shade: &Shade) -> f32 {
    let l = fit(ui, text, &TextStyle::new(size).weight(weight), room);
    let at = vec2(x, (y - l.size.y * 0.5).round());
    shaded(&mut ui.painter(), &l, at, Color::WHITE, shade);
    l.size.x
}

/// Text that fades out where it is wider than `room`, as on the taskbar and sidebar of the design.
pub fn faded(ui: &mut Ui, text: &str, style: TextStyle, color: Color, x: f32, y: f32, room: f32, shade: &Shade) {
    let l = ui.layout_text(text, &style);
    let at = vec2(x, (y - l.size.y * 0.5).round());
    let mut p = ui.painter();
    if l.size.x <= room {
        return shaded(&mut p, &l, at, color, shade);
    }
    let shown = Rect { min: vec2(x - 10.0, y - 30.0), max: vec2(x + room, y + 30.0) };
    let mask = p.add_mask(shown, 0.0, false, Feather { right: 12.0, ..Default::default() });
    p.with_mask(mask, |p| shaded(p, &l, at, color, shade));
}

/// Draws the part `from` of a picture that was cut from a design of the size `whole`.
pub fn part(p: &mut Painter, image: ImageId, whole: Vec2, from: Rect, to: Rect) {
    let at = |v: Vec2| vec2(v.x / whole.x, v.y / whole.y);
    p.image(to, 0.0, image, Rect { min: at(from.min), max: at(from.max) }, Color::WHITE);
}

/// Reads the pictures of a piece, which are part of this program.
pub fn art<const N: usize>(ctx: &mut Context, files: [&[u8]; N]) -> Option<[ImageId; N]> {
    let read = files.map(crate::picture::from_png);
    if let Some(e) = read.iter().find_map(|r| r.as_ref().err()) {
        eprintln!("can't read the pictures: {e}");
        return None;
    }
    Some(read.map(|p| p.unwrap().upload(ctx)))
}
