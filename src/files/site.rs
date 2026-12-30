//! Pages of the web in the file window, as the explorer of 2002 showed them: where the files are otherwise.

use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;

use super::*;
use crate::browse::{Page, Wish};
use crate::picture::Picture;

/// What the program is told instead of a folder, for the first page of the web.
pub const WEB: &str = "web";
pub const ICON: &[u8] = include_bytes!("../../assets/web-icon.png");
const FIRST: &str = "https://www.google.com/";
/// More pages than this don't stay open while the user is elsewhere. Going back loads them again.
const OPEN: usize = 4;

/// A visit to the web, with all pages that links led to.
struct Site {
    id: u64,
    url: String,
    page: Option<Page>,
}

#[derive(Default)]
pub struct Sites {
    all: Vec<Site>,
    last: u64,
    /// Where the window was before a video filled the screen.
    full: Option<(RECT, Option<WINDOWPLACEMENT>)>,
    /// Something of ours is above the page, which gives way in the next frame, when its picture is there.
    covered: bool,
    /// The last picture of a page, with the number of its visit.
    stand_in: Option<(u64, ImageId)>,
    /// The same, small, with the address.
    small: Option<(String, Picture)>,
    /// The favorite that led here, for its address may only lead to that of the page.
    asked: Option<String>,
    /// When the page has loaded and stands still enough for the picture of a favorite.
    due: Option<f64>,
    title: String,
    /// The colors of a page of ours, for the rim of the window around it: at the left, and at the right.
    rim: Vec<Vec<msn::Stop>>,
}

pub(super) fn new_window(msn: bool, url: Option<&str>) {
    if msn { msn::show(url) } else { show(Some(Path::new(url.unwrap_or(WEB)))) }
}

/// What someone typed, as an address of the web.
pub fn address(text: &str) -> Option<String> {
    let text = text.trim();
    let web = |s: String| crate::web::is_link(&s).then_some(s);
    if pins::is_web(text) {
        return web(text.into());
    }
    let host = text.split(['/', '?', '#']).next()?;
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    if text.contains(['\\', '@']) || port.parse::<u16>().is_err() {
        return None;
    }
    let here = name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1";
    let dots = name.contains('.') && name.split('.').all(|p| !p.is_empty());
    if here { web(format!("http://{text}")) } else if dots { web(format!("https://{text}")) } else { None }
}

/// What the address bar says for a page: who it is from, and whether anyone could have changed it on the way.
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |u| u.1);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // What is before this sign only pretends to be the site.
    let host = host.rsplit('@').next().unwrap_or_default().trim_start_matches("www.");
    if url.starts_with("http://") { format!("not secure: {host}") } else { host.into() }
}

impl Files {
    pub(super) fn web(&self) -> bool {
        matches!(self.place, Place::Web(_))
    }

    /// The window opens with this page.
    pub fn starts_with(&mut self, url: &str) {
        let url = if url == WEB { FIRST } else { url };
        self.place = self.new_site(url);
    }

    fn new_site(&mut self, url: &str) -> Place {
        self.sites.last += 1;
        self.sites.all.push(Site { id: self.sites.last, url: url.into(), page: None });
        Place::Web(self.sites.last)
    }

    pub(super) fn open_web(&mut self, url: &str) {
        if let Some(p) = self.page_of_web() {
            p.go(url);
            p.focus();
            return self.forward.clear();
        }
        let place = self.new_site(url);
        self.go(place);
    }

    pub(super) fn open_favorite(&mut self, url: &str) {
        self.open_web(url);
        self.sites.asked = Some(url.into());
    }

    /// What the page at this address looks like, if it is open here.
    pub(super) fn look_now(&self, url: &str) -> Option<Picture> {
        if self.url().as_deref() != Some(url) {
            return None;
        }
        let now = self.page_of_web().and_then(Page::picture).and_then(|p| favorites::small_page(&p));
        now.or_else(|| self.sites.small.as_ref().filter(|s| s.0 == url).map(|s| s.1.clone()))
    }

