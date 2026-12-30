//! What moves on a page when it changes, after the video of 2002: files glide to their new places one row after another,
//! what is gone fades, and a new file flies in from the right. `src/window.rs` moves the window itself.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;

/// Seconds that a file is on its way, and how much later the last row sets out than the first.
const GLIDE: f64 = 0.32;
const LATER: f64 = 0.14;
/// Seconds that something needs to appear or to go.
const FADE: f64 = 0.18;

/// Where in the list something was drawn, and how opaque.
type Spot = (Rect, f32);

#[derive(Default)]
pub struct Moves {
    /// How far the left column, the preview at the right and what is above the list are open.
    left: Spring,
    pane: Spring,
    top: Spring,
    /// How high what is above the list is.
    pub high: f32,
    /// The left column shows the folders, also while it closes.
    pub folders: bool,
    /// The page was reached by going back or up.
    pub back: bool,
    /// Nothing moves on the page that a window opens with, for its picture is taken at once.
    pub first: bool,
    /// Since when the parts of my Stuff come in. The window they come into has arrived by then.
    pub enters: Option<f64>,
    /// Where the list begins. Places are kept from there, for the list also moves as a whole.
    pub at: Vec2,
    /// What the last frame drew.
    pub files: HashMap<PathBuf, Spot>,
    pub heads: HashMap<String, Spot>,
    /// The same, before the places changed.
    from: HashMap<PathBuf, Spot>,
    from_heads: HashMap<String, Spot>,
    /// What was there and isn't any more, with its number if the file is still in the folder.
    pub gone: Vec<(PathBuf, Option<usize>, Spot)>,
    order: u64,
    since: Option<f64>,
    /// Files that were made while the page showed the folder.
    pub new: HashSet<PathBuf>,
    /// A file that gets another name, and that name.
    pub renamed: Option<(PathBuf, PathBuf)>,
    /// The small picture under the pointer, and since when it is there.
    pub over: Option<(PathBuf, f64)>,
}

/// Room for a heading of the left column.
const HEAD: f32 = 23.0;

/// A part of the left column while it is drawn: where it begins and how far it is open.
pub struct Fold {
    id: Id,
    top: f32,
    t: f32,
    clip: Rect,
    opacity: f32,
}

pub enum Part {
    Left,
    Pane,
    Top,
}

pub fn hash(it: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    it.hash(&mut h);
    h.finish()
}

/// From 0 to 1, fast at first.
pub fn ease(t: f64) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0) as f32).powi(3)
}

impl Moves {
    /// Another page: nothing on it was there before.
    pub fn turn_page(&mut self, first: bool) {
        *self = Moves { back: self.back, folders: self.folders, first, ..Default::default() };
    }

    /// Called in every frame with a number that stands for the order of the files.
    pub fn follow(&mut self, order: u64, time: f64, still: bool, entries: &[Entry], shown: impl Fn() -> HashSet<usize>) {
        if order == self.order {
            if self.since.is_some_and(|s| time > s + GLIDE + LATER) {
                self.since = None;
                self.new.clear();
                (self.from, self.from_heads, self.gone) = Default::default();
            }
            return;
        }
        self.order = order;
        (self.from, self.from_heads) = (std::mem::take(&mut self.files), std::mem::take(&mut self.heads));
        if still || (self.first && self.from.is_empty()) {
            self.since = None;
            return;
        }
        self.since = Some(time);
        if let Some((old, new)) = self.renamed.take_if(|r| entries.iter().any(|e| e.path == r.1)) {
            self.new.remove(&new);
            if let Some(spot) = self.from.remove(&old) {
                self.from.insert(new, spot);
            }
        }
        let mut left: HashMap<&PathBuf, Option<usize>> = self.from.keys().map(|p| (p, None)).collect();
        let shown = shown();
        for (i, e) in entries.iter().enumerate() {
            if shown.contains(&i) {
                left.remove(&e.path);
            } else if let Some(at) = left.get_mut(&e.path) {
                *at = Some(i);
            }
        }
        self.gone = left.into_iter().map(|(p, i)| (p.clone(), i, self.from[p])).collect();
    }

    pub fn glides(&self) -> bool {
        self.since.is_some()
    }

    /// Whether a file can be seen now, although its new place can't.
    pub fn was(&self, path: &Path) -> bool {
        self.from.contains_key(path)
    }

    /// Where something that belongs to `to` is now, `row` of the way down the list.
    fn between(&self, from: Option<&Spot>, to: Rect, row: f32, start: Vec2, time: f64) -> Spot {
        let Some(since) = self.since else { return (to, 1.0) };
        let t = ease((time - since - LATER * row.clamp(0.0, 1.0) as f64) / GLIDE);
        match from.map(|(r, a)| (r.translate(self.at), a)) {
            Some((r, a)) => (Rect { min: r.min.lerp(to.min, t), max: r.max.lerp(to.max, t) }, a + (1.0 - a) * t),
            None => (to.translate(start * (1.0 - t)), t),
        }
    }

    pub fn file(&self, path: &Path, to: Rect, row: f32, time: f64) -> Spot {
        let start = if self.new.contains(path) { vec2(180.0, -30.0) } else { vec2(0.0, 12.0) };
        self.between(self.from.get(path), to, row, start, time)
    }

    pub fn head(&self, what: &str, to: Rect, row: f32, time: f64) -> Spot {
        self.between(self.from_heads.get(what), to, row, vec2(0.0, 12.0), time)
    }

    /// How much is left of what is gone.
    pub fn rest(&self, time: f64) -> f32 {
        self.since.map_or(0.0, |s| (1.0 - (time - s) / FADE).max(0.0) as f32)
    }
}

