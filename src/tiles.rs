//! "Add or Remove Bar Tiles", after the user's design in Figma. An ordinary window with a process of its own, which
//! the sidebar starts. `assets/tiles-frame.png` is the empty window, `tiles-parts.png` has the buttons and pictures.

use rust_glass::WindowIcon;
use rust_glass::prelude::*;
use rust_glass::winit::event::WindowEvent;
use rust_glass::winit::window::Window as Host;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::Shell::SIIGBF_THUMBNAILONLY;

use crate::piece::{self, Message};
use crate::pins::{self, Pins};
use crate::side::{self, Tile};
use crate::window::{self, LIGHT, PARTS, PARTS_SIZE as DESIGN};
use crate::{live, look, picture};

/// The empty window.
pub const FRAME: &[u8] = include_bytes!("../assets/tiles-frame.png");
/// Top and bottom of both lists in the design.
const LIST: (f32, f32) = (121.0, 731.0);
const DEEP: Color = Color::hex(0x13529D);

fn about(tile: Tile) -> &'static str {
    match tile {
        Tile::User => "Your picture and name. Click it to lock this computer, log off or change your account.",
        Tile::City => "A city and the time there. Click it to choose another city.",
        Tile::Contacts => "The people you write to most. Click one to see their card, with ways to reach them.",
        Tile::Mail => "Your new mail, as your mail program announces it. Click one to open that program.",
        Tile::Calendar => "Your appointments of today and tomorrow, from the calendar of MSN Explorer. Click one to open it.",
        Tile::Slides => "Shows the photos in your Pictures folder, one after the other.",
        Tile::Player => "Play, pause and skip songs of any music program, without opening its window.",
        Tile::Online => "Shows the network you are connected to. Click it for the network settings.",
        Tile::Notes => "A note that is always in sight, for a shopping list or whatever you shouldn't forget.",
        Tile::Programs => "Your favorite programs and folders, one click away.",
        Tile::News => "The latest headlines, read twice an hour. Click one to read it in your browser.",
        Tile::Clock => "The time and the date.",
    }
}

/// Opens the file with the settings of a tile that has any.
fn properties(tile: Tile) -> Option<fn()> {
    match tile {
        // SAFETY: a plain call.
        Tile::City => Some(|| side::choose_city(unsafe { GetActiveWindow() }.0 as isize)),
        Tile::Contacts => Some(side::show_contacts),
        Tile::Calendar => Some(|| side::show_calendar("")),
        Tile::Programs | Tile::News => Some(side::edit_pins),
        Tile::Notes => Some(side::edit_note),
        _ => None,
    }
}

#[derive(Default)]
pub struct Tiles {
    pub pins: Pins,
    /// The frame, the parts, the parts of Start, letters and the skyline.
    art: Option<[ImageId; 5]>,
    /// The picture of the user's account.
    me: Option<ImageId>,
    hwnd: isize,
    /// How far the lists are scrolled.
    pub scroll: [f32; 2],
}

pub fn run() -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let icon = picture::from_png(PARTS).ok().map(|p| {
        // The calendar with the clock.
        let row = |y: usize| &p.rgba[(y * p.width as usize + 1172) * 4..][..64 * 4];
        WindowIcon { width: 64, height: 64, rgba: (248..312).flat_map(row).copied().collect() }
    });
    let options = Options { title: piece::TILES.into(), size: (DESIGN.x, DESIGN.y), icon, ..piece::options(piece::TILES) };
    rust_glass::run(options, Tiles { pins: pins::load().unwrap_or_default(), ..Default::default() })
}

impl Tiles {
    pub fn load_art(&mut self, ctx: &mut Context) {
        self.art = look::art(ctx, [FRAME, PARTS, include_bytes!("../assets/start-parts.png"), side::LETTERS, side::CITY]);
        self.me = live::user_picture().and_then(|p| picture::from_path(&p, 96, SIIGBF_THUMBNAILONLY)).map(|p| p.upload(ctx));
    }

