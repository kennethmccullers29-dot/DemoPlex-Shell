//! The page "my Control Panel" of the file window. The original demo has none, so it is after its page "my Network
//! Connections": settings of Windows by category, and all that the control panel of Windows has.

use super::programs::Shelf;
use super::*;

/// The banner of that page, without its words.
const BANNER: Rect = Rect { min: vec2(0.0, 312.0), max: vec2(558.0, 526.0) };
/// The control panel of Windows with all of its items. An item is written behind it.
pub const ALL: &str = "::{21EC2020-3AEA-1069-A2DD-08002B30309D}";
const ROW: f32 = 27.0;

/// Each with a tile of `files-programs.png`, or the item whose icon it gets, and pages of the settings of Windows.
type Category = (&'static str, Result<usize, &'static str>, [(&'static str, &'static str); 4]);
pub const PAGES: [Category; 11] = [
    ("System", Err("BB06C0E4-D293-4F75-8A90-CB05B6477EEE"), [("About this computer", "ms-settings:about"), ("Storage", "ms-settings:storagesense"), ("Power and battery", "ms-settings:powersleep"), ("Windows Update", "ms-settings:windowsupdate")]),
    ("Security", Ok(0), [("Windows Security", "windowsdefender:"), ("Ways to sign in", "ms-settings:signinoptions"), ("Privacy", "ms-settings:privacy"), ("Find my device", "ms-settings:findmydevice")]),
    ("Network & Internet", Ok(5), [("Internet connection", "ms-settings:network-status"), ("Wi-Fi", "ms-settings:network-wifi"), ("VPN", "ms-settings:network-vpn"), ("Proxy", "ms-settings:network-proxy")]),
    ("Devices", Err("A8A91A66-3A7D-4424-8D24-04E180695C7A"), [("Bluetooth", "ms-settings:bluetooth"), ("Printers and scanners", "ms-settings:printers"), ("Mouse", "ms-settings:mousetouchpad"), ("Typing", "ms-settings:typing")]),
    ("Appearance", Ok(4), [("Desktop picture", "ms-settings:personalization-background"), ("Colors", "ms-settings:colors"), ("Display", "ms-settings:display"), ("Lock screen", "ms-settings:lockscreen")]),
    ("Sound & Video", Ok(2), [("Sound", "ms-settings:sound"), ("Volume of programs", "ms-settings:apps-volume"), ("Microphone", "ms-settings:privacy-microphone"), ("Camera", "ms-settings:camera")]),
    ("User Accounts", Ok(1), [("Your account", "ms-settings:yourinfo"), ("Other people", "ms-settings:otherusers"), ("E-mail and accounts", "ms-settings:emailandaccounts"), ("Backup", "ms-settings:backup")]),
    ("Programs", Ok(6), [("my Programs", "my Programs"), ("Remove a program", "ms-settings:appsfeatures"), ("Default programs", "ms-settings:defaultapps"), ("Start with Windows", "ms-settings:startupapps")]),
    ("Date & Language", Err("E2E7934B-DCE5-43C4-9576-7FE4F75E7480"), [("Date and time", "ms-settings:dateandtime"), ("Language", "ms-settings:regionlanguage"), ("Region", "ms-settings:regionformatting"), ("Speech", "ms-settings:speech")]),
    ("Ease of Access", Err("D555645E-D4F8-4C29-A827-D93C859C4F2A"), [("Text size", "ms-settings:easeofaccess-display"), ("Magnifier", "ms-settings:easeofaccess-magnifier"), ("Narrator", "ms-settings:easeofaccess-narrator"), ("Contrast", "ms-settings:easeofaccess-highcontrast")]),
    ("Games", Ok(3), [("Game Bar", "ms-settings:gaming-gamebar"), ("Game Mode", "ms-settings:gaming-gamemode"), ("Recording games", "ms-settings:gaming-gamedvr"), ("Graphics", "ms-settings:display-advancedgraphics")]),
];

/// The categories with those of their pages that have `text` in their name, or all if the category has it.
pub fn find(text: &str) -> Vec<(&'static Category, Vec<(&'static str, &'static str)>)> {
    let text = text.trim().to_lowercase();
    let has = |name: &str| name.to_lowercase().contains(&text);
    let all = PAGES.iter().map(|c| (c, c.2.iter().copied().filter(|p| has(c.0) || has(p.0)).collect::<Vec<_>>()));
    all.filter(|c| !c.1.is_empty()).collect()
}

fn icon(id: &str) -> PathBuf {
    format!("{ALL}\\::{{{id}}}").into()
}

impl Files {
    pub(super) fn start_panel(&mut self) {
        self.read_aside(|| News::Panel(apps::inside(ALL)));
    }

    pub(super) fn left_of_panel(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        let open = |what: &str| Act::Start(what.into());
        if let Some(f) = self.unfold(ui, "control ", "tasks", 14.5, x, &mut y) {
            let tasks = vec![
                ("Windows settings", open("ms-settings:")),
                ("About this computer", open("ms-settings:about")),
                ("Remove a program", open("ms-settings:appsfeatures")),
                ("Check for updates", open("ms-settings:windowsupdate")),
                ("my Programs", Act::Go(Place::Programs(None))),
                ("my Login Screen", Act::Login),
                ("Add to favorites", Act::Favorite),
            ];
            y = self.list_of_tasks(ui, x, y + 23.0, tasks, acts);
            self.folded(ui, f, &mut y);
        }
        y += 12.0;
        if let Some(f) = self.unfold(ui, "find ", "settings", 14.5, x, &mut y) {
            y = self.narrow(ui, x, y + 23.0, acts);
            self.folded(ui, f, &mut y);
        }
        y
    }