impl Files {
    /// How far a part of the page is open, from 0 to 1.
    pub(super) fn opens(&mut self, ctx: &mut Context, part: Part, on: bool) -> f32 {
        let s = match part {
            Part::Left => &mut self.moves.left,
            Part::Pane => &mut self.moves.pane,
            Part::Top => &mut self.moves.top,
        };
        if self.still {
            *s = Spring::new(on as u8 as f32);
        } else if s.step(on as u8 as f32, Tuning::SNAP, ctx.dt) {
            ctx.request_repaint();
        }
        s.value.clamp(0.0, 1.0)
    }

    /// How far a part of my Stuff has come that sets out `later` seconds after the first one, from 0 to 1.
    pub(super) fn arrives(&mut self, ctx: &mut Context, later: f64) -> f32 {
        if self.still {
            return 1.0;
        }
        if ctx.stage.is_none() {
            self.moves.enters.get_or_insert(ctx.time);
        }
        let t = self.moves.enters.map_or(0.0, |s| ease((ctx.time - s - later) / GLIDE));
        if t < 1.0 {
            ctx.request_repaint();
        }
        t
    }

    /// A heading of the left column with the round arrow of 2002, which folds away what is below it. Returns `None` when
    /// nothing of that is to be seen, and else what `folded` needs after it.
    pub(super) fn unfold(&mut self, ui: &mut Ui, light: &'static str, deep: &'static str, size: f32, x: f32, y: &mut f32) -> Option<Fold> {
        let key = (light, deep);
        let wide = two(ui, light, deep, size, x + 22.0, *y);
        let r = look::press(ui, Id::new(("fold", light, deep)), &format!("{light}{deep}"), rect(x - 1.0, *y - 10.0, wide + 25.0, 20.0));
        if r.clicked && !self.folds.remove(&key) {
            self.folds.insert(key);
        }
        let open = !self.folds.contains(&key);
        let mut from = rect(23.0, 120.0, 21.0, 21.0);
        if !open {
            (from.min.y, from.max.y) = (from.max.y - 1.0, from.min.y - 1.0);
        }
        self.part(ui, from, rect(x, *y - 8.0, 17.0, 17.0));
        ui.focus_ring(r.id, r.rect, 5.0);
        let id = Id::new(("folded", light, deep));
        let t = self.level(ui.ctx, id, open as u8 as f32).min(1.0);
        let top = *y + HEAD;
        if t < 0.01 {
            *y = top;
            return None;
        }
        let f = Fold { id, top, t, clip: ui.clip, opacity: ui.opacity };
        if t < 1.0 {
            let high = ui.ctx.try_get::<f32>(id).unwrap_or(0.0);
            ui.clip = Rect { min: vec2(ui.clip.min.x, *y), max: vec2(ui.clip.max.x, top + high * t) }.intersect(ui.clip);
            ui.opacity *= t;
        }
        Some(f)
    }

    /// Ends what `unfold` began, where `y` is where its part ends.
    pub(super) fn folded(&mut self, ui: &mut Ui, f: Fold, y: &mut f32) {
        ui.ctx.set(f.id, *y - f.top);
        *y = f.top + (*y - f.top) * f.t;
        (ui.clip, ui.opacity) = (f.clip, f.opacity);
    }

    /// How much something shines. It goes there softly.
    pub(super) fn level(&self, ctx: &mut Context, id: Id, to: f32) -> f32 {
        if self.still { to } else { ctx.animate(id.with("level"), to, Tuning::SNAP).max(0.0) }
    }

    /// 1, or less for a moment after `key` has become another one.
    pub(super) fn fresh(&self, ctx: &mut Context, id: Id, key: impl Hash) -> f32 {
        let (key, id) = (hash(key), id.with("fresh"));
        let (old, since) = ctx.try_get::<(u64, f64)>(id).unwrap_or((key, f64::MIN));
        let since = if old == key { since } else { ctx.time };
        ctx.set(id, (key, since));
        let t = if self.still { 1.0 } else { ((ctx.time - since) / FADE).min(1.0) as f32 };
        if t < 1.0 {
            ctx.request_repaint();
        }
        t
    }

    /// In the overview of the months, the picture under the pointer is shown larger, as in the video.
    pub(super) fn larger(&mut self, ui: &mut Ui, area: Rect, under: Option<(usize, Rect)>) {
        const SIDE: f32 = 200.0;
        let Some((i, b)) = under else {
            self.moves.over = None;
            return;
        };
        let (path, changed, time) = (self.entries[i].path.clone(), self.entries[i].changed, ui.ctx.time);
        let since = match &self.moves.over {
            Some((p, since)) if *p == path => *since,
            _ => time,
        };
        self.moves.over = Some((path.clone(), since));
        let wait = since + 0.35 - time;
        if wait > 0.0 {
            return ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait + 0.001));
        }
        let t = if self.still { 1.0 } else { ease(-wait / 0.16) };
        if t < 1.0 {
            ui.ctx.request_repaint();
        }
        // Above the small one if there is room, and never over it, for the pointer is there.
        let y = if b.min.y - SIDE > area.min.y - 40.0 { b.min.y - SIDE * 0.42 } else { b.max.y + SIDE * 0.42 };
        let to = vec2(b.center().x.max(area.min.x + SIDE / 2.0).min(area.max.x - SIDE / 2.0), y);
        let opacity = ui.opacity;
        ui.opacity *= t;
        let small = b.center();
        self.small(ui, &path, changed, Rect::from_center_size(small.lerp(to, t), Vec2::splat(SIDE * (0.4 + 0.6 * t))));
        ui.opacity = opacity;
    }
}