    fn part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some([_, parts, ..]) = self.art {
            look::part(&mut ui.painter(), parts, DESIGN, from, to);
        }
    }

    fn icon(&self, ui: &mut Ui, tile: Tile, to: Rect) {
        let square = |x: f32, y: f32, side: f32| rect(x, y, side, side);
        match tile {
            Tile::User if self.me.is_some() => {
                let b = to.shrink(to.width() * 0.06);
                ui.painter().shadow(b.translate(vec2(0.0, 1.0)), 0.0, 4.0, Color::black(0.4));
                ui.painter().image(b, 0.0, self.me.unwrap_or_default(), rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            Tile::City => {
                let b = to.shrink(to.width() * 0.06);
                ui.painter().gradient(b, 2.0, Color::hex(0x3F78C9), Color::hex(0x1F4F9E), vec2(0.0, 1.0));
                if let Some([.., sky]) = self.art {
                    look::part(&mut ui.painter(), sky, side::CITY_SIZE, square(48.0, 0.0, 36.0), b);
                }
                ui.painter().stroke(b.shrink(0.5), 2.0, 1.0, Color::hex(0x16407F));
            }
            Tile::User | Tile::Contacts => look::buddy(&mut ui.painter(), to.shrink(to.width() * 0.06)),
            Tile::Slides => {
                if let Some([_, _, start, ..]) = self.art {
                    look::part(&mut ui.painter(), start, vec2(362.0, 457.0), square(171.5, 128.0, 27.0), to);
                }
            }
            Tile::Mail => {
                if let Some([_, _, _, letters, _]) = self.art {
                    let tall = to.width() * 101.0 / 128.0;
                    let at = rect(to.min.x, to.center().y - tall / 2.0, to.width(), tall);
                    look::part(&mut ui.painter(), letters, side::LETTERS_SIZE, rect(0.0, 24.0, 128.0, 101.0), at);
                }
            }
            Tile::Player => self.part(ui, square(586.0, 610.0, 32.0), to),
            Tile::Online => self.part(ui, square(586.0, 682.0, 32.0), to),
            Tile::Notes => self.part(ui, square(29.0, 241.0, 64.0), to),
            Tile::Programs => self.part(ui, square(586.0, 196.0, 32.0), to),
            Tile::Clock => self.part(ui, square(586.0, 124.0, 32.0), to),
            Tile::Calendar => {
                let at = |x: f32, y: f32, w: f32, h: f32| {
                    let s = to.width() / 32.0;
                    Rect::from_min_size(to.min + vec2(x * s, y * s), vec2(w * s, h * s))
                };
                let mut p = ui.painter();
                p.fill(at(4.0, 5.0, 26.0, 26.0), 1.0, Color::black(0.18));
                p.gradient(at(3.0, 3.0, 26.0, 26.0), 1.0, Color::WHITE, Color::hex(0xDCE6F4), vec2(0.0, 1.0));
                p.gradient(at(3.0, 3.0, 26.0, 7.0), 1.0, LIGHT, DEEP, vec2(0.0, 1.0));
                p.stroke(at(3.0, 3.0, 26.0, 26.0), 1.0, 1.0, Color::hex(0x7188A7));
                for i in 0..12 {
                    let ink = if i == 6 { Color::hex(0xF28C1E) } else { Color::hex(0xA9C1E4) };
                    p.fill(at(6.0 + (i % 4) as f32 * 5.3, 12.5 + (i / 4) as f32 * 5.2, 4.0, 3.8), 0.0, ink);
                }
            }
            Tile::News => {
                // The design only has the sign of a station whose news these aren't, so this is a plain newspaper.
                let at = |x: f32, y: f32, w: f32, h: f32| {
                    let s = to.width() / 32.0;
                    Rect::from_min_size(to.min + vec2(x * s, y * s), vec2(w * s, h * s))
                };
                let mut p = ui.painter();
                p.fill(at(4.0, 4.0, 26.0, 27.0), 1.0, Color::black(0.18));
                p.gradient(at(3.0, 2.0, 26.0, 27.0), 1.0, Color::WHITE, Color::hex(0xDCE6F4), vec2(0.0, 1.0));
                p.stroke(at(3.0, 2.0, 26.0, 27.0), 1.0, 1.0, Color::hex(0x7188A7));
                p.fill(at(6.0, 5.0, 20.0, 4.0), 0.0, DEEP);
                p.gradient(at(6.0, 11.0, 9.0, 8.0), 0.0, LIGHT, DEEP, vec2(0.0, 1.0));
                for (x, y, w) in [(17.0, 11.0, 9.0), (17.0, 14.0, 9.0), (17.0, 17.0, 9.0), (6.0, 21.0, 20.0), (6.0, 24.0, 20.0)] {
                    p.fill(at(x, y, w, 1.2), 0.0, Color::hex(0x7F8FA6));
                }
            }
        }
    }

    fn button(&self, ui: &mut Ui, id: Id, label: &str, from: Rect, to: Vec2, room: f32) -> Response {
        window::button(ui, self.art.map_or(ImageId::default(), |a| a[1]), id, label, from, to, room)
    }

    fn toggle(&mut self, ctx: &mut Context, tile: Tile) {
        match pins::edit(|p| p.toggle_tile(tile.names().0)) {
            Ok(()) => self.pins = pins::load().unwrap_or_default(),
            Err(e) => eprintln!("can't write the pins: {e}"),
        }
        piece::send(piece::SIDE, Message::PinsChanged);
        ctx.request_repaint();
    }
}

impl App for Tiles {
    fn window_created(&mut self, _: &mut Context, window: &Host) {
        self.hwnd = window::dress(window, DESIGN, false, 0.0).unwrap_or_default();
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.load_art(ctx);
    }

    fn window_event(&mut self, ctx: &mut Context, event: &WindowEvent) -> bool {
        // The user may come back from the text editor.
        if matches!(event, WindowEvent::Focused(true))
            && let Some(p) = pins::load()
        {
            self.pins = p;
            ctx.request_repaint();
        }
        false
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        window::moves(ctx, self.hwnd);
        let (f, zoomed) = window::place(ctx, self.hwnd);
        // Things on the right and at the bottom of the design move with their edge.
        let (o, right, low) = (f.min, f.max.x - DESIGN.x, f.max.y - DESIGN.y);
        region(ctx, "tiles", ctx.screen, |ui| {
            let Some([frame, parts, ..]) = self.art else { return };
            window::frame(ui, frame, DESIGN, f, [60.0; 4]);
            window::title(ui, parts, self.hwnd, f, zoomed, piece::TILES, false);

            let semi = Weight::Semibold;
            look::line(ui, "Add tiles", 23.0, semi, LIGHT, o.x + 29.0, o.y + 62.0);
            let wide = look::line(ui, "These tiles are available to add to your sidebar. Click one to add it. Or, ", 11.25, Weight::Medium, DEEP, o.x + 29.0, o.y + 83.5);
            let l = ui.layout_text("pin a folder", &TextStyle::new(11.25).weight(Weight::Medium));
            let b = rect(o.x + 29.0 + wide, o.y + 75.0, l.size.x, 18.0);
            let r = look::press(ui, Id::new("folder"), "Pin a folder", b);
            ui.painter().text(vec2(b.min.x, (o.y + 83.5 - l.size.y * 0.5).round()), &l, if r.hovered { LIGHT } else { DEEP });
            ui.painter().fill(rect(b.min.x, o.y + 91.0, b.width(), 1.0), 0.0, DEEP.alpha(0.6));
            ui.focus_ring(r.id, b, 2.0);
            if r.clicked {
                side::pick_folder();
            }
            look::line(ui, "Remove tiles", 23.0, semi, LIGHT, right + 586.0, o.y + 62.0);
            look::line(ui, "Click below to remove a tile", 11.25, Weight::Medium, DEEP, right + 586.0, o.y + 83.5);

            let (hidden, shown): (Vec<Tile>, Vec<Tile>) = Tile::ALL.into_iter().partition(|t| self.pins.hides(t.names().0));
            let whole = ui.clip;
            let mut change = None;

            let area = Rect { min: vec2(o.x + 24.0, o.y + LIST.0), max: vec2(right + 546.0, low + LIST.1) };
            ui.clip = area;
            let top = area.min.y + 2.0 - self.scroll[0];
            let mut y = top;
            if hidden.is_empty() {
                look::line(ui, "All tiles are in your sidebar.", 12.0, Weight::Regular, Color::BLACK, o.x + 29.0, y + 8.0);
            }
            for tile in hidden {
                let x = o.x + 104.0;
                self.icon(ui, tile, rect(o.x + 29.0, y, 64.0, 64.0));
                let name = tile.names().1;
                look::line(ui, name, 13.5, semi, DEEP, x, y + 8.0);
                let l = ui.layout_text(about(tile), &TextStyle::new(11.25).weight(Weight::Medium).wrap(area.max.x - x - 4.0));
                ui.painter().text(vec2(x, y + 19.0), &l, Color::BLACK);
                let at = vec2(x, (y + 24.0 + l.size.y).round());
                let r = self.button(ui, Id::new(("show", name)), &format!("Show {name} in my sidebar"), rect(104.0, 189.0, 172.0, 22.0), at, 4.0);
                if r.clicked {
                    change = Some(tile);
                }
                y = at.y + 52.0;
            }
            ui.clip = whole;
            window::bar(ui, parts, 0, right + 546.0, area, (area.min.y, area.max.y), y - top - 26.0, &mut self.scroll[0]);

            let area = Rect { min: vec2(right + 580.0, o.y + LIST.0), max: vec2(right + 814.0, low + LIST.1) };
            ui.clip = area;
            let top = area.min.y + 3.0 - self.scroll[1];
            let mut y = top;
            for tile in shown {
                let x = right + 629.0;
                self.icon(ui, tile, rect(right + 586.0, y, 32.0, 32.0));
                let name = tile.names().1;
                look::line(ui, name, 13.5, semi, DEEP, x, y + 8.0);
                if self.button(ui, Id::new(("hide", name)), &format!("Hide {name}"), rect(629.0, 144.0, 95.0, 22.0), vec2(x, y + 20.0), 4.0).clicked {
                    change = Some(tile);
                }
                if let Some(open) = properties(tile)
                    && self.button(ui, Id::new(("properties", name)), &format!("Properties of {name}"), rect(735.0, 148.0, 74.0, 18.0), vec2(right + 735.0, y + 24.0), 0.0).clicked
                {
                    open();
                }
                y += 72.0;
            }
            ui.clip = whole;
            window::bar(ui, parts, 1, right + 816.0, area, (area.min.y, area.max.y), y - top - 26.0, &mut self.scroll[1]);
            if let Some(tile) = change {
                self.toggle(ui.ctx, tile);
            }
        });
    }
}