    /// A favorite gets a new picture with each visit.
    fn refresh_look(&mut self, ctx: &mut Context, covers: bool) {
        let (Some(page), Some(url)) = (self.page_of_web(), self.url()) else { return };
        let loads = page.loads();
        if loads {
            self.sites.due = Some(ctx.time + 1.5);
        }
        let Some(due) = self.sites.due.filter(|_| !loads && !covers) else { return };
        if ctx.time < due {
            return ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - ctx.time));
        }
        self.sites.due = None;
        let asked = self.sites.asked.take();
        let here = favorites::look_of(&url);
        let mine = |f: &&pins::Favorite| pins::is_web(&f.to) && (favorites::look_of(&f.to) == here || Some(&f.to) == asked.as_ref());
        let to: Vec<String> = self.favs.all.iter().filter(mine).map(|f| f.to.clone()).collect();
        if !to.is_empty() && let Some(p) = self.look_now(&url) {
            to.iter().for_each(|t| self.keep_look(t, &p));
            ctx.request_repaint();
        }
    }

    fn site(&self) -> Option<&Site> {
        self.sites.all.iter().find(|s| self.place == Place::Web(s.id))
    }

    pub(super) fn page_of_web(&self) -> Option<&Page> {
        self.site()?.page.as_ref()
    }

    /// Its address, unless the page is ours.
    pub(super) fn url(&self) -> Option<String> {
        self.site().map(|s| s.url.clone()).filter(|u| !u.starts_with(msn::HOME))
    }

    /// The title of the page, for the window and for favorites.
    pub(super) fn web_title(&self) -> Option<String> {
        self.page_of_web().map(Page::title).filter(|t| !t.is_empty())
    }

    /// The place changes, and the page that was there falls silent.
    pub(super) fn leave_web(&mut self) {
        self.end_full();
        if let Some(p) = self.page_of_web() {
            p.sleep(true);
        }
    }

    pub(super) fn start_web(&mut self) {
        let kept: HashSet<u64> = self.back.iter().chain(&self.forward).map(|p| &p.0).chain([&self.place]).filter_map(|p| if let Place::Web(n) = p { Some(*n) } else { None }).collect();
        self.sites.all.retain(|s| kept.contains(&s.id));
        let (hwnd, waker) = (self.hwnd, self.waker.clone());
        let Some(at) = self.sites.all.iter().position(|s| self.place == Place::Web(s.id)) else { return };
        // The one that was used last is at the end.
        let mut site = self.sites.all.remove(at);
        match &site.page {
            Some(p) => p.sleep(false),
            // Tests have no window.
            None if hwnd == 0 => {}
            None => site.page = Some(Page::new(hwnd, waker, &site.url)),
        }
        if let Some(p) = &site.page {
            p.focus();
        }
        self.sites.all.push(site);
        let open = self.sites.all.iter().filter(|s| s.page.is_some()).count();
        self.sites.all.iter_mut().filter(|s| s.page.is_some()).take(open.saturating_sub(OPEN)).for_each(|s| s.page = None);
    }

    fn end_full(&mut self) {
        if let Some(was) = self.sites.full.take() {
            window::unfill(self.hwnd, was);
        }
    }

    /// Called with each frame: what the page wants, and whether it can be seen. Returns whether it fills the screen.
    pub(super) fn follow_web(&mut self, ctx: &mut Context, acts: &mut Vec<Act>) -> bool {
        let Some(at) = self.sites.all.iter().position(|s| self.place == Place::Web(s.id)) else { return false };
        let site = &mut self.sites.all[at];
        let Some(page) = &site.page else { return false };
        site.url = page.url();
        // Our own picture of the page is in this frame, so the page itself can go in the next one.
        let covers = ctx.stage.is_some() || self.menu.is_some() || self.favs.open.is_some() || self.favs.edits.is_some();
        if covers && !self.sites.covered {
            if let Some(p) = page.picture() {
                self.sites.small = favorites::small_page(&p).map(|s| (site.url.clone(), s));
                if let Some((_, old)) = self.sites.stand_in.replace((site.id, p.upload(ctx))) {
                    ctx.remove_image(old);
                }
            }
        }
        for w in page.wishes() {
            match w {
                Wish::Open(url) => new_window(self.msn, Some(&url)),
                Wish::Back => acts.push(Act::Back),
                Wish::Forward => acts.push(Act::Forward),
                Wish::Close => acts.push(Act::Close),
                Wish::New => new_window(self.msn, None),
                Wish::Address => {
                    page.unfocus();
                    acts.push(Act::Address);
                }
                Wish::Focus => {
                    ctx.set_focus(None);
                    self.menu = None;
                    self.favs.open = None;
                }
                Wish::Said(what) => match what.strip_prefix("paint ") {
                    Some(colors) => {
                        self.sites.rim = msn::rim(colors);
                        ctx.request_repaint();
                    }
                    None => msn::answer(&what, &self.news.0, &self.waker),
                },
            }
        }
        let title = Some(page.title()).filter(|t| !t.is_empty()).unwrap_or_else(|| host(&site.url));
        if title != self.sites.title {
            // SAFETY: the text lives until the call returns.
            let _ = unsafe { SetWindowTextW(HWND(self.hwnd as _), &HSTRING::from(&title)) };
            self.sites.title = title;
        }
        let fills = page.fills();
        self.refresh_look(ctx, covers);
        if fills != self.sites.full.is_some() {
            if fills { self.sites.full = Some(window::fill(self.hwnd)) } else { self.end_full() }
            ctx.request_repaint();
        }
        if fills && let Some(page) = self.page_of_web() {
            page.place(pixels(ctx, ctx.screen), true);
        }
        fills
    }

    /// Goes to what someone typed: a folder, a page of ours or of the web, or a search for it.
    pub(super) fn enter(&mut self, text: &str, acts: &mut Vec<Act>) {
        // Parts of Windows don't know the other slash.
        let path = PathBuf::from(text.trim().trim_matches('"').replace('/', "\\"));
        // "C:" alone would be the folder that this program runs in.
        let path = if path.as_os_str().to_string_lossy().ends_with(':') { path.join("\\") } else { path };
        let search = if self.msn { msn::bing } else { search::web };
        self.address = None;
        if path.is_absolute() && path.is_dir() {
            if self.msn { show(Some(&path)) } else { acts.push(Act::Go(Place::Folder(path))) }
        } else if path.is_absolute() && path.is_file() {
            shell::launch(self.hwnd, &path);
        } else if let Some(url) = address(text) {
            acts.push(Act::Web(url));
        } else if let Some(place) = favorites::read(text.trim()).filter(|_| !self.msn) {
            acts.push(Act::Go(place));
        } else if text.contains('\\') {
            self.error = Some(format!("There is no folder \u{201c}{}\u{201d}.", text.trim()));
        } else if !text.trim().is_empty() {
            acts.push(Act::Web(search(text.trim())));
        }
    }

    /// A light that runs through the address while a page loads.
    pub(super) fn running_light(&self, ui: &mut Ui, r: Rect) {
        if self.page_of_web().is_some_and(|p| p.loads()) && !self.still {
            let at = r.min.x + (r.width() + 60.0) * (ui.ctx.time / 1.4).fract() as f32;
            let light = rect(at - 60.0, r.min.y, 60.0, r.height()).intersect(r);
            ui.painter().gradient(light, 0.0, Color::white(0.0), Color::white(0.45), vec2(1.0, 0.0));
            ui.ctx.request_repaint();
        }
    }

    pub(super) fn web_page(&mut self, ui: &mut Ui, mut r: Rect) {
        // The dark line under the bar stays whole.
        r.min.y += 1.0;
        let Some(page) = self.page_of_web() else { return };
        if let Some(e) = page.error() {
            look::line(ui, &e, 12.0, Weight::Regular, GREY, r.min.x + 20.0, r.min.y + 30.0);
            return page.hide();
        }
        // One that has none says so, and until then those of the page before stay.
        if self.site().is_some_and(|s| s.url.starts_with(msn::HOME))
            && let [left, right] = &self.sites.rim[..]
        {
            msn::paint_rim(ui, r, left, right);
        }
        if let Some((_, image)) = self.sites.stand_in.filter(|s| self.place == Place::Web(s.0)) {
            ui.painter().image(r, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        let covered = ui.ctx.stage.is_some() || self.menu.is_some() || self.favs.open.is_some() || self.favs.edits.is_some();
        // It comes when the page has faded in, and stays for one more frame when something covers it.
        if ui.opacity >= 1.0 && !(covered && self.sites.covered) {
            page.place(pixels(ui.ctx, r), page.is_shown() || !covered);
        } else {
            page.hide();
        }
        if covered != self.sites.covered || ui.ctx.stage.is_some() {
            self.sites.covered = covered;
            ui.ctx.request_repaint();
        }
    }
}

fn pixels(ctx: &Context, r: Rect) -> RECT {
    let px = |v: f32| (v * ctx.pixels_per_point).round() as i32;
    RECT { left: px(r.min.x), top: px(r.min.y), right: px(r.max.x), bottom: px(r.max.y) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (typed, url) in [
            ("example.com", Some("https://example.com")),
            (" example.com/a?b=c ", Some("https://example.com/a?b=c")),
            ("http://example.com", Some("http://example.com")),
            ("localhost:8080/x", Some("http://localhost:8080/x")),
            ("example.com:444", Some("https://example.com:444")),
            ("hello", None),
            ("what is a.b", None),
            ("javascript:alert(1)", None),
            ("file:///C:/x.html", None),
            ("C:\\Users", None),
            ("ann@example.com", None),
            ("a..b", None),
        ] {
            assert_eq!(address(typed).as_deref(), url, "{typed}");
        }
        // What is no address is a page of ours, or is searched for.
        let mut files = Files::new(Place::Stuff);
        for (typed, act) in [
            ("example.com", "Web(\"https://example.com\")"),
            ("my music", "Go(Music)"),
            ("cats & dogs", "Web(\"https://www.google.com/search?q=cats%20%26%20dogs\")"),
            ("C:\\Windows", "Go(Folder(\"C:\\\\Windows\"))"),
        ] {
            let mut acts = Vec::new();
            files.enter(typed, &mut acts);
            assert_eq!(format!("{acts:?}"), format!("[{act}]"));
        }
        files.msn = true;
        let mut acts = Vec::new();
        files.enter("cats", &mut acts);
        assert_eq!(format!("{acts:?}"), "[Web(\"https://www.bing.com/search?q=cats\")]");
        // The visits that no Back or Forward leads to are forgotten.
        let mut files = Files::new(Place::Stuff);
        files.open_web("https://a.example");
        files.go(Place::Panel);
        files.open_web("https://b.example");
        assert_eq!((files.sites.all.len(), files.url().as_deref()), (2, Some("https://b.example")));
        files.back.clear();
        files.go(Place::Search);
        files.back.clear();
        files.open_web("https://c.example");
        assert_eq!(files.sites.all.len(), 1);
        assert_eq!(host("https://www.example.com/a@b"), "example.com");
        assert_eq!(host("https://bank.com@evil.com/"), "evil.com");
        assert_eq!(host("http://example.com"), "not secure: example.com");
    }
}