    fn banner_of_panel(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) {
        let s = (area.height() / BANNER.height()).min(area.width() / BANNER.width());
        let o = vec2((area.center().x - BANNER.width() * s / 2.0).round(), area.min.y);
        self.sheet_part(ui, BANNER, Rect::from_min_size(o, BANNER.size() * s));
        let blue = Color::hex(0x2163BC);
        look::line(ui, "Windows", 12.5 * s, Weight::Regular, blue, o.x + 194.0 * s, o.y + 38.0 * s);
        let style = TextStyle::new(33.0 * s);
        let (a, b) = (ui.layout_text("my ", &style), ui.layout_text("Control Panel", &style));
        let at = vec2(o.x + 210.0 * s, (o.y + 60.0 * s - a.size.y / 2.0).round());
        ui.painter().text(at, &a, LIGHT);
        ui.painter().text(at + vec2(a.size.x, 0.0), &b, blue);
        for (n, (words, what)) in [("Connect to Internet", "ms-settings:network"), ("Repair a problem", "ms-settings:troubleshoot"), ("Get help", "ms-contact-support:")].into_iter().enumerate() {
            let c = o + vec2(236.0 + 122.0 * n as f32, 112.0) * s;
            let l = look::fit(ui, words, &TextStyle::new((10.8 * s).max(8.5)).weight(Weight::Semibold), 118.0 * s);
            let b = Rect::from_center_size(c + vec2(0.0, 10.0 * s), vec2(114.0, 76.0) * s);
            let r = look::press(ui, Id::new(("panel", n)), words, b);
            let y = c.y + 37.0 * s;
            ui.painter().text(vec2((c.x - l.size.x / 2.0).round(), (y - l.size.y / 2.0).round()), &l, if r.hovered { LIGHT } else { blue });
            ui.focus_ring(r.id, b, 5.0);
            if r.clicked {
                acts.push(Act::Start(what.into()));
            }
        }
    }

    pub(super) fn panel_page(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        let mut list = Rect { max: area.max - vec2(7.0, 6.0), ..area };
        let text = self.filter.text.trim().to_lowercase();
        if text.is_empty() && area.height() > programs::SMALL {
            let high = (area.height() * 0.34).clamp(110.0, BANNER.height()).round();
            self.banner_of_panel(ui, rect(area.min.x, area.min.y, area.width(), high), acts);
            list.min.y += high;
        } else {
            list.min.y += 8.0;
        }
        self.tray(ui, list);
        let whole = ui.clip;
        ui.clip = list.shrink(1.0);
        if !self.panel.is_empty() {
            self.scroll = self.return_to.take().unwrap_or(self.scroll);
        }
        let top = list.min.y - self.scroll;
        let (x, wide) = (list.min.x + 8.0, list.width() - 16.0);
        let act = |to: &str| if to == "my Programs" { Act::Go(Place::Programs(None)) } else { Act::Start(to.into()) };
        let shelves: Vec<Shelf> = find(&text)
            .into_iter()
            .map(|(c, words)| Shelf { title: c.0.into(), art: c.1.map_err(|id| Some(icon(id))), words: words.iter().map(|w| (w.0.to_string(), act(w.1))).collect(), act: None })
            .collect();
        let none = shelves.is_empty();
        let mut high = 14.0 + self.shelves(ui, vec2(x, top + 14.0), wide, list, shelves, acts);
        let items: Vec<apps::App> = self.panel.iter().filter(|a| a.name.to_lowercase().contains(&text)).cloned().collect();
        if !items.is_empty() {
            two(ui, "all ", "control panel items", 14.5, x + 8.0, top + high + 8.0);
            high += 28.0;
            let columns = (wide / 190.0).floor().max(1.0) as usize;
            let pitch = (wide / columns as f32).floor();
            for (n, a) in items.iter().enumerate() {
                let b = rect(x + (n % columns) as f32 * pitch, top + high + (n / columns) as f32 * ROW, pitch - 4.0, ROW - 2.0);
                if !b.intersects(&list) {
                    continue;
                }
                let r = look::press(ui, Id::new(("panel item", &a.id)), &a.name, b);
                if r.hovered {
                    ui.painter().fill(b, 3.0, LIGHT.alpha(0.15));
                }
                // Windows has no icon for the fonts here, but for their folder.
                let fonts = a.id.ends_with("\\Fonts").then(|| shell::known(&FOLDERID_Fonts)).flatten();
                self.small(ui, fonts.as_deref().unwrap_or(Path::new(&a.id)), 0, rect(b.min.x + 8.0, b.min.y + 2.5, 20.0, 20.0));
                let l = look::fit(ui, &a.name, &TextStyle::new(10.8), pitch - 44.0);
                ui.painter().text(vec2(b.min.x + 35.0, (b.center().y - l.size.y / 2.0).round()), &l, if r.hovered { DEEP } else { GREY });
                ui.focus_ring(r.id, b, 3.0);
                if r.clicked {
                    acts.push(Act::Start(a.id.clone()));
                }
            }
            high += items.len().div_ceil(columns) as f32 * ROW + 8.0;
        } else if none {
            look::line(ui, "There is no setting like this.", 10.8, Weight::Regular, GREY, x + 6.0, list.min.y + 20.0);
        }
        ui.clip = whole;
        self.page_bar(ui, bar, list, high);
    }
}
