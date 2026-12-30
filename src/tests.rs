use std::path::PathBuf;
use std::time::{Duration, Instant};

use rust_glass::headless::Headless;
use rust_glass::prelude::*;

use crate::live::Song;
use crate::pins::{Line, Person, Pins};
use crate::windows_list::{Facts, Win, belongs_in_bar, merge};
use crate::*;

#[test]
fn gives_up_after_three_restarts_in_a_minute() {
    let (mut r, t) = (parent::Restarts::default(), Instant::now());
    assert_eq!([0, 1, 2, 3].map(|s| r.allow(t + Duration::from_secs(s))), [true, true, true, false]);
    assert!(r.allow(t + Duration::from_secs(120)));
}

#[test]
fn only_a_windows_key_alone_opens_start() {
    let mut a = parent::Alone::default();
    let (win, other) = (true, false);
    assert!(!a.key(win, true) && !a.key(win, true) && a.key(win, false));
    // Win+E.
    assert!(!a.key(win, true) && !a.key(other, true) && !a.key(other, false) && !a.key(win, false));
    // A release without a press.
    assert!(!a.key(win, false));
}

#[test]
fn leaves_room_for_the_pieces() {
    let screen = windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    let free = |scale| {
        let r = desk::free_area(screen, scale, true);
        (r.left, r.top, r.right, r.bottom)
    };
    assert_eq!(free(1.0), (0, 0, 1813, 1058));
    assert_eq!(free(1.5), (0, 0, 1759, 1047));
    assert_eq!(desk::free_area(screen, 1.0, false).right, 1920);
}

#[test]
fn picks_the_windows_for_the_bar() {
    let w = Facts { title: "Notes".into(), visible: true, ..Default::default() };
    assert!(belongs_in_bar(&w));
    assert!(!belongs_in_bar(&Facts { title: "  ".into(), ..w.clone() }));
    assert!(!belongs_in_bar(&Facts { visible: false, ..w.clone() }));
    assert!(!belongs_in_bar(&Facts { cloaked: true, app: true, ..w.clone() }));
    assert!(!belongs_in_bar(&Facts { owned: true, ..w.clone() }));
    assert!(!belongs_in_bar(&Facts { tool: true, ..w.clone() }));
    assert!(belongs_in_bar(&Facts { owned: true, app: true, ..w }));
}

#[test]
fn taskbar_buttons_have_menus_and_previews() {
    use windows::Win32::Foundation::RECT;
    use windows_list::{Do, Sizes, menu};
    let what = |s: Sizes, n| menu(s, n).iter().map(|i| i.as_ref().map(|i| i.1)).collect::<Vec<_>>();
    let s = Sizes { can_minimize: true, can_maximize: true, ..Default::default() };
    assert_eq!(what(s, 1), [Some(Do::Minimize), Some(Do::Maximize), None, Some(Do::Close)]);
    assert_eq!(what(Sizes { minimized: true, maximized: true, ..s }, 3), [Some(Do::Restore), None, Some(Do::Close), Some(Do::CloseAll)]);
    assert_eq!(what(Sizes { maximized: true, ..s }, 1), [Some(Do::Restore), Some(Do::Minimize), None, Some(Do::Close)]);
    assert_eq!(what(Sizes::default(), 1), [Some(Do::Close)]);
    // Handles come back whole, and pictures keep their shape and stay in their place.
    for h in [0x1234isize, 0x7FFF_FFFF, 0x8000_0001u32 as i32 as isize] {
        assert_eq!(preview::unpack(preview::pack(h, 3839, 161)), (h, 3839, 161));
    }
    let room = RECT { left: 10, top: 20, right: 210, bottom: 120 };
    let at = |w, h| { let r = preview::fit((w, h), room); (r.left, r.top, r.right, r.bottom) };
    assert_eq!((at(1600, 800), at(400, 800), at(40, 20)), ((10, 20, 210, 120), (85, 20, 135, 120), (90, 60, 130, 80)));
    assert_eq!(at(0, 0), (110, 70, 110, 70));
    // As many as there are fit on the screen.
    assert_eq!((preview::width(1, 1920.0), preview::width(8, 1920.0), preview::width(20, 1920.0)), (222.0, 222.0, 96.0));
}

#[test]
#[ignore = "opens a window for a moment"]
fn taskbar_menus_reach_other_programs() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_list::{Do, act, hwnd};
    // A window of another program, which doesn't take the keyboard.
    let script = "Add-Type -WarningAction Ignore -ReferencedAssemblies System.Windows.Forms 'public class Q : System.Windows.Forms.Form { protected override bool ShowWithoutActivation { get { return true; } } protected override System.Windows.Forms.CreateParams CreateParams { get { var p = base.CreateParams; p.ExStyle |= 0x08000000; return p; } } }'; $f = New-Object Q; $f.Text = 'LongDays menu test'; $f.Add_Shown({ [Console]::Out.WriteLine($f.Handle) }); [Windows.Forms.Application]::Run($f)";
    let mut p = std::process::Command::new("powershell").args(["-NoProfile", "-Command", script]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(p.stdout.take().unwrap()), &mut line).unwrap();
    let w: isize = line.trim().parse().unwrap();
    // SAFETY: plain calls, also for a window that is gone.
    let is = |what: unsafe fn(windows::Win32::Foundation::HWND) -> windows::core::BOOL| unsafe { what(hwnd(w)) }.as_bool();
    let mut wait = |what: &str, done: &dyn Fn() -> bool| {
        let since = Instant::now();
        while !done() {
            if since.elapsed() > Duration::from_secs(5) {
                let _ = p.kill();
                panic!("waited for {what}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    act(w, Do::Maximize, &[w]);
    wait("being large", &|| is(|h| unsafe { IsZoomed(h) }));
    act(w, Do::Restore, &[w]);
    wait("its own size", &|| !is(|h| unsafe { IsZoomed(h) }));
    act(w, Do::Minimize, &[w]);
    wait("being small", &|| is(|h| unsafe { IsIconic(h) }));
    act(w, Do::Restore, &[w]);
    wait("coming back", &|| !is(|h| unsafe { IsIconic(h) }));
    act(w, Do::Close, &[w]);
    wait("being closed", &|| !is(|h| unsafe { IsWindow(Some(h)) }));
    let _ = p.wait();
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_preview() {
    use rust_glass::input::Event;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let size = preview::SIZE;
    let mut h = Headless::new((size.x * 6.0) as u32, (size.y * 2.0) as u32, 2.0).unwrap();
    let mut p = preview::Preview::default();
    p.setup(&mut h.ctx);
    // SAFETY: windows of this thread that are never shown, and messages for them.
    unsafe {
        let make = || CreateWindowExW(WS_EX_NOACTIVATE, windows::core::w!("STATIC"), windows::core::w!("test"), WS_POPUP, 0, 0, 9, 9, None, None, None, None).unwrap();
        let all = [make(), make(), make()];
        let cards = |n: usize| all[..n].iter().map(|w| preview::Card { of: w.0 as isize, title: "A window with a rather long title that goes on".into(), ..Default::default() }).collect();
        (p.cards, p.at) = (cards(3), all[0].0 as isize);
        (0..20).for_each(|_| h.step(&mut p, 0.05, &[Event::PointerMoved(vec2(size.x * 3.0 - 16.0, 14.0))]));
        save(&h, "preview.rgba");
        // The cross asks that window to close, and the others stay. A click elsewhere closes nothing, and all go.
        for (count, at, closes, stay) in [(3, vec2(size.x * 2.0 - 16.0, 14.0), Some(1), 3), (1, vec2(size.x - 16.0, 14.0), Some(0), 0), (3, vec2(size.x + 60.0, 80.0), None, 0)] {
            p.cards = cards(count);
            for e in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
                h.step(&mut p, 0.02, &[e]);
            }
            let (mut m, mut closed) = (MSG::default(), None);
            for (n, w) in all.iter().enumerate() {
                while PeekMessageW(&mut m, Some(*w), 0, 0, PM_REMOVE).as_bool() {
                    closed = closed.or((m.message == WM_CLOSE).then_some(n));
                }
            }
            assert_eq!((closed, p.cards.len()), (closes, stay));
        }
        all.iter().for_each(|w| DestroyWindow(*w).unwrap());
    }
}

/// Sends to the shell that runs, for two windows with the title "LongDays group".
#[test]
#[ignore = "needs the shell and two windows"]
fn a_group_shows_its_previews() {
    let screen = desk::screen();
    let wide = (screen.right - screen.left) as f32 / desk::scale();
    let mut h = Headless::new(wide as u32, desk::BAR as u32, 1.0).unwrap();
    let mut b = bar::Bar::default();
    b.setup(&mut h.ctx);
    b.hwnd = 1;
    let groups = windows_list::groups(&b.windows);
    let counts: Vec<usize> = groups.iter().map(Vec::len).collect();
    let (g, n) = groups.iter().enumerate().find_map(|(g, all)| all.iter().position(|i| b.windows[*i].title == "LongDays group").map(|n| (g, n))).unwrap();
    let (x, w) = bar::buttons(&counts, wide)[g][n];
    (0..30).for_each(|_| h.step(&mut b, 0.02, &[rust_glass::input::Event::PointerMoved(vec2(x + w / 2.0, 8.0))]));
    println!("the group has {} windows", counts[g]);
}

#[test]
fn buttons_keep_their_place_and_fit() {
    let win = |handle| Win { handle, title: String::new(), program: format!("{}", handle % 3) };
    let handles = |w: Vec<Win>| w.iter().map(|w| w.handle).collect::<Vec<_>>();
    assert_eq!(handles(merge(&[win(5), win(2), win(9)], vec![win(1), win(9), win(5)])), [5, 9, 1]);
    let old = [win(5), win(2), win(9), win(8)];
    assert_eq!(windows_list::groups(&old), [vec![0, 1, 3], vec![2]]);
    // As in the design: one window and a group of three, in the middle.
    let places = bar::buttons(&[1, 3], 1920.0);
    assert_eq!(places[1][0].0 - places[0][0].0, 161.0 + 2.0);
    // The first place is a whole number.
    assert!((places[0][0].0 + places[1][2].0 + 161.0 - 1920.0).abs() <= 1.0);
    for groups in [&[][..], &[1], &[9, 1, 30], &[1; 60]] {
        let all: Vec<_> = bar::buttons(groups, 1366.0).concat();
        assert!(all.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0 + 0.01));
        assert!(all.iter().all(|p| p.0 >= 80.0 && p.0 + p.1 <= 1277.0));
    }
}

fn programs() -> Vec<apps::App> {
    ["Calculator", "Media Player", "Notepad", "Paint", "Voicemeeter"].map(|n| apps::App { name: n.into(), id: n.into() }).into()
}

#[test]
fn finds_programs() {
    let (all, names) = (programs(), |text: &str| apps::search(&programs(), text));
    assert_eq!(names("").len(), all.len());
    // The start of the name, then of a word, then anything.
    assert_eq!(names(" PA"), [3, 2]);
    assert_eq!(names("p"), [3, 1, 2]);
    assert_eq!(names("me"), [1, 4]);
    assert!(names("xyz").is_empty());
    assert!(names("é").is_empty());
}

#[test]
fn pins_survive() {
    let text = "# mine\nperson = Ann | ann@example.com\nfolder = C:\\a = b\nperson = nobody\n\nwhat\nperson = Bo | https://chat.example/bo\nperson = Cy | cy@example.com | +1 555 (01) 02 | Pilot | May 20 | C:\\a.png | chat.example/cy\nperson = Di | | 7\nperson = Ed |\n";
    let mut p = Pins::parse(text);
    let ann = Person { name: "Ann".into(), mail: "ann@example.com".into(), ..Default::default() };
    assert_eq!(p.0[1], Line::Person(ann.clone()));
    assert_eq!(p.0[2], Line::Folder("C:\\a = b".into()));
    assert_eq!(p.0[3], Line::Other("person = nobody".into()));
    let all: Vec<Person> = p.people().cloned().collect();
    assert_eq!((&all[1].link[..], all[1].chat().unwrap()), ("https://chat.example/bo", "https://chat.example/bo".into()));
    assert_eq!((all[2].call().unwrap(), all[2].chat().unwrap(), &all[2].job[..]), ("tel:+15550102".into(), "https://chat.example/cy".into(), "Pilot"));
    assert_eq!((&all[3].phone[..], all[3].call().unwrap(), all.len()), ("7", "tel:7".into(), 5));
    assert_eq!(Pins::parse(&p.write()), p);
    assert_eq!(p.write().replace("Di |  | 7", "Di | | 7"), text);
    // A change keeps the place, and can't add lines.
    p.change_person(Some(&ann), Some(Person { name: "Ann | B\nfolder = x".into(), ..ann.clone() }));
    assert!(p.write().starts_with("# mine\nperson = Ann / B folder = x | ann@example.com\n"));
    p.change_person(Some(&all[1]), None);
    p.change_person(None, Some(ann));
    assert_eq!(p.people().map(|p| &p.name[..]).collect::<Vec<_>>(), ["Ann | B\nfolder = x", "Cy", "Di", "Ed", "Ann"]);
}

#[test]
fn knows_when_birthdays_are() {
    let left = |b: &str| Person { birthday: b.into(), ..Default::default() }.days_left(JUNE);
    assert_eq!(["6/15", "June 16", "17 jun 1990", "1990-06-18", "6/19/1990", "20.6.1990", "June 21st, 1990"].map(left), [0, 1, 2, 3, 4, 5, 6].map(Some));
    assert_eq!(left("June 14"), Some(364));
    assert_eq!(["", "soon", "13/40", "June", "1990"].map(left), [None; 5]);
}

#[test]
fn letters_are_put_together() {
    use send::{Draft, File, How, begin, compose, is_address, last, people};
    for bad in ["", "a", "@b", "a@", "a@b@c", "a b@c.d", "a@b.c>\r\nDATA", "a@b..c", "\u{e4}@b.c", "a@.b"] {
        assert!(!is_address(bad), "{bad}");
    }
    let known = [Person { name: "Louis Palermo".into(), mail: "louis@example.com".into(), ..Default::default() }];
    let p = |s: &str| people(s, &known).map(|p| p.into_iter().map(|(n, a)| format!("{n}/{a}")).collect::<Vec<_>>().join(" "));
    assert_eq!(p("a@b.c, \"Doe, Jo\" <jo@b.c>; louis palermo ,").unwrap(), "/a@b.c Doe, Jo/jo@b.c Louis Palermo/louis@example.com");
    assert!(p("a@b.c, bob").unwrap_err().contains("bob") && p(" ,; ").unwrap().is_empty());
    assert_eq!((last("a, b"), last("\"a, b"), last("x")), (2, 0, 0));
    let d = Draft {
        to: "\"Doe, Jo\" <jo@b.c>".into(),
        cc: "J\u{f6}rg <joerg@b.c>, JO@b.c".into(),
        subject: "Gr\u{fc}\u{df}e\r\nBcc: x@y.z".into(),
        text: "Hi\n.\n..dots\n\u{65e5}\u{672c} \u{1f600}\n\nEnd".into(),
        files: vec![File { name: "Pl\u{e4}n.bin".into(), kind: "application/x-thing".into(), data: (0..=255).collect() }],
        before: vec!["1@x".into(), "2@x".into()],
        level: 1,
    };
    let (raw, to) = compose(&d, "Sondra M", "sondra@gmail.com", &[]).unwrap();
    assert_eq!(to, ["jo@b.c", "joerg@b.c"]);
    assert!(raw.is_ascii() && !raw.windows(2).any(|w| (w[0] == b'\r') != (w[1] == b'\n')));
    let text = String::from_utf8(raw.clone()).unwrap();
    assert!(!text.contains("\r\nBcc:") && text.contains("X-Priority: 1") && text.contains("In-Reply-To: <2@x>"), "{text}");
    // A draft comes back as it was.
    let back = begin(&raw, How::Edit, "sondra@gmail.com");
    assert_eq!(back, Draft { cc: "J\u{f6}rg <joerg@b.c>, JO@b.c".into(), subject: "Gr\u{fc}\u{df}e Bcc: x@y.z".into(), ..d.clone() });
    let r = begin(&raw, How::ReplyAll, "jo@b.c");
    assert_eq!((&r.to[..], &r.cc[..]), ("Sondra M <sondra@gmail.com>", "J\u{f6}rg <joerg@b.c>"));
    assert!(r.subject.starts_with("Re: Gr") && r.text.contains("Sondra M wrote:\n> Hi\n> .\n> ..dots") && r.before.len() == 3 && r.files.is_empty(), "{r:?}");
    assert_eq!(begin(&compose(&r, "", "jo@b.c", &[]).unwrap().0, How::Reply, "x@y.z").subject, r.subject);
    // An answer to what one sent goes to the same people.
    assert_eq!(begin(&raw, How::Reply, "sondra@gmail.com").to, d.to);
    let f = begin(&raw, How::Forward, "jo@b.c");
    assert!(f.to.is_empty() && f.subject.starts_with("Fwd: Gr") && f.files == back.files && f.before.is_empty());
    assert_eq!(begin(b"", How::Reply, "a@b.c"), Draft::default());
}

#[test]
fn start_shows_pins_then_the_most_used() {
    let apps: Vec<_> = ["Adobe Photoshop 2026", "Discord", "Discord Updater", "Notepad", "Paint"].map(|n| apps::App { name: n.into(), id: n.into() }).into();
    let counts = [("paint", 9), ("notepad", 4), ("discord updater", 5), ("discord", 0)].map(|(n, c)| (n.to_string(), (c, 0))).into();
    let used = apps::most_used(&apps, &counts);
    assert_eq!(used, [4, 2, 3]);
    let numbers = |p: &Pins| start::favorites(&apps, &used, p).iter().map(|f| f.0).collect::<Vec<_>>();
    // The design has Discord, Photoshop and Notepad, in this order.
    let mut p = Pins::default();
    assert_eq!(numbers(&p), [1, 0, 3, 4, 2]);
    p.toggle_app("Adobe Photoshop 2026");
    assert_eq!(numbers(&p), [1, 3, 4, 2]);
    p.toggle_app("Paint");
    assert_eq!(numbers(&p), [1, 3, 4, 2]);
    assert_eq!(p.apps().last().unwrap().0, "Paint");
    assert_eq!(Pins::parse(&p.write()), p);
    assert_eq!(apps::rot13("Zvpebfbsg.Cnvag_8!Ncc"), "Microsoft.Paint_8!App");
}

#[test]
fn tilting_keeps_the_color() {
    let p = picture::Picture { width: 48, height: 48, rgba: [200, 100, 50, 255].repeat(48 * 48) }.tilted();
    let at = |x: usize, y: usize| &p.rgba[(y * 48 + x) * 4..][..4];
    assert_eq!(at(24, 24), [200, 100, 50, 255]);
    assert_eq!(at(0, 0)[3], 0);
}

#[test]
fn blur_smooths_and_keeps_the_brightness() {
    // Lines as thin as those of letters.
    let rgba: Vec<u8> = (0..40 * 30).flat_map(|i| if i % 40 % 4 < 2 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }).collect();
    let p = picture::Picture { width: 40, height: 30, rgba }.blurred(4);
    let inside = (0..30).flat_map(|y| (12..28).map(move |x| (y * 40 + x) * 4)).map(|i| p.rgba[i]);
    assert!(inside.clone().all(|v| (120..=136).contains(&v)), "{:?}", inside.collect::<Vec<_>>());
    assert!(p.rgba.chunks(4).all(|c| c[3] == 255));
    let flat = picture::Picture { width: 9, height: 7, rgba: [10, 200, 90, 255].repeat(63) };
    assert!(flat.clone().blurred(4) == flat);
}

#[test]
fn sidebar_fits_every_screen() {
    use side::{Tile, layout};
    let (show_all, usual) = (|_| false, side::arranged(&[]));
    // The design, which has no mail: 17 contacts, 7 programs and 4 headlines fill 1058 points, each tile where it was drawn.
    let tops: Vec<f32> = layout(1058.0, &usual, [17, 0, 0, 7, 4], |t| matches!(t, Tile::User | Tile::City | Tile::Mail | Tile::Calendar)).iter().map(|t| t.1).collect();
    assert_eq!(tops, [25.0, 425.0, 526.0, 590.0, 618.0, 738.0, 918.0, 1018.0]);
    for height in [300.0, 500.0, 700.0, 746.0, 1058.0, 1418.0] {
        for contacts in [0, 3, 200] {
            let tiles = layout(height, &usual, [contacts, 9, 8, 7, 20], show_all);
            assert_eq!(tiles.last().unwrap().2, height);
            assert!(tiles.windows(2).all(|t| t[0].2 <= t[1].1), "{height} {contacts} {tiles:?}");
        }
    }
    let tiles = layout(1058.0, &usual, [1, 2, 5, 7, 20], |t| t == Tile::Notes);
    assert!(tiles.len() == 11 && tiles.iter().all(|t| t.0 != Tile::Notes));
}

#[test]
fn tiles_can_be_put_in_order() {
    use side::{Tile, arranged, layout, moved};
    assert_eq!(arranged(&[]), Tile::ALL);
    // What isn't named comes after the one it usually follows, and names can be wrong, twice or the clock.
    let order = arranged(&["clock", "Player", "nothing", "contacts", "player"]);
    assert_eq!(order[..7], [Tile::User, Tile::City, Tile::Player, Tile::Online, Tile::Notes, Tile::Programs, Tile::News]);
    assert_eq!(order[7..], [Tile::Contacts, Tile::Mail, Tile::Calendar, Tile::Slides, Tile::Clock]);
    let hides = |t| t == Tile::Slides;
    let shown = layout(1058.0, &Tile::ALL, [3, 2, 0, 7, 4], hides);
    let names = |all: &[Tile]| all.iter().map(|t| t.names().0).collect::<Vec<_>>().join(" ");
    let top = |t: Tile| shown.iter().find(|s| s.0 == t).unwrap().1;
    // A little of the way changes nothing, and neither does its own place.
    assert_eq!(moved(&Tile::ALL, &shown, Tile::Player, top(Tile::Player) - 20.0), Tile::ALL);
    let up = moved(&Tile::ALL, &shown, Tile::Player, -50.0);
    assert_eq!(names(&up), "Player User City Contacts Mail Calendar Slides Online Notes Programs News Clock");
    assert_eq!(names(&moved(&Tile::ALL, &shown, Tile::Contacts, 5000.0)), "User City Mail Calendar Slides Player Online Notes Programs News Contacts Clock");
    // It is kept in the file, once, and read again.
    let mut p = Pins::parse("hide = Notes\norder = News, Mail\n");
    p.set_order(&up.iter().map(|t| t.names().0).collect::<Vec<_>>());
    assert_eq!(p.write().matches("order").count(), 1);
    assert_eq!(arranged(&Pins::parse(&p.write()).order()), up);
}

#[test]
fn letters_stay_when_their_notification_goes() {
    use mail::{Letter, is_mail, merge};
    let l = |id: u32, new: bool| Letter { id, from: "A".into(), subject: format!("{id}"), new, at: id as i64 };
    let all = merge(&[], vec![l(1, true), l(3, true)]);
    assert_eq!(all, [l(3, true), l(1, true)]);
    let all = merge(&all, vec![l(4, true), l(3, true)]);
    assert_eq!(all, [l(4, true), l(3, true), l(1, false)]);
    assert_eq!(merge(&all, (5..30).map(|i| l(i, true)).collect()).len(), mail::MOST);
    assert!(is_mail("Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows", None));
    assert!(is_mail("Some.Program!App", Some("some.program!app")) && !is_mail("com.squirrel.Discord.Discord", Some("some.program!app")));
}

#[test]
fn balloons_say_who_writes_and_programs_can_be_quiet() {
    let m = |id: &str, title: &str, text: &str| balloons::Message { id: id.into(), app: "App".into(), title: title.into(), text: text.into(), to: 0 };
    let (first, text) = m("com.squirrel.Discord.Discord", "Joe", "Hi").lines();
    assert_eq!((&first[1], &text[..]), (&("Joe".into(), true), "Hi"));
    let (first, text) = m("Windows.Defender", "Scan", "Done").lines();
    assert_eq!((&first[0], &text[..]), (&("App".into(), true), "Scan\nDone"));
    // Without a text, the title is all there is.
    assert_eq!(m("com.squirrel.Discord.Discord", "Update", "").lines().1, "Update");
    let mut p = Pins::parse("");
    p.set_quiet("A!b", Some("One | two"));
    p.set_quiet("a!B", Some("One"));
    let mut p = Pins::parse(&p.write());
    assert!(p.quiet().eq([("a!B", "One")]) && p.is_quiet("A!B") && !p.is_quiet("c"));
    p.set_quiet("A!b", None);
    assert_eq!(p.quiet().count(), 0);
}

/// Three balloons, the menu, the cross, and that they go by themselves but wait for the mouse.
#[test]
#[ignore = "needs a graphics card"]
fn balloons_can_be_used() {
    use rust_glass::input::Event;
    use std::sync::atomic::{AtomicU32, Ordering};
    static OPENED: AtomicU32 = AtomicU32::new(0);
    let demo = Demo::new("balloons");
    // SAFETY: nothing else runs yet.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let mut h = Headless::new(4 * balloons::SIZE.x as u32, 4 * balloons::SIZE.y as u32, 4.0).unwrap();
    let mut b = balloons::Balloons::default();
    b.open = |_| _ = OPENED.fetch_add(1, Ordering::SeqCst);
    b.setup(&mut h.ctx);
    let m = |id: &str, app: &str, title: &str, text: &str| balloons::Message { id: id.into(), app: app.into(), title: title.into(), text: text.into(), to: 0 };
    let run = |h: &mut Headless, b: &mut balloons::Balloons, s: f64| (0..(s / 0.05).round() as u32).for_each(|_| h.step(b, 0.05, &[]));
    let click = |h: &mut Headless, b: &mut balloons::Balloons, x: f32, y: f32| {
        for e in [Event::PointerMoved(vec2(x, y)), Event::PointerDown, Event::PointerUp] {
            h.step(b, 0.02, &[e]);
        }
        h.step(b, 0.02, &[]);
    };
    b.add(f64::NAN, m("com.squirrel.Discord.Discord", "Discord", "Comrade Stalin", "Can someone please explain to me who this Kilroy guy I keep seeing around is?"));
    std::thread::sleep(Duration::from_millis(600));
    h.step(&mut b, 0.05, &[]);
    run(&mut h, &mut b, 0.1);
    save(&h, "balloon0.rgba");
    run(&mut h, &mut b, 1.0);
    save(&h, "balloon1.rgba");
    b.add(f64::NAN, m("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", "Settings", "Updates are ready", "Restart to finish them"));
    b.add(f64::NAN, m("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "Outlook", "Someone With A Very Long Name Indeed", "Short"));
    std::thread::sleep(Duration::from_millis(600));
    run(&mut h, &mut b, 1.0);
    assert_eq!(b.shown(), 3);
    // The arrow of the one in the middle.
    let y = balloons::SIZE.y - 69.0;
    click(&mut h, &mut b, 255.0, y - 68.0 + 9.0);
    h.step(&mut b, 0.05, &[Event::PointerMoved(vec2(200.0, y - 68.0 + 28.0))]);
    run(&mut h, &mut b, 0.3);
    save(&h, "balloon2.rgba");
    // They wait for the mouse.
    run(&mut h, &mut b, 8.0);
    assert_eq!(b.shown(), 3);
    // "No more balloons", and only those of that program go.
    click(&mut h, &mut b, 200.0, y - 68.0 + 16.0 + 1.0 + 23.0 + 23.0 + 1.0 + 11.0);
    run(&mut h, &mut b, 0.5);
    assert_eq!((b.shown(), pins::load().unwrap().quiet().count()), (2, 1));
    // The cross, and then the balloon itself.
    click(&mut h, &mut b, 270.0, y + 9.0);
    run(&mut h, &mut b, 0.6);
    assert_eq!((b.shown(), OPENED.load(Ordering::SeqCst)), (1, 0));
    click(&mut h, &mut b, 100.0, y + 35.0);
    run(&mut h, &mut b, 0.6);
    assert_eq!((b.shown(), OPENED.load(Ordering::SeqCst)), (0, 1));
    // A fourth one pushes the first out, and all go when their time is over.
    h.step(&mut b, 0.05, &[Event::PointerLeft]);
    for n in 0..4 {
        b.add(f64::NAN, m("x", "X", &format!("{n}"), "Text"));
    }
    run(&mut h, &mut b, 1.0);
    assert_eq!(b.shown(), 3);
    run(&mut h, &mut b, 6.5);
    assert_eq!(b.shown(), 0);
}

/// Draws the slab of friends alone. `assets/fluxer-icon.png` is this picture without its shadow, a third as large.
#[test]
#[ignore = "needs a graphics card"]
fn shot_fluxer_icon() {
    struct Slab(cube::Cube);
    impl App for Slab {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            region(ctx, "slab", ctx.screen, |ui| self.0.draw(ui, vec2(-26.0, -5.0)));
        }
    }
    let mut h = Headless::new(288, 288, 2.0).unwrap();
    h.ctx.clear_color = Color::TRANSPARENT;
    let all = picture::from_png(fluxer::SLABS).unwrap();
    let parts = picture::Picture { width: 256, height: 128, rgba: all.rgba[..256 * 128 * 4].to_vec() };
    let mut slab = Slab(cube::Cube::with(&h.ctx, &parts, 2.0));
    slab.0.still = true;
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(30));
        h.step(&mut slab, 0.02, &[]);
    }
    save(&h, "icon.rgba");
}

/// my Fluxer with a pretend server: signing in, communities, messages in both directions, reactions, friends, a broken connection, and
/// signing out.
#[test]
#[ignore = "needs a graphics card"]
fn fluxer_can_be_used() {
    use fluxer::pretend::{Pretend, who};
    use fluxer::{At, Fluxer, SIZE, Stage, link, state::Mood};
    use rust_glass::input::{Event, Key};
    let server = Pretend::start();
    let club = 100 + (1 << 22);
    let mut h = Headless::new((SIZE.x * 1.5) as u32, (SIZE.y * 1.5) as u32, 1.5).unwrap();
    let mut d = Fluxer::default();
    assert!(!link::has_key());
    d.setup(&mut h.ctx);
    // It is found with the other programs, and has an icon although Windows doesn't know it.
    let id = &apps::ids(&["my Fluxer".into()])[0].1;
    assert!(apps::own_icon(id).is_some() && apps::programs().iter().any(|p| p.app.id == *id));
    // So are the web and MSN.
    let all = apps::programs();
    assert!(apps::OWN.iter().all(|o| apps::own_icon(o.1).is_some() && all.iter().any(|p| p.app.id == o.1)));
    assert!(picture::from_path(format!("shell:AppsFolder\\{id}").as_ref(), 48, windows::Win32::UI::Shell::SIIGBF_ICONONLY).is_some());
    let run = |h: &mut Headless, d: &mut Fluxer, s: f64| (0..(s / 0.05).round() as u32).for_each(|_| h.step(d, 0.05, &[]));
    // The threads need real time.
    let wait = |h: &mut Headless, d: &mut Fluxer, what: &str, done: &dyn Fn(&Fluxer) -> bool| {
        let since = Instant::now();
        while !done(d) {
            assert!(since.elapsed() < Duration::from_secs(12), "waited for: {what}");
            std::thread::sleep(Duration::from_millis(10));
            h.step(d, 0.01, &[]);
        }
    };
    let click = |h: &mut Headless, d: &mut Fluxer, name: &str| {
        let at = h.ctx.access_nodes().iter().find(|n| n.label == name).unwrap_or_else(|| panic!("no {name}")).rect.center();
        for e in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
            h.step(d, 0.02, &[e]);
        }
        run(h, d, 0.6);
    };
    let write = |h: &mut Headless, d: &mut Fluxer, text: &str| {
        h.step(d, 0.02, &[Event::Text(text.into())]);
        h.step(d, 0.02, &[Event::Key(Key::Enter)]);
    };
    h.ctx.set_accessibility(true);
    // Until the shader of the slabs is made, no time goes by.
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(20));
        h.step(&mut d, 0.0, &[]);
    }
    run(&mut h, &mut d, 2.0);
    save(&h, "fluxer0.rgba");
    // Nothing is asked before the user wants it.
    assert!(server.0.lock().unwrap().asked.is_empty());
    click(&mut h, &mut d, "Get a Code");
    wait(&mut h, &mut d, "the code", &|d| matches!(&d.stage, Stage::Code(c, page, _) if c == "K7QM2XR9TW4B" && page == "https://pretend.example/login?handoff=1"));
    h.step(&mut d, 0.02, &[]);
    save(&h, "fluxer1.rgba");
    server.0.lock().unwrap().allowed = true;
    wait(&mut h, &mut d, "being signed in", &|d| d.stage == Stage::In);
    assert!(link::has_key());
    run(&mut h, &mut d, 2.0);
    std::thread::sleep(Duration::from_millis(400));
    run(&mut h, &mut d, 2.0);
    save(&h, "fluxer2.rgba");
    assert_eq!((d.state.guilds.len(), d.state.moods[&who(1)].0), (4, Mood::On));
    click(&mut h, &mut d, "Accept");
    // A community opens with its first channel, the messages and the members.
    click(&mut h, &mut d, "Longhorn Club");
    assert_eq!(d.at, At::In(club, 200));
    wait(&mut h, &mut d, "messages", &|d| d.state.talks.get(&200).is_some_and(|t| t.messages.len() == 50) && d.state.members.1.len() == 10);
    run(&mut h, &mut d, 1.0);
    std::thread::sleep(Duration::from_millis(500));
    run(&mut h, &mut d, 1.0);
    save(&h, "fluxer3.rgba");
    assert_eq!(d.state.name(club, who(4)), "Theo the Great");
    // Typing goes into the field at once, and what is sent comes once, although it comes twice.
    write(&mut h, &mut d, "Hello there");
    wait(&mut h, &mut d, "the own message", &|d| d.state.talks[&200].messages.iter().any(|m| m.text == "Hello there"));
    std::thread::sleep(Duration::from_millis(300));
    run(&mut h, &mut d, 0.5);
    assert_eq!((d.state.talks[&200].messages.len(), &d.text[..]), (51, ""));
    assert_eq!(server.count("POST", "/channels/200/typing"), 1);
    // The reply names the last message of someone else.
    server.write(9500, 200, 2, "Nice!");
    wait(&mut h, &mut d, "an answer", &|d| d.state.talks[&200].messages.len() == 52);
    click(&mut h, &mut d, "Reply");
    save(&h, "fluxer4.rgba");
    write(&mut h, &mut d, "yes");
    wait(&mut h, &mut d, "the reply", &|d| d.state.talks[&200].messages.len() == 53);
    {
        let s = server.0.lock().unwrap();
        let sent: Vec<_> = s.asked.iter().filter(|a| a.0 == "POST" && a.1.ends_with("/channels/200/messages")).collect();
        assert_eq!((sent.len(), &sent[1].3["message_reference"]["message_id"]), (2, &serde_json::json!("9500")));
        assert!(sent[0].3["nonce"].as_str().unwrap().len() <= 32 && sent[0].3["nonce"] != sent[1].3["nonce"]);
    }
    // What was read is told, and only what was new.
    wait(&mut h, &mut d, "being read", &|_| server.count("POST", "/messages/9500/ack") == 1);
    // A refused message comes back into the field.
    server.0.lock().unwrap().no = Some((403, serde_json::json!({"code": "MISSING_PERMISSIONS", "message": "You can\u{2019}t write here."})));
    write(&mut h, &mut d, "not allowed");
    wait(&mut h, &mut d, "the refused text", &|d| d.text == "not allowed");
    save(&h, "fluxer5.rgba");
    h.step(&mut d, 0.02, &[Event::Key(Key::End)]);
    (0..11).for_each(|_| h.step(&mut d, 0.02, &[Event::Key(Key::Backspace)]));
    assert_eq!(d.text, "");
    // Older messages come when the user scrolls up, and what was seen stays there.
    let at = vec2(SIZE.x * 0.55, SIZE.y * 0.5);
    h.step(&mut d, 0.02, &[Event::PointerMoved(at)]);
    for _ in 0..60 {
        h.step(&mut d, 0.03, &[Event::Scroll(vec2(0.0, 120.0))]);
    }
    wait(&mut h, &mut d, "older messages", &|d| d.state.talks[&200].messages.len() == 55);
    run(&mut h, &mut d, 0.5);
    save(&h, "fluxer6.rgba");
    assert!(!d.state.talks[&200].more && server.count("GET", "before=5000") == 1);
    // Something that calls the user elsewhere is counted, and a private message too.
    server.write(9600, 201, 1, &format!("<@{}> look", who(0)));
    server.write(9601, 300, 1, "Saturday?");
    wait(&mut h, &mut d, "calls", &|d| d.state.calls(201) == 1 && d.state.calls(300) == 1);
    click(&mut h, &mut d, "screenshots");
    wait(&mut h, &mut d, "being read", &|_| server.count("POST", "/channels/201/messages/9600/ack") == 1);
    // A broken connection goes on where it ended, and with another key it is over.
    let before = server.0.lock().unwrap().said.len();
    server.cut(None);
    wait(&mut h, &mut d, "going on", &|_| server.0.lock().unwrap().said[before..].iter().any(|v| v["op"] == 6));
    server.write(9700, 201, 3, "Still here?");
    wait(&mut h, &mut d, "a message after that", &|d| d.state.talks[&201].messages.iter().any(|m| m.id == 9700));
    click(&mut h, &mut d, "Home and friends");
    click(&mut h, &mut d, "Marco");
    wait(&mut h, &mut d, "a new private channel", &|d| d.at == At::In(0, 302));
    click(&mut h, &mut d, "Back");
    assert_eq!(d.at, At::Home);
    click(&mut h, &mut d, "Forward");
    save(&h, "fluxer7.rgba");
    click(&mut h, &mut d, "Friday Game Night");
    save(&h, "fluxer8.rgba");
    // Pictures come without the key, everything else with it.
    assert_eq!((server.count("GET", "/icons/"), server.count("PUT", &format!("/relationships/{}", who(5)))), (1, 1));
    click(&mut h, &mut d, "Sign Out");
    assert!(d.stage == Stage::In);
    click(&mut h, &mut d, "Really sign out?");
    wait(&mut h, &mut d, "being signed out", &|d| d.stage == Stage::Out(String::new()));
    assert!(!link::has_key() && d.state.guilds.is_empty() && d.at == At::Home && server.count("POST", "/auth/logout") == 1);
    // A key that is not valid any more is forgotten, and not tried again.
    click(&mut h, &mut d, "Get a Code");
    wait(&mut h, &mut d, "being signed in again", &|d| d.stage == Stage::In);
    server.0.lock().unwrap().refuse = true;
    server.cut(Some(4000));
    wait(&mut h, &mut d, "being signed out", &|d| matches!(&d.stage, Stage::Out(why) if why.contains("signed out")));
    assert!(!link::has_key());
    // The page fits into a small window.
    let mut h = Headless::new(720, 480, 1.0).unwrap();
    let mut d = Fluxer::default();
    d.setup(&mut h.ctx);
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(20));
        h.step(&mut d, 0.0, &[]);
    }
    run(&mut h, &mut d, 3.0);
    save(&h, "fluxer9.rgba");
}

#[test]
fn knows_invites_from_names() {
    let one = |t: &str| fluxer::wanted(t);
    assert_eq!(one(" Ann Lee#0042 "), Some(("Ann Lee".into(), Some("0042".into()))));
    for invite in ["aB3-x", "https://a.example/invite/aB3-x", "https://a.example/invite/aB3-x/", "a.example/aB3-x?from=1"] {
        let got = one(invite);
        assert_eq!(got, Some(("aB3-x".into(), None)), "{invite}");
    }
    assert!(one("").is_none() && one("two words").is_none() && one("x/../y z").is_none() && one("a/..").is_none());
}

/// The rest of my Fluxer: calling, formatting, changing and deleting messages, files, invites, friends, and balloons without the window.
#[test]
#[ignore = "needs a graphics card"]
fn fluxer_has_threads() {
    use fluxer::pretend::Pretend;
    use fluxer::{At, Fluxer, SIZE, Stage};
    use rust_glass::input::{Event, Key};
    use serde_json::json;
    let _demo = Demo::new("fluxer threads");
    let server = Pretend::start();
    server.0.lock().unwrap().allowed = true;
    let mut h = Headless::new((SIZE.x * 1.5) as u32, (SIZE.y * 1.5) as u32, 1.5).unwrap();
    let mut d = Fluxer::default();
    h.ctx.set_accessibility(true);
    d.setup(&mut h.ctx);
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(20));
        h.step(&mut d, 0.0, &[]);
    }
    let run = |h: &mut Headless, d: &mut Fluxer, s: f64| (0..(s / 0.05).round() as u32).for_each(|_| h.step(d, 0.05, &[]));
    let wait = |h: &mut Headless, d: &mut Fluxer, what: &str, done: &dyn Fn(&Fluxer) -> bool| {
        let since = Instant::now();
        while !done(d) {
            if since.elapsed() > Duration::from_secs(12) {
                save(h, "fluxer-stuck.rgba");
                panic!("waited for: {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
            h.step(d, 0.01, &[]);
        }
    };
    let find = |h: &Headless, name: &str| h.ctx.access_nodes().iter().rfind(|n| n.label == name).map(|n| n.rect.center());
    let click = |h: &mut Headless, d: &mut Fluxer, name: &str| {
        let at = find(h, name).unwrap_or_else(|| panic!("no {name}"));
        for e in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
            h.step(d, 0.02, &[e]);
        }
        run(h, d, 0.3);
    };
    let write = |h: &mut Headless, d: &mut Fluxer, text: &str| h.step(d, 0.02, &[Event::Text(text.into())]);
    let key = |h: &mut Headless, d: &mut Fluxer, k: Key| {
        h.step(d, 0.02, &[Event::Key(k)]);
        run(h, d, 0.1);
    };
    let last = |server: &Pretend, how: &str| server.0.lock().unwrap().asked.iter().rfind(|a| a.0 == how && !a.1.ends_with("/ack") && !a.1.ends_with("/typing")).cloned().unwrap();
    click(&mut h, &mut d, "Get a Code");
    wait(&mut h, &mut d, "being signed in", &|d| d.stage == Stage::In);
    run(&mut h, &mut d, 1.0);
    click(&mut h, &mut d, "Longhorn Club");
    wait(&mut h, &mut d, "messages", &|d| d.state.talks.get(&200).is_some_and(|t| t.messages.len() == 50) && d.state.members.1.len() == 10);
    // A thread is under its channel when the user is in it, and says when something is new.
    server.write(2160, 2150, 1, "Sea, I think.");
    wait(&mut h, &mut d, "the message in the thread", &|d| d.state.channel(2150).is_some_and(|t| d.state.is_new(t)));
    run(&mut h, &mut d, 0.2);
    save(&h, "threads1.rgba");
    click(&mut h, &mut d, "Which wallpaper?");
    wait(&mut h, &mut d, "the thread", &|d| d.state.talks.get(&2150).is_some_and(|t| !t.messages.is_empty()));
    run(&mut h, &mut d, 0.5);
    assert!(!d.state.is_new(d.state.channel(2150).unwrap()) && d.state.members.1.len() == 10);
    save(&h, "threads2.rgba");
    click(&mut h, &mut d, "Leave Thread");
    wait(&mut h, &mut d, "having left", &|d| !d.state.channel(2150).unwrap().joined);
    // One that began with a message opens there, and shows that message first.
    click(&mut h, &mut d, "general");
    run(&mut h, &mut d, 0.3);
    h.step(&mut d, 0.02, &[Event::PointerMoved(vec2(SIZE.x * 0.5, SIZE.y * 0.6))]);
    for _ in 0..30 {
        if find(&h, "Spiral books").is_some_and(|at| at.y > 220.0) {
            break;
        }
        h.step(&mut d, 0.05, &[Event::Scroll(vec2(0.0, 40.0))]);
        run(&mut h, &mut d, 0.3);
    }
    save(&h, "threads9.rgba");
    click(&mut h, &mut d, "Spiral books");
    wait(&mut h, &mut d, "the other thread", &|d| d.state.talks.get(&5101).is_some_and(|t| t.messages.len() == 2));
    let first = &d.state.talks[&5101].messages[0];
    assert!(first.begins && first.raw.is_none() && first.text.starts_with("Yes, the albums"));
    run(&mut h, &mut d, 0.3);
    save(&h, "threads3.rgba");
    click(&mut h, &mut d, "Join Thread");
    wait(&mut h, &mut d, "being in it", &|d| d.state.channel(5101).unwrap().joined);
    // The threads of a channel, and a new one with a first message.
    click(&mut h, &mut d, "general");
    click(&mut h, &mut d, "Show Threads");
    run(&mut h, &mut d, 0.5);
    save(&h, "threads4.rgba");
    click(&mut h, &mut d, "New Thread");
    write(&mut h, &mut d, "Sounds");
    key(&mut h, &mut d, Key::Enter);
    write(&mut h, &mut d, "Which one at the start?");
    key(&mut h, &mut d, Key::Enter);
    wait(&mut h, &mut d, "the new thread", &|d| matches!(d.at, At::In(_, 9001..)) && server.count("POST", "/channels/9001/messages") == 1);
    assert_eq!(last(&server, "POST").3["content"], "Which one at the start?");
    let begun = |server: &Pretend| server.0.lock().unwrap().asked.iter().rfind(|a| a.0 == "POST" && a.1.ends_with("/threads")).cloned().unwrap();
    assert_eq!((begun(&server).1, begun(&server).3), ("/api/v1/channels/200/threads".into(), json!({"name": "Sounds", "type": 11})));
    // One about a message.
    click(&mut h, &mut d, "general");
    run(&mut h, &mut d, 0.3);
    for y in (150..(SIZE.y as i32 - 80)).step_by(12) {
        h.step(&mut d, 0.02, &[Event::PointerMoved(vec2(SIZE.x * 0.5, y as f32))]);
        h.step(&mut d, 0.02, &[]);
        if find(&h, "Thread").is_some() {
            break;
        }
    }
    save(&h, "threads5.rgba");
    click(&mut h, &mut d, "Thread");
    assert!(!d.title.is_empty());
    click(&mut h, &mut d, "Post");
    wait(&mut h, &mut d, "the thread about a message", &|d| !matches!(d.at, At::In(_, 200)));
    assert!(begun(&server).1.starts_with("/api/v1/channels/200/messages/"));

    // The forum: the pinned post first, and more of them further down.
    click(&mut h, &mut d, "ideas");
    wait(&mut h, &mut d, "the posts", &|d| d.state.guilds[0].threads(205).len() == 25);
    run(&mut h, &mut d, 0.5);
    assert_eq!(d.state.guilds[0].threads(205)[0].id, 2057);
    assert_eq!(last(&server, "POST").3["read_states"][0]["channel_id"], "205");
    save(&h, "threads6.rgba");
    h.step(&mut d, 0.02, &[Event::PointerMoved(vec2(SIZE.x * 0.5, SIZE.y * 0.6))]);
    for _ in 0..40 {
        h.step(&mut d, 0.05, &[Event::Scroll(vec2(0.0, -120.0))]);
    }
    wait(&mut h, &mut d, "the older posts", &|d| d.state.guilds[0].threads(205).len() == 30);
    click(&mut h, &mut d, "Bug");
    run(&mut h, &mut d, 0.5);
    assert!(find(&h, "The sidebar forgets its order").is_some() && find(&h, "A clock tile with two time zones").is_none());
    click(&mut h, &mut d, "\u{2713} Bug");
    run(&mut h, &mut d, 0.5);
    click(&mut h, &mut d, "A clock tile with two time zones");
    wait(&mut h, &mut d, "the post", &|d| d.state.talks.get(&2059).is_some_and(|t| t.messages.len() == 2));
    run(&mut h, &mut d, 0.3);
    save(&h, "threads7.rgba");
    // A new post needs a name, a message and a label. What was refused stays.
    click(&mut h, &mut d, "ideas");
    click(&mut h, &mut d, "New Post");
    write(&mut h, &mut d, "Bigger clock");
    key(&mut h, &mut d, Key::Enter);
    write(&mut h, &mut d, "Please!");
    let before = server.count("POST", "/channels/205/threads");
    key(&mut h, &mut d, Key::Enter);
    run(&mut h, &mut d, 0.3);
    assert!(find(&h, "\u{1F3A8} Look").is_some() && find(&h, "Planned").is_none());
    assert_eq!(server.count("POST", "/channels/205/threads"), before);
    click(&mut h, &mut d, "\u{1F3A8} Look");
    save(&h, "threads8.rgba");
    server.0.lock().unwrap().no = Some((400, json!({"code": "MAX_ACTIVE_THREADS", "message": "Too many threads."})));
    click(&mut h, &mut d, "Post");
    wait(&mut h, &mut d, "the refusal", &|d| !d.begins);
    assert_eq!((&d.title[..], &d.text[..]), ("Bigger clock", "Please!"));
    click(&mut h, &mut d, "Post");
    wait(&mut h, &mut d, "the new post", &|d| matches!(d.at, At::In(_, 9000..)) && d.text.is_empty());
    assert_eq!(begun(&server).3, json!({"name": "Bigger clock", "applied_tags": ["31"], "message": {"content": "Please!"}}));
}

#[test]
#[ignore = "needs a graphics card"]
fn fluxer_does_the_rest() {
    use fluxer::pretend::{Pretend, who};
    use fluxer::{At, Fluxer, SIZE, Stage, ring, state::ASKED};
    use rust_glass::input::{Event, Key};
    use serde_json::json;
    let demo = Demo::new("fluxer files");
    let server = Pretend::start();
    server.0.lock().unwrap().allowed = true;
    let mut h = Headless::new((SIZE.x * 1.5) as u32, (SIZE.y * 1.5) as u32, 1.5).unwrap();
    let mut d = Fluxer::default();
    h.ctx.set_accessibility(true);
    d.setup(&mut h.ctx);
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(20));
        h.step(&mut d, 0.0, &[]);
    }
    let run = |h: &mut Headless, d: &mut Fluxer, s: f64| (0..(s / 0.05).round() as u32).for_each(|_| h.step(d, 0.05, &[]));
    let wait = |h: &mut Headless, d: &mut Fluxer, what: &str, done: &dyn Fn(&Fluxer) -> bool| {
        let since = Instant::now();
        while !done(d) {
            if since.elapsed() > Duration::from_secs(12) {
                save(h, "fluxer-stuck.rgba");
                panic!("waited for: {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
            h.step(d, 0.01, &[]);
        }
    };
    let find = |h: &Headless, name: &str| h.ctx.access_nodes().iter().rfind(|n| n.label == name).map(|n| n.rect.center());
    let click = |h: &mut Headless, d: &mut Fluxer, name: &str| {
        let at = find(h, name).unwrap_or_else(|| panic!("no {name}"));
        for e in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
            h.step(d, 0.02, &[e]);
        }
        run(h, d, 0.3);
    };
    let write = |h: &mut Headless, d: &mut Fluxer, text: &str| h.step(d, 0.02, &[Event::Text(text.into())]);
    let key = |h: &mut Headless, d: &mut Fluxer, k: Key| {
        h.step(d, 0.02, &[Event::Key(k)]);
        run(h, d, 0.1);
    };
    let last = |server: &Pretend, how: &str| server.0.lock().unwrap().asked.iter().rfind(|a| a.0 == how && !a.1.ends_with("/ack") && !a.1.ends_with("/typing")).cloned().unwrap();
    click(&mut h, &mut d, "Get a Code");
    wait(&mut h, &mut d, "being signed in", &|d| d.stage == Stage::In);
    run(&mut h, &mut d, 1.0);
    click(&mut h, &mut d, "Longhorn Club");
    wait(&mut h, &mut d, "messages", &|d| d.state.talks.get(&200).is_some_and(|t| t.messages.len() == 50) && d.state.members.1.len() == 10);
    // A name is offered after the @, and Fluxer gets the number.
    write(&mut h, &mut d, "hi @theo");
    run(&mut h, &mut d, 0.2);
    save(&h, "fluxer10.rgba");
    click(&mut h, &mut d, "Theo the Great");
    run(&mut h, &mut d, 0.2);
    assert_eq!(d.text, "hi @Theo the Great ");
    write(&mut h, &mut d, "**look**");
    key(&mut h, &mut d, Key::Enter);
    wait(&mut h, &mut d, "the own message", &|d| d.state.talks[&200].messages.len() == 51);
    assert_eq!(last(&server, "POST").3["content"], format!("hi <@{}> **look**", who(4)));
    server.write(9500, 200, 2, "# News\nA **bold** word, *slanted*, __under__, ~~gone~~, `code` and a [link](https://example.com/x).\n> A quote that is long enough to go on in the next line, so that its bar beside it has to be as high as both of the lines are\n- one\n- two ||the end of the film||\n```rust\nfn main() {}\n```");
    wait(&mut h, &mut d, "the formatted message", &|d| d.state.talks[&200].messages.len() == 52);
    run(&mut h, &mut d, 0.5);
    save(&h, "fluxer11.rgba");
    click(&mut h, &mut d, "Hidden. Click to show it");
    assert!(find(&h, "Hidden. Click to show it").is_none());
    // The key up changes the last own message, and Escape doesn't.
    click(&mut h, &mut d, "New Message");
    key(&mut h, &mut d, Key::Up);
    assert_eq!(d.text, format!("hi <@{}> **look**", who(4)));
    key(&mut h, &mut d, Key::Escape);
    run(&mut h, &mut d, 0.2);
    assert_eq!((&d.text[..], server.count("PATCH", "")), ("", 0));
    key(&mut h, &mut d, Key::Up);
    write(&mut h, &mut d, " again");
    run(&mut h, &mut d, 0.2);
    save(&h, "fluxer12.rgba");
    key(&mut h, &mut d, Key::Enter);
    wait(&mut h, &mut d, "the change", &|d| d.state.talks[&200].messages.iter().any(|m| m.edited && m.text == "hi @Theo the Great **look** again"));
    assert_eq!((last(&server, "PATCH").1, d.state.talks[&200].messages.len()), ("/api/v1/channels/200/messages/9001".into(), 52));
    // Deleting takes two clicks.
    let middle = SIZE.x * 0.5;
    for y in (150..(SIZE.y as i32 - 80)).step_by(12) {
        h.step(&mut d, 0.02, &[Event::PointerMoved(vec2(middle, y as f32))]);
        h.step(&mut d, 0.02, &[]);
        if find(&h, "Delete").is_some() {
            break;
        }
    }
    save(&h, "fluxer13.rgba");
    let own = |d: &Fluxer| d.state.talks[&200].messages.iter().filter(|m| m.who == who(0)).count();
    let before = own(&d);
    click(&mut h, &mut d, "Delete");
    assert_eq!(server.count("DELETE", "/messages/"), 0);
    click(&mut h, &mut d, "Really?");
    wait(&mut h, &mut d, "being deleted", &|d| own(d) == before - 1);
    assert_eq!(server.count("DELETE", "/messages/"), 1);
    // Files go along, but no folders, and what was refused comes back.
    let file = demo.0.join("note one.txt");
    std::fs::write(&file, "what is in it").unwrap();
    d.file_dropped(&mut h.ctx, &file);
    d.file_dropped(&mut h.ctx, &demo.0);
    run(&mut h, &mut d, 0.2);
    assert_eq!(d.files, [file.clone()]);
    save(&h, "fluxer14.rgba");
    server.0.lock().unwrap().no = Some((400, json!({"code": "FILE_SIZE_TOO_LARGE", "message": "Too large."})));
    click(&mut h, &mut d, "Send");
    wait(&mut h, &mut d, "the refused file", &|d| d.files.len() == 1);
    click(&mut h, &mut d, "Send");
    wait(&mut h, &mut d, "being sent", &|_| server.0.lock().unwrap().asked.iter().filter(|a| a.0 == "POST" && a.1.ends_with("/channels/200/messages")).count() == 3);
    let sent = last(&server, "POST").3;
    assert_eq!(sent["attachments"], json!([{"id": 0, "filename": "note one.txt"}]));
    assert!(sent["form"].as_str().unwrap().contains("name=\"files[0]\"; filename=\"note one.txt\"\r\nContent-Type: text/plain\r\n\r\nwhat is in it\r\n--"));
    assert!(d.files.is_empty());
    // An invite is shown before it is accepted, and a friend is asked by name and number.
    run(&mut h, &mut d, 1.0);
    click(&mut h, &mut d, "Join\u{2026}");
    write(&mut h, &mut d, "Quinn#0042");
    key(&mut h, &mut d, Key::Enter);
    wait(&mut h, &mut d, "being asked", &|d| d.state.ties.get(&555) == Some(&ASKED));
    assert_eq!(last(&server, "POST").3, json!({"username": "Quinn", "discriminator": "0042"}));
    click(&mut h, &mut d, "Join\u{2026}");
    write(&mut h, &mut d, "https://pretend.example/invite/aB3dEf7h");
    key(&mut h, &mut d, Key::Enter);
    let since = Instant::now();
    while find(&h, "Join").is_none() {
        assert!(since.elapsed() < Duration::from_secs(5), "no invite");
        std::thread::sleep(Duration::from_millis(10));
        h.step(&mut d, 0.01, &[]);
    }
    run(&mut h, &mut d, 1.0);
    save(&h, "fluxer15.rgba");
    assert_eq!(server.count("POST", "/invites/"), 0);
    click(&mut h, &mut d, "Join");
    wait(&mut h, &mut d, "the new community", &|d| d.at == At::In(777, 240));

    // Without the window: only what calls the user makes a balloon.
    let me = d.state.name(0, who(0));
    drop(d);
    std::thread::sleep(Duration::from_millis(300));
    let (to, heard) = std::sync::mpsc::channel();
    static ENDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let follows = std::thread::spawn(move || ring::follow(&|m| _ = to.send(m), || true, || ENDS.load(std::sync::atomic::Ordering::SeqCst), Duration::from_millis(100)));
    std::thread::sleep(Duration::from_millis(1500));
    server.write(9800, 201, 1, "nothing for the user");
    server.write(9801, 201, 0, "from the user");
    server.write(9802, 300, 6, "from someone who is blocked");
    server.write(9803, 201, 1, &format!("<@{}> **come** and see", who(0)));
    server.write(9804, 300, 1, "Saturday?");
    let next = || heard.recv_timeout(Duration::from_secs(5)).map(|m: balloons::Message| (m.title, m.text, m.to)).unwrap();
    let first = next();
    assert!(first.0.ends_with(" (#screenshots)") && first.1 == format!("@{me} come and see") && first.2 == 201, "{first:?}");
    let second = next();
    assert_eq!((&second.1[..], second.2), ("Saturday?", 300));
    // Channels that were made quiet stay so.
    server.event("USER_GUILD_SETTINGS_UPDATE", json!({"guild_id": null, "version": 2, "channel_overrides": {"300": {"muted": true, "mute_config": {"end_time": null}}}}));
    server.write(9805, 300, 1, "not heard");
    assert!(heard.recv_timeout(Duration::from_millis(700)).is_err());
    ENDS.store(true, std::sync::atomic::Ordering::SeqCst);
    follows.join().unwrap();
    // It never asks the user to sign in.
    post::forget_secret("Fluxer");
    let before = server.count("POST", "/auth/handoff");
    ring::follow(&|_| (), || true, || false, Duration::from_millis(100));
    assert_eq!(server.count("POST", "/auth/handoff"), before);
}

#[test]
fn hides_tiles_and_trusts_only_web_addresses() {
    let mut p = Pins::parse("news = file:///C:/Windows/notepad.exe
hide = news
");
    assert!(p.hides("News") && !p.hides("Clock") && p.feed().starts_with("https://"));
    p.toggle_tile("News");
    p.toggle_tile("Clock");
    assert_eq!(p.write(), "news = file:///C:/Windows/notepad.exe
hide = Clock
");
    assert_eq!(Pins::parse("news = https://a.example/rss").feed(), "https://a.example/rss");
}

#[test]
fn photos_skip_broken_files() {
    let list: Vec<PathBuf> = ["a", "broken", "c"].map(Into::into).into();
    let read = |p: &std::path::Path| (p != std::path::Path::new("broken")).then_some(());
    assert_eq!(photos::next(&list, None, read), Some((0, ())));
    assert_eq!(photos::next(&list, Some(0), read), Some((2, ())));
    assert_eq!(photos::next(&list, Some(2), read), Some((0, ())));
    assert_eq!(photos::next(&list, None, |_| None::<()>), None);
    assert_eq!(photos::next(&[], None, read), None);
}

/// Keeps a picture of a piece that was drawn without a window: `SHOTS=<folder> cargo test shot_ -- --ignored`.
fn save(h: &Headless, name: &str) {
    let out = PathBuf::from(std::env::var_os("SHOTS").expect("a folder in SHOTS"));
    std::fs::write(out.join(name), h.pixels()).unwrap();
}

#[test]
#[ignore = "needs a graphics card and shows the open windows"]
fn shot_bar() {
    // SAFETY: a plain call, for reading the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let mut h = Headless::new(3840, 44, 2.0).unwrap();
    let mut b = bar::Bar::default();
    look::setup(&mut h.ctx);
    // Not `setup`, which would take the desktop.
    b.load_art(&mut h.ctx);
    b.windows = windows_list::list();
    windows_list::name_programs(&mut b.windows);
    b.front = b.windows.first().map_or(0, |w| w.handle);
    for w in &b.windows {
        b.icons.insert(w.handle, windows_list::icon(w.handle).map(|p| p.upload(&mut h.ctx)));
    }
    (0..30).for_each(|_| h.step(&mut b, 1.0 / 60.0, &[]));
    save(&h, "bar.rgba");
    // Start under the mouse, and while it is open.
    (0..30).for_each(|_| h.step(&mut b, 1.0 / 60.0, &[rust_glass::input::Event::PointerMoved(vec2(40.0, 11.0))]));
    save(&h, "bar-over.rgba");
    b.start_open = true;
    (0..30).for_each(|_| h.step(&mut b, 1.0 / 60.0, &[rust_glass::input::Event::PointerMoved(vec2(900.0, 5.0))]));
    save(&h, "bar-open.rgba");
}

#[test]
#[ignore = "needs a graphics card and shows a photo"]
fn shot_side() {
    // SAFETY: a plain call, for reading the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let mut h = Headless::new(214, 2116, 2.0).unwrap();
    let mut s = side::Side::default();
    s.still = true;
    s.name = "Example Person".into();
    s.setup(&mut h.ctx);
    std::thread::sleep(Duration::from_secs(4));
    s.woken(&mut h.ctx);
    s.song = Some(Song { title: "Artist - A song with a long name".into(), plays: false });
    s.pins = Pins::parse("person = Example Person | a@example.com\nfolder = C:\\Windows\\Example Folder");
    std::thread::sleep(Duration::from_secs(1));
    s.woken(&mut h.ctx);
    std::thread::sleep(Duration::from_secs(1));
    s.woken(&mut h.ctx);
    s.song = Some(Song { title: "Artist - A song with a long name".into(), plays: false });
    s.pins = Pins::parse("person = Example Person | a@example.com\nfolder = C:\\Windows\\Example Folder");
    let mut shot = |s: &mut side::Side, name: &str| {
        (0..90).for_each(|_| h.step(s, 1.0 / 60.0, &[]));
        save(&h, name);
    };
    s.note.clear();
    shot(&mut s, "side.rgba");
    s.pins = Pins::parse(&"person = Person | a@example.com\n".repeat(40));
    s.song = Some(Song { title: "Short".into(), plays: true });
    s.note = "Groceries\nMilk, eggs and a rather long line that wraps\nBread".into();
    shot(&mut s, "side2.rgba");
}

#[test]
#[ignore = "needs a graphics card and lists the installed programs"]
fn shot_start() {
    let mut h = Headless::new(362, 457, 1.0).unwrap();
    let mut s = start::Start::default();
    s.setup(&mut h.ctx);
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(100));
        s.take_found(&mut h.ctx);
        h.step(&mut s, 0.1, &[]);
    }
    // A picture of what could be behind it, if there is one.
    let behind = std::env::var("SHOTS").ok().and_then(|d| std::fs::read(PathBuf::from(d).join("behind.png")).ok());
    s.fresh = s.apps.iter().filter(|a| ["Calculator", "Android Studio"].contains(&a.name.as_str())).map(|a| a.id.clone()).rev().collect();
    s.behind = behind.map(|b| picture::from_png(&b).unwrap().blurred(2).upload(&mut h.ctx));
    h.step(&mut s, 0.1, &[]);
    save(&h, "start.rgba");
    (0..30).for_each(|_| h.step(&mut s, 0.02, &[rust_glass::input::Event::PointerMoved(vec2(80.0, 164.0))]));
    save(&h, "start-hover.rgba");
    for (page, name) in [(start::Page::Programs, "programs.rgba"), (start::Page::ShutDown, "shutdown.rgba"), (start::Page::Drives, "drives.rgba")] {
        s.go(&mut h.ctx, page);
        (0..60).for_each(|_| h.step(&mut s, 1.0 / 60.0, &[]));
        save(&h, name);
    }
    s.go(&mut h.ctx, start::Page::Main);
    h.step(&mut s, 1.0 / 60.0, &[]);
}

#[test]
#[ignore = "needs a graphics card"]
fn start_goes_on_after_escape() {
    use rust_glass::input::{Event, Key};
    let mut h = Headless::new(362, 457, 1.0).unwrap();
    let mut s = start::Start::default();
    s.setup(&mut h.ctx);
    let mut send = |s: &mut start::Start, events: &[Event]| {
        for e in events {
            h.step(s, 1.0 / 60.0, std::slice::from_ref(e));
        }
        (0..10).for_each(|_| h.step(s, 1.0 / 60.0, &[]));
    };
    let click = |x, y| [Event::PointerMoved(vec2(x, y)), Event::PointerDown, Event::PointerUp];
    send(&mut s, &click(230.0, 258.0));
    assert_eq!(s.page, start::Page::Drives);
    send(&mut s, &[Event::Key(Key::Escape)]);
    assert_eq!(s.page, start::Page::Main);
    send(&mut s, &click(230.0, 428.0));
    assert_eq!(s.page, start::Page::Top);
    send(&mut s, &[Event::Key(Key::Escape)]);
    send(&mut s, &click(265.0, 31.0));
    assert_eq!(s.page, start::Page::ShutDown);
    send(&mut s, &[Event::Key(Key::Escape)]);
    send(&mut s, &["n", "o", "t"].map(|c| Event::Text(c.into())));
    assert_eq!((s.page, s.text.as_str()), (start::Page::Programs, "not"));
}

#[test]
#[ignore = "needs a graphics card"]
fn start_sees_a_click_within_one_frame() {
    use rust_glass::input::Event;
    for early in [0, 1, 2] {
        let mut h = Headless::new(362, 457, 1.0).unwrap();
        let mut s = start::Start::default();
        s.setup(&mut h.ctx);
        (0..3).for_each(|_| h.step(&mut s, 1.0 / 60.0, &[]));
        let click = [Event::PointerMoved(vec2(230.0, 258.0)), Event::PointerDown, Event::PointerUp];
        h.step(&mut s, 1.0 / 60.0, &click[..early]);
        h.step(&mut s, 1.0 / 60.0, &click[early..]);
        (0..3).for_each(|_| h.step(&mut s, 1.0 / 60.0, &[]));
        assert_eq!(s.page, start::Page::Drives, "{early} events in the frame before");
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_tiles() {
    // SAFETY: a plain call, for reading the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let mut h = Headless::new(1726, 1554, 2.0).unwrap();
    let mut t = tiles::Tiles::default();
    look::setup(&mut h.ctx);
    t.load_art(&mut h.ctx);
    for (hidden, name) in [("Notes Slides", "tiles.rgba"), ("Contacts Slides Player Online Notes Programs News Clock", "tiles2.rgba")] {
        t.pins = Pins::parse(&hidden.split(' ').map(|t| format!("hide = {t}\n")).collect::<String>());
        (0..30).for_each(|_| h.step(&mut t, 1.0 / 60.0, &[]));
        save(&h, name);
    }
    // The list is longer than the window now, and the wheel stops at its end.
    use rust_glass::input::Event;
    h.step(&mut t, 1.0 / 60.0, &[Event::PointerMoved(vec2(300.0, 400.0)), Event::Scroll(vec2(0.0, -5000.0))]);
    (0..90).for_each(|_| h.step(&mut t, 1.0 / 60.0, &[]));
    assert!(t.scroll[0] > 50.0 && t.scroll[0] < 600.0, "{:?}", t.scroll);
    save(&h, "tiles3.rgba");
}

fn file(name: &str, size: u64, changed: u64) -> shelf::Entry {
    let kind = if size == 0 { shelf::Kind::Folder } else { shelf::Kind::of(name) };
    shelf::Entry { path: PathBuf::from("C:\\x").join(name), name: name.into(), kind, size, changed, taken: changed }
}

/// Noon of June 15, 2026.
const JUNE: u64 = 134_259_984_000_000_000;

#[test]
fn groups_files() {
    use shelf::{By, DAY, Filter, Kind, When, groups};
    let d = shelf::date(JUNE);
    assert_eq!((d.wYear, d.wMonth, d.wDay, d.wHour), (2026, 6, 15, 12));
    let all = [
        file("b10.txt", 10, JUNE),
        file("b2.TXT", 2_000_000, JUNE - DAY),
        file("Zoo", 0, JUNE - 3 * DAY),
        file("a.jpg", 30, JUNE - 10 * DAY),
        file("7.png", 200_000_000, JUNE - 40 * DAY),
        file("noending", 5, JUNE - 500 * DAY),
    ];
    let show = |filter: &Filter, group, sort| -> Vec<(String, Vec<usize>)> {
        groups(&all, filter, group, sort, JUNE).into_iter().map(|g| (g.what, g.files)).collect()
    };
    let any = Filter::default();
    let s = |w: &str| w.to_string();
    // Folders first, and 2 before 10.
    assert_eq!(show(&any, By::None, By::Name), [(s("items"), vec![2, 4, 3, 1, 0, 5])]);
    assert_eq!(show(&any, By::None, By::Size), [(s("items"), vec![2, 4, 1, 3, 0, 5])]);
    assert_eq!(show(&any, By::Kind, By::Date), [(s("folder"), vec![2]), (s("documents"), vec![0, 1]), (s("pictures"), vec![3, 4]), (s("other file"), vec![5])]);
    let dates: Vec<String> = show(&any, By::Date, By::Name).into_iter().map(|g| g.0).collect();
    assert_eq!(dates, ["from today", "from yesterday", "from the last 7 days", "from earlier this month", "from earlier this year", "from 2025"]);
    assert_eq!(show(&any, By::Size, By::Name)[1..], [(s("over 100 MB"), vec![4]), (s("from 1 to 100 MB"), vec![1]), (s("under 1 MB"), vec![3, 0, 5])]);
    assert_eq!(show(&any, By::Name, By::Name)[0], (s("with a number or sign"), vec![4]));
    // Filters.
    let only = |f: Filter| show(&f, By::None, By::Name).into_iter().flat_map(|g| g.1).collect::<Vec<_>>();
    assert_eq!(only(Filter { kind: Some(Kind::Picture), ..Default::default() }), [4, 3]);
    assert_eq!(only(Filter { letters: Some(('A', 'G')), ..Default::default() }), [3, 1, 0]);
    assert_eq!(only(Filter { when: When::Days(2), ..Default::default() }), [1, 0]);
    assert_eq!(only(Filter { when: When::Year(2025), ..Default::default() }), [5]);
    assert_eq!(only(Filter { text: " TXT 2 ".into(), ..Default::default() }), [1]);
    assert_eq!(only(Filter { text: "nothing".into(), ..Default::default() }), Vec::<usize>::new());
}

#[test]
fn finds_files_in_folders() {
    let root = std::env::temp_dir().join(format!("longdays-test-{}", std::process::id()));
    std::fs::create_dir_all(root.join("one\\two")).unwrap();
    std::fs::write(root.join("one\\two\\deep.txt"), "x").unwrap();
    std::fs::write(root.join("top.txt"), "xy").unwrap();
    let names = |mut all: Vec<shelf::Entry>| {
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all.into_iter().map(|e| e.name).collect::<Vec<_>>()
    };
    assert_eq!(names(shelf::read(&root).unwrap()), ["one", "top.txt"]);
    let mut found = Vec::new();
    let filter = shelf::Filter { text: "txt".into(), ..Default::default() };
    shelf::search(vec![root.clone()], |e| filter.fits(e, 0), shelf::MOST, |more| {
        found.extend(more);
        true
    });
    assert_eq!(names(found), ["deep.txt", "top.txt"]);
    assert_eq!(shelf::free_name(&root, "New Folder", ""), "New Folder");
    std::fs::create_dir(root.join("New Folder")).unwrap();
    assert_eq!(shelf::free_name(&root, "New Folder", ""), "New Folder (2)");
    std::fs::remove_dir_all(&root).unwrap();
    assert!(shelf::read(&root).is_err());
}

#[test]
fn names_sizes_and_steps() {
    assert_eq!([0, 999, 1000, 20_000, 1_500_000, 3_000_000_000].map(shelf::size), ["0 bytes", "999 bytes", "1.0 KB", "20 KB", "1.4 MB", "2.8 GB"]);
    assert_eq!(shelf::steps(std::path::Path::new("C:\\a\\b")), ["C:\\", "C:\\a", "C:\\a\\b"].map(PathBuf::from));
    assert!(shelf::allowed("a b.txt") && ["", " ", "..", "a/b", "a:b", "a\n"].iter().all(|n| !shelf::allowed(n)));
    let f = shelf::Filter { kind: Some(shelf::Kind::Picture), when: shelf::When::Year(2024), text: "cat".into(), ..Default::default() };
    assert_eq!(f.title(), "pictures of 2024 with \u{201c}cat\u{201d}");
}

#[test]
fn pictures_by_day() {
    use shelf::{By, DAY, Filter, When, day, days, later};
    assert_eq!(shelf::long(day(2026, 5, 1)), "May 1, 2026 Friday");
    assert_eq!((later((2026, 1), -1), later((2026, 12), 1), later((2024, 5), 13)), ((2025, 12), (2027, 1), (2025, 6)));
    assert_eq!(day(2024, 3, 1) - day(2024, 2, 1), 29);
    let at = |folder: &str, name: &str, d: u64, hour: u64| {
        let taken = d * DAY + hour * DAY / 24;
        shelf::Entry { path: PathBuf::from("C:\\x").join(folder).join(name), taken, ..file(name, 1, 0) }
    };
    let (may, june) = (day(2026, 5, 1), day(2026, 6, 30));
    let all = [at("Ridge", "b.jpg", may, 23), at("Ridge", "c.jpg", may, 0), at("Home", "a.mp4", may, 5), at("Home", "d.jpg", june, 23), at("Home", "e.jpg", june + 1, 0)];
    let show = |f: &Filter, months, sort| days(&all, f, months, sort, &Default::default()).into_iter().map(|g| (g.what, g.files)).collect::<Vec<_>>();
    let words = |all: &[(&str, &[usize])]| all.iter().map(|(w, f)| (w.to_string(), f.to_vec())).collect::<Vec<_>>();
    let any = Filter::default();
    let of_may = [("May 1, 2026 Friday | Home", &[2][..]), ("May 1, 2026 Friday | Ridge", &[1, 0])];
    let newer = [("July 1, 2026 Wednesday | Home", &[4][..]), ("June 30, 2026 Tuesday | Home", &[3])];
    assert_eq!(show(&any, false, By::Date), words(&[newer, of_may].concat()));
    assert_eq!(show(&any, true, By::Name), words(&[("July 2026", &[4]), ("June 2026", &[3]), ("May 2026", &[2, 0, 1])]));
    assert_eq!(show(&Filter { when: When::Day(may), ..any.clone() }, false, By::Date), words(&of_may));
    assert_eq!(show(&Filter { when: When::Month(2026, 6), ..any.clone() }, false, By::Date), words(&newer[1..]));
    // Words are also found in the name of the folder.
    assert_eq!(show(&Filter { text: "ridge b".into(), ..any }, false, By::Date), words(&[("May 1, 2026 Friday | Ridge", &[0])]));
}

#[test]
fn notes_and_albums_of_pictures() {
    use notes::{Album, Book, Note};
    let p = |s: &str| PathBuf::from(s);
    let mut b = Book::default();
    let note = Note { keywords: notes::words(" Family , ella;Ella,, Weekend  trip|x "), comment: "Two\nlines | with \\n signs = all".into() };
    assert_eq!(note.keywords, ["Family", "ella", "Weekend trip", "x"]);
    b.set(&p("C:\\p\\a.jpg"), note.clone());
    b.set(&p("C:\\p\\b.jpg"), Note { comment: "only words".into(), ..Default::default() });
    b.set(&p("C:\\p\\c.jpg"), Note { keywords: vec!["Family".into()], ..Default::default() });
    b.set_album(None, Some(Album { name: "Ridge = 10".into(), files: vec![p("C:\\p\\c.jpg"), p("C:\\p\\a.jpg")] }));
    b.set_album(None, Some(Album { name: "Ridge = 2".into(), files: vec![p("C:\\q\\x.jpg")] }));
    // The file says the same again, and lines of a later version stay.
    let again = Book::parse(&format!("later = something\n{}", b.write()));
    assert_eq!((&again.notes, &again.albums), (&b.notes, &b.albums));
    assert!(again.write().starts_with("later = something\n"));
    assert_eq!(b.albums.iter().map(|a| &a.name[..]).collect::<Vec<_>>(), ["Ridge = 2", "Ridge = 10"]);
    assert_eq!(b.keywords()[0], "Family");
    assert!(b.has(&p("C:\\p\\a.jpg"), "ELLA") && !b.has(&p("C:\\p\\b.jpg"), "ella"));
    b.mark(&p("C:\\p\\c.jpg"), "family", false);
    assert!(!b.notes.contains_key(&p("C:\\p\\c.jpg")));
    // A file that got another name, and then its folder. A folder whose name only begins the same is another one.
    assert!(b.moved(&[(p("C:\\p\\a.jpg"), p("C:\\p\\z.jpg"))]));
    assert!(b.moved(&[(p("c:\\P"), p("D:\\new"))]));
    assert!(!b.moved(&[(p("C:\\q\\x"), p("D:\\no"))]));
    assert_eq!(b.notes[&p("D:\\new\\z.jpg")], note);
    assert_eq!(b.album("ridge = 10").unwrap().files, [p("D:\\new\\c.jpg"), p("D:\\new\\z.jpg")]);
    b.set_album(Some("Ridge = 2"), None);
    assert_eq!(b.albums.len(), 1);

    let entry = |n: &str| shelf::Entry { path: p("C:\\p").join(n), ..file(n, 1, 0) };
    let all = [entry("a.jpg"), entry("b.jpg")];
    let mut b = Book::default();
    b.set(&all[1].path, Note { keywords: vec!["Ella".into()], comment: "at home".into() });
    let find = |text: &str, keyword: &str| shelf::pictures(&all, &shelf::Filter { text: text.into(), keyword: keyword.into(), ..Default::default() }, &b);
    assert_eq!((find("", ""), find("home ella b", ""), find("", "ella"), find("", "el")), (vec![0, 1], vec![1], vec![1], vec![]));
}

/// The pages of MSN: all are there, and the one for music gets the albums of a folder, each once and with its cover.
#[test]
#[ignore = "needs the folder in DEMO"]
fn msn_pages_and_albums() {
    use files::msn;
    let paths: Vec<&str> = msn::FILES.iter().map(|f| f.0).collect();
    let page = std::str::from_utf8(msn::FILES[1].2).unwrap();
    for name in ["entertainment", "music", "money", "shopping", "learn"] {
        assert!(paths.contains(&name) && page.contains(&format!("\n  {name}: {{")), "{name}");
    }
    // SAFETY: once on this thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let folder = PathBuf::from(std::env::var("DEMO").unwrap().replace('/', "\\")).join("Music");
    let all = msn::newest_albums(folder);
    let names: std::collections::HashSet<_> = all.iter().map(|a| a["name"].as_str().unwrap()).collect();
    eprintln!("{} albums: {names:?}", all.len());
    assert!(names.len() == all.len() && names.contains("Glass Harbour") && names.contains("Kitchen Radio"));
    let covers: Vec<&str> = all.iter().filter_map(|a| a["cover"].as_str()).collect();
    assert!(!covers.is_empty() && covers.iter().all(|c| c.starts_with("data:image/bmp;base64,Qk")));
    let rim = msn::rim(r##"[[[0,0,"#ffffff"],[1,-20,"#000000"]],[]]"##);
    assert!(rim.len() == 2 && rim[0][1] == (1.0, -20.0, rust_glass::prelude::Color::hex(0)) && msn::rim("[]").is_empty() && msn::rim("nonsense").is_empty());
    if let Ok(to) = std::env::var("SHOTS") {
        std::fs::write(PathBuf::from(to).join("cover.txt"), covers[0]).unwrap();
    }
    assert!(msn::newest_albums("C:\\no such folder".into()).is_empty());
}

#[test]
fn songs_in_albums_and_lists() {
    use songs::{Info, Library, Order, Set, View};
    let song = |path: &str, title: &str, artist: &str, album: &str, whole: &str, track, added| {
        let e = shelf::Entry { path: PathBuf::from(path), ..file(path.rsplit('\\').next().unwrap(), 1, 0) };
        let genre = if artist == "Toto" { "Rock" } else { "Pop" };
        (e, Info { title: title.into(), artist: artist.into(), album: album.into(), whole: whole.into(), genre: genre.into(), track, length: 200, added })
    };
    let mut l = Library {
        songs: vec![
            song("C:\\m\\a\\2.mp3", "Rosanna", "Toto", "Hits", "Toto", 2, 5),
            song("C:\\m\\b\\1.mp3", "Africa", "Toto", "Hits", "Toto", 1, 6),
            song("C:\\m\\c\\x.mp3", "Rio", "Duran Duran", "Hits", "", 2, 9),
            song("C:\\m\\c\\y.mp3", "Bad", "Jackson", "Hits", "", 1, 1),
            song("C:\\m\\z.mp3", "Alone", "", "", "", 0, 7),
        ],
        lists: vec![(PathBuf::from("C:\\m\\Best.m3u8"), ["C:\\m\\z.mp3", "C:\\gone.mp3", "C:\\m\\a\\2.mp3"].map(PathBuf::from).into())],
        played: songs::parse_played("3\t10\tC:\\m\\z.mp3\nnonsense\n1\t20\tC:\\m\\c\\x.mp3\n"),
    };
    let show = |l: &Library, v, words: &str, genre, o| l.sets(v, words, genre, o).into_iter().map(|s: Set| (s.name, s.artist, s.songs)).collect::<Vec<_>>();
    let is = |all: &[(&str, &str, &[usize])]| all.iter().map(|(n, a, s)| (n.to_string(), a.to_string(), s.to_vec())).collect::<Vec<_>>();
    // Two albums have the same name. One is in two folders, and the other has several artists.
    let albums = [("Hits", "Several artists", &[3, 2][..]), ("Hits", "Toto", &[1, 0]), ("Songs without an album", "", &[4])];
    assert_eq!(show(&l, View::Albums, "", None, Order::Name).len(), 3);
    assert_eq!(show(&l, View::Albums, "", None, Order::Artist), is(&[albums[2], albums[0], albums[1]]));
    assert_eq!(show(&l, View::Albums, "", None, Order::Newest), is(&[albums[0], albums[2], albums[1]]));
    assert_eq!(show(&l, View::Albums, "hits TOTO afr", None, Order::Name), is(&[("Hits", "Toto", &[1])]));
    assert_eq!(show(&l, View::Genres, "", None, Order::Name), is(&[("Pop", "", &[4, 3, 2]), ("Rock", "", &[1, 0])]));
    assert_eq!(show(&l, View::Songs, "", Some("Rock"), Order::Name), is(&[("Africa", "Toto", &[1]), ("Rosanna", "Toto", &[0])]));
    assert_eq!(show(&l, View::Playlists, "", None, Order::Name), is(&[("Best", "", &[4, 0])]));
    let numbers = |v| l.sets(v, "", None, Order::Name).into_iter().map(|s| s.songs[0]).collect::<Vec<_>>();
    assert_eq!((numbers(View::Added), numbers(View::Played), numbers(View::Often)), (vec![2, 4, 1, 0, 3], vec![2, 4], vec![4, 2]));
    assert_eq!(songs::parse_played(&songs::write_played(&l.played)), l.played);
    l.lists[0].1.clear();
    assert_eq!((show(&l, View::Playlists, "", None, Order::Name).len(), show(&l, View::Playlists, "a", None, Order::Name).len()), (1, 0));
    assert_eq!([59, 187, 3725].map(songs::time), ["0:59", "3:07", "1:02:05"]);
}

#[test]
fn playlists_are_files() {
    let demo = Demo::new("lists");
    let all = [(demo.0.join("Song.mp3"), "A - B".to_string(), 7), (PathBuf::from("D:\\far.mp3"), "C".into(), 8)];
    let paths = all.clone().map(|a| a.0);
    let one = songs::write_list(&demo.0, "New Playlist", &all).unwrap();
    let two = songs::write_list(&demo.0.join("Photos"), "New Playlist", &all).unwrap();
    assert_eq!((songs::read_list(&one), songs::read_list(&two)), (paths.to_vec(), paths.to_vec()));
    assert_eq!(songs::write_list(&demo.0, "New Playlist", &all).unwrap(), demo.0.join("New Playlist (2).m3u8"));
    std::fs::write(&one, "\u{feff}#EXTM3U\n../x/./a.mp3\n\n").unwrap();
    assert_eq!(songs::read_list(&one), [demo.0.parent().unwrap().join("x\\a.mp3")]);
    // Something that is no song keeps its name.
    assert_eq!(shell::song(&demo.0.join("Song.mp3")).title, "Song");
}

/// A photo that was taken at this time, as "2026:05:01 09:30:00".
fn photo(taken: &str) -> Vec<u8> {
    photo_turned(taken, 1)
}

/// The same from a camera that was held this way.
fn photo_turned(taken: &str, way: u32) -> Vec<u8> {
    let plain = include_bytes!("../docs/photo.jpg");
    // One list with the camera and the place of a second one, which has the time.
    let mut t = b"II*\0\x08\0\0\0\x04\0".to_vec();
    let mut field = |tag: u16, kind: u16, n: u32, v: u32| t.extend([&tag.to_le_bytes()[..], &kind.to_le_bytes(), &n.to_le_bytes(), &v.to_le_bytes()].concat());
    field(0x010f, 2, 5, 62);
    field(0x0110, 2, 9, 68);
    field(0x0112, 3, 1, way);
    field(0x8769, 4, 1, 78);
    t.extend([0; 4]);
    t.extend(b"Pike\0\0Pike 200\0\0");
    t.extend(b"\x01\0");
    t.extend([&0x9003u16.to_le_bytes()[..], &2u16.to_le_bytes(), &20u32.to_le_bytes(), &96u32.to_le_bytes(), &[0; 4]].concat());
    t.extend(taken.bytes().chain([0]));
    let mut all = plain[..2].to_vec();
    all.extend([0xff, 0xe1]);
    all.extend((t.len() as u16 + 8).to_be_bytes());
    all.extend(b"Exif\0\0");
    all.extend(t);
    all.extend(&plain[2..]);
    all
}

#[test]
fn photos_say_when_they_were_taken() {
    let demo = Demo::new("taken");
    for (n, (text, month, hour)) in [("2025:07:04 09:30:00", 7, 9), ("2026:01:15 23:45:00", 1, 23)].into_iter().enumerate() {
        let path = demo.0.join(format!("{n}.jpg"));
        std::fs::write(&path, photo(text)).unwrap();
        let t = shelf::date(shell::taken(&path).unwrap());
        assert_eq!((t.wMonth, t.wHour), (month, hour), "{text}");
        assert_eq!(shell::facts(&path), (true, vec![("Dimensions:", "64 x 48".into()), ("Camera:", "Pike 200".into())]));
    }
    assert_eq!(shell::taken(&demo.0.join("Picture 1.png")), None);
    assert_eq!(shell::facts(&demo.0.join("none.jpg")), (false, Vec::new()));
}

#[test]
fn photos_are_edited_in_a_copy() {
    use picture::Picture;
    use retouch::{Edits, apply, dull, red_at, save, smaller, upright};
    // Six pixels, numbered by their red.
    let six = Picture { width: 3, height: 2, rgba: (0..6).flat_map(|n| [n, 0, 0, 255]).collect() };
    let seen = |way: u16| {
        let p = upright(&six, way);
        (p.width, p.rgba.chunks_exact(4).map(|c| c[0]).collect::<Vec<_>>())
    };
    assert_eq!(seen(1), (3, vec![0, 1, 2, 3, 4, 5]));
    assert_eq!(seen(2), (3, vec![2, 1, 0, 5, 4, 3]));
    assert_eq!(seen(3), (3, vec![5, 4, 3, 2, 1, 0]));
    assert_eq!(seen(4), (3, vec![3, 4, 5, 0, 1, 2]));
    assert_eq!(seen(5), (2, vec![0, 3, 1, 4, 2, 5]));
    assert_eq!(seen(6), (2, vec![3, 0, 4, 1, 5, 2]));
    assert_eq!(seen(7), (2, vec![5, 2, 4, 1, 3, 0]));
    assert_eq!(seen(8), (2, vec![2, 5, 1, 4, 0, 3]));
    assert!(apply(&six, &Edits { turns: 4, ..Default::default() }) == six);
    assert_eq!((smaller(&six, 1).width, smaller(&six, 1).height, smaller(&six, 1).rgba), (1, 1, vec![2, 0, 0, 255]));

    // Gray fog becomes clear, and what is clear stays as it is.
    let fog = Picture { width: 100, height: 100, rgba: (0..10_000u32).flat_map(|n| [[(80 + n % 100) as u8; 3].as_slice(), &[255]].concat()).collect() };
    let fixed = apply(&fog, &Edits { contrast: true, ..Default::default() });
    assert!(dull(&fog) && !dull(&fixed));
    assert_eq!((fixed.rgba.iter().step_by(4).min(), fixed.rgba.iter().step_by(4).max()), (Some(&0), Some(&255)));

    // A face with an eye that is red, and lips.
    let mut face = Picture { width: 200, height: 200, rgba: [224, 172, 140, 255].repeat(40_000) };
    for (x, y) in (0..200i32).flat_map(|y| (0..200).map(move |x| (x, y))) {
        let at = ((y * 200 + x) * 4) as usize;
        if (x - 60).pow(2) + (y - 60).pow(2) <= 25 {
            face.rgba[at..at + 3].copy_from_slice(&[200, 40, 50]);
        } else if (y - 150).abs() < 6 && (x - 100).abs() < 30 {
            face.rgba[at..at + 3].copy_from_slice(&[190, 90, 100]);
        }
    }
    assert!(red_at(&face, (0.31, 0.31)) && !red_at(&face, (0.5, 0.75)) && !red_at(&face, (0.9, 0.1)) && !red_at(&face, (1.0, 1.0)));
    let cured = apply(&face, &Edits { eyes: vec![(0.31, 0.31)], ..Default::default() });
    let pixel = |p: &Picture, x: usize, y: usize| p.rgba[(y * 200 + x) * 4..][..3].to_vec();
    assert_eq!((pixel(&cured, 60, 60), pixel(&cured, 100, 150), pixel(&cured, 80, 60)), (vec![45, 40, 50], vec![190, 90, 100], vec![224, 172, 140]));

    // The file: a new one each time, upright, with the time and the camera of the original, which stays as it is.
    let demo = Demo::new("edited");
    let old = demo.0.join("beach.jpg");
    std::fs::write(&old, photo_turned("2025:07:04 09:30:00", 6)).unwrap();
    let before = std::fs::read(&old).unwrap();
    let loaded = retouch::load(&old).unwrap();
    assert_eq!((loaded.width, loaded.height), (48, 64));
    let new = save(&old, &Edits { contrast: true, ..Default::default() }).unwrap();
    let again = save(&old, &Edits { turns: 1, ..Default::default() }).unwrap();
    assert_eq!(new.file_name().unwrap(), "beach edited.jpg");
    assert_ne!(new, again);
    assert!(std::fs::read(&old).unwrap() == before);
    let (n, a) = (retouch::load(&new).unwrap(), retouch::load(&again).unwrap());
    assert_eq!((n.width, n.height, a.width, a.height), (48, 64, 64, 48));
    assert_eq!(shell::taken(&new), shell::taken(&old));
    assert_eq!(shell::facts(&new).1, [("Dimensions:", "48 x 64".to_string()), ("Camera:", "Pike 200".into())]);

    // One that has no time gets that of the file.
    let png = demo.0.join("Picture 1.png");
    std::fs::File::options().write(true).open(&png).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
    let new = save(&png, &Edits { turns: 2, ..Default::default() }).unwrap();
    assert_eq!(new.file_name().unwrap(), "Picture 1 edited.png");
    assert_eq!(new.metadata().unwrap().modified().unwrap(), png.metadata().unwrap().modified().unwrap());
    assert!(retouch::load(&new).unwrap() == upright(&retouch::load(&png).unwrap(), 3));
    assert!(save(&demo.0.join("notes"), &Edits::default()).is_err());
}

#[test]
fn pictures_come_from_a_camera() {
    use camera::Shot;
    let shot = |name: &str, day: u16, hour: u64| Shot { at: name.into(), name: name.into(), size: 1, taken: (shelf::day(2026, 5, day) as u64) * shelf::DAY + hour * shelf::DAY / 24 };
    let events = camera::events(vec![shot("d", 3, 9), shot("a10", 1, 9), shot("a2", 1, 9), shot("b", 1, 12), shot("c", 1, 20)]);
    let words: Vec<Vec<&str>> = events.iter().map(|e| e.iter().map(|s| &s.name[..]).collect()).collect();
    assert_eq!(words, [vec!["a2", "a10", "b"], vec!["c"], vec!["d"]]);
    assert_eq!(camera::names(&events), ["May 1, 2026", "May 1, 2026 (2)", "May 3, 2026"]);
    assert!(camera::events(Vec::new()).is_empty());

    let demo = Demo::new("camera");
    let card = demo.0.join("card");
    for f in ["DCIM\\100PIKE", "DCIM\\101PIKE", "System"] {
        std::fs::create_dir_all(card.join(f)).unwrap();
    }
    std::fs::write(card.join("DCIM\\100PIKE\\P1.JPG"), photo("2025:07:04 09:30:00")).unwrap();
    std::fs::write(card.join("DCIM\\101PIKE\\P1.JPG"), photo("2025:07:05 09:30:00")).unwrap();
    std::fs::write(card.join("DCIM\\101PIKE\\info.txt"), "no picture").unwrap();
    std::fs::write(card.join("System\\icon.png"), include_bytes!("../docs/tiles.png")).unwrap();
    let go = std::sync::atomic::AtomicBool::new(false);
    let mut heard = 0;
    let all = camera::look(&card, &go, |n| heard = n).unwrap();
    assert_eq!((all.len(), heard), (2, 2));
    let events = camera::events(all);
    assert_eq!(camera::names(&events), ["July 4, 2025", "July 5, 2025"]);
    assert_eq!(events[0][0].size, photo("2025:07:04 09:30:00").len() as u64);
    // Two of the same name both arrive, and both are still on the card.
    let to = demo.0.join("Pictures\\Beach");
    let (a, b) = (camera::copy(&events[0][0], &to).unwrap(), camera::copy(&events[1][0], &to).unwrap());
    assert_ne!(a, b);
    assert!(std::fs::read(&a).unwrap() == photo("2025:07:04 09:30:00") && std::fs::read(&b).unwrap() == photo("2025:07:05 09:30:00"));
    assert_eq!(camera::look(&card, &go, |_| ()).unwrap().len(), 2);
    // One that is gone says so and leaves nothing behind, and a stopped search ends.
    std::fs::remove_file(card.join("DCIM\\100PIKE\\P1.JPG")).unwrap();
    assert!(camera::copy(&events[0][0], &to).is_err());
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 2);
    assert!(camera::look(&card, &true.into(), |_| ()).unwrap().is_empty());
    assert!(camera::look(&demo.0.join("nothing"), &go, |_| ()).is_err());
}

/// A window with copies of the demo pictures, whose settings are its own.
fn picture_window(demo: &Demo) -> (Headless, files::Files) {
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let ridge = demo.0.join("Pictures\\Ridge");
    std::fs::create_dir_all(&ridge).unwrap();
    std::fs::create_dir_all(demo.0.join("Videos")).unwrap();
    let card = demo.0.join("card\\DCIM");
    std::fs::create_dir_all(&card).unwrap();
    let from = std::env::var_os("DEMO").map(|d| PathBuf::from(d).join("Pictures").join("Hurricane Ridge"));
    let real: Vec<PathBuf> = from.and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten().map(|e| e.path()).collect();
    for n in 0..14 {
        let bytes = real.get(n % real.len().max(1)).map_or_else(|| photo(&format!("2026:05:0{} 09:{n:02}:00", 1 + n / 5)), |p| std::fs::read(p).unwrap());
        std::fs::write(if n < 4 { ridge.join(format!("{n}.jpg")) } else { card.join(format!("DSC_{n}.jpg")) }, bytes).unwrap();
    }
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = files::Files::new(files::Place::Pictures);
    f.places = vec![(demo.0.join("Pictures"), "my Pictures"), (demo.0.join("Videos"), "my Videos")];
    f.setup(&mut h.ctx);
    rest(&mut h, &mut f);
    (h, f)
}

fn rest(h: &mut Headless, f: &mut files::Files) {
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(40));
        h.step(f, 0.04, &[]);
    }
}

fn tap(h: &mut Headless, f: &mut files::Files, x: f32, y: f32) {
    use rust_glass::input::Event;
    for e in [Event::PointerMoved(vec2(x, y)), Event::PointerDown, Event::PointerUp] {
        h.step(f, 1.0 / 60.0, &[e]);
    }
    rest(h, f);
}

#[test]
#[ignore = "needs a graphics card"]
fn albums_can_be_used() {
    use files::Place;
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("use albums");
    let (mut h, mut f) = picture_window(&demo);
    let text = |t: &str| Event::Text(t.into());
    // "Create Album" in the banner, and the button at the end, which says what is missing.
    tap(&mut h, &mut f, 556.0, 250.0);
    assert!(f.pics.making.is_some());
    let done = (681.0, 674.0);
    tap(&mut h, &mut f, done.0, done.1);
    assert!(f.pics.making.is_some() && notes::load().unwrap().albums.is_empty());
    tap(&mut h, &mut f, 206.0, 260.0);
    tap(&mut h, &mut f, 273.0, 260.0);
    tap(&mut h, &mut f, done.0, done.1);
    assert!(notes::load().unwrap().albums.is_empty(), "it has no name yet");
    tap(&mut h, &mut f, 760.0, 206.0);
    h.step(&mut f, 0.02, &[text("Our "), text("ridge")]);
    rest(&mut h, &mut f);
    save(&h, "use_album.rgba");
    tap(&mut h, &mut f, done.0, done.1);
    let all = notes::load().unwrap().albums;
    assert_eq!((all.len(), &all[0].name[..], all[0].files.len()), (1, "Our ridge", 2));
    assert_eq!(f.place, Place::Albums(Some("Our ridge".into())));
    assert!(f.pics.making.is_none());
    // Choose a picture, and write about it.
    tap(&mut h, &mut f, 205.0, 424.0);
    assert_eq!(f.chosen.len(), 1);
    let one = f.chosen.first().unwrap().clone();
    let before = std::fs::read(&one).unwrap();
    tap(&mut h, &mut f, 720.0, 230.0);
    h.step(&mut f, 0.02, &[text("Windy, Ridge")]);
    h.step(&mut f, 0.02, &[Event::Key(Key::Enter)]);
    rest(&mut h, &mut f);
    tap(&mut h, &mut f, 720.0, 196.0);
    h.step(&mut f, 0.02, &[text("A cold day")]);
    // It is kept when the window goes elsewhere, too.
    f.go(Place::Pictures);
    rest(&mut h, &mut f);
    save(&h, "use_album2.rgba");
    let note = notes::load().unwrap().notes[&one].clone();
    assert_eq!((note.keywords, &note.comment[..]), (vec!["Windy".to_string(), "Ridge".into()], "A cold day"));
    assert!(std::fs::read(&one).unwrap() == before);
    // Without its album, the pictures are still there.
    f.go(Place::Albums(Some("Our ridge".into())));
    rest(&mut h, &mut f);
    f.delete_album("Our ridge");
    rest(&mut h, &mut f);
    assert!(notes::load().unwrap().albums.is_empty() && one.exists());
    assert_eq!(f.place, Place::Albums(None));
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_edit() {
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("edit");
    let (mut h, mut f) = picture_window(&demo);
    for _ in 0..2 {
        h.step(&mut f, 0.02, &[Event::Key(Key::Right)]);
    }
    rest(&mut h, &mut f);
    let one = f.chosen.first().unwrap().clone();
    let before = std::fs::read(&one).unwrap();
    notes::edit(|b| b.set(&one, notes::Note { keywords: vec!["Ridge".into()], comment: "Windy".into() })).unwrap();
    f.edit_picture();
    rest(&mut h, &mut f);
    save(&h, "edit.rgba");
    // Right turn, in the middle of the three tools.
    let b = f.pics.at.expect("the window");
    tap(&mut h, &mut f, b.min.x + 90.0, b.max.y - 78.0);
    assert_eq!(f.pics.edits.as_ref().unwrap().edits.turns, 1);
    tap(&mut h, &mut f, b.min.x + 50.0, b.max.y - 78.0);
    save(&h, "edit2.rgba");
    // Keys mean this window, not the page behind it.
    h.step(&mut f, 0.02, &[Event::Key(Key::Delete)]);
    tap(&mut h, &mut f, b.max.x - 178.0, b.max.y - 23.0);
    rest(&mut h, &mut f);
    assert!(f.pics.edits.is_none());
    assert!(std::fs::read(&one).unwrap() == before);
    let new = one.with_file_name(format!("{} edited.jpg", one.file_stem().unwrap().to_string_lossy()));
    assert!(new.exists());
    assert_eq!(f.chosen.first(), Some(&new));
    assert_eq!(notes::load().unwrap().notes[&new].comment, "Windy");
    save(&h, "edit3.rgba");
    // Escape closes it without a new file.
    f.edit_picture();
    rest(&mut h, &mut f);
    h.step(&mut f, 0.02, &[Event::Key(Key::Escape)]);
    rest(&mut h, &mut f);
    assert!(f.pics.edits.is_none());
    assert_eq!(std::fs::read_dir(new.parent().unwrap()).unwrap().count(), 5);
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_import() {
    use files::import::Step;
    let demo = Demo::new("import");
    let (mut h, mut f) = picture_window(&demo);
    f.import_pictures();
    rest(&mut h, &mut f);
    let step = |f: &files::Files| f.pics.import.as_ref().unwrap().step;
    let sources = |f: &mut files::Files, all| f.pics.import.as_mut().unwrap().sources = Some(all);
    sources(&mut f, Vec::new());
    rest(&mut h, &mut f);
    save(&h, "import0.rgba");
    sources(&mut f, vec![camera::Source { name: "Pike 200".into(), at: demo.0.join("card") }, camera::Source { name: "Memory card (E:)".into(), at: demo.0.join("none") }]);
    rest(&mut h, &mut f);
    save(&h, "import.rgba");
    let b = f.pics.at.expect("the window");
    let next = (b.max.x - 178.0, b.max.y - 23.0);
    tap(&mut h, &mut f, next.0, next.1);
    assert_eq!(step(&f), Step::Events);
    let i = f.pics.import.as_mut().unwrap();
    let all: usize = i.events.iter().map(|e| e.shots.len()).sum();
    assert_eq!(all, 10);
    i.events[i.tab].name = "Bad/name".into();
    tap(&mut h, &mut f, next.0, next.1);
    assert_eq!(step(&f), Step::Events);
    let i = f.pics.import.as_mut().unwrap();
    i.events.iter_mut().for_each(|e| e.name = "Hurricane Ridge".into());
    // The first picture stays on the camera.
    tap(&mut h, &mut f, b.min.x + 90.0, b.min.y + 230.0);
    save(&h, "import2.rgba");
    use rust_glass::input::Event;
    for e in [Event::PointerMoved(vec2(next.0, next.1)), Event::PointerDown, Event::PointerUp] {
        h.step(&mut f, 1.0 / 60.0, &[e]);
    }
    assert_eq!(step(&f), Step::Copying);
    let start = Instant::now();
    while step(&f) == Step::Copying && start.elapsed().as_secs() < 20 {
        save(&h, "import3.rgba");
        h.step(&mut f, 0.01, &[]);
    }
    rest(&mut h, &mut f);
    assert_eq!(step(&f), Step::Done);
    save(&h, "import4.rgba");
    assert_eq!(f.pics.import.as_ref().unwrap().failed, []);
    assert_eq!(std::fs::read_dir(demo.0.join("Pictures\\Hurricane Ridge")).unwrap().count(), 9);
    assert_eq!(std::fs::read_dir(demo.0.join("card\\DCIM")).unwrap().count(), 10);
    tap(&mut h, &mut f, next.0, next.1);
    rest(&mut h, &mut f);
    assert!(f.pics.import.is_none());
    save(&h, "import5.rgba");
    // The second time, only the one that was left out is new.
    f.import_pictures();
    rest(&mut h, &mut f);
    sources(&mut f, vec![camera::Source { name: "Pike 200".into(), at: demo.0.join("card") }]);
    tap(&mut h, &mut f, next.0, next.1);
    assert_eq!(f.pics.import.as_ref().unwrap().events.iter().map(|e| e.shots.len()).sum::<usize>(), 1);
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_small() {
    let demo = Demo::new("small");
    let (_, mut f) = picture_window(&demo);
    // The smallest that the window can be.
    let mut h = Headless::new(1120, 760, 2.0).unwrap();
    f.setup(&mut h.ctx);
    rest(&mut h, &mut f);
    save(&h, "small.rgba");
    f.edit_picture();
    rest(&mut h, &mut f);
    save(&h, "small1.rgba");
    f.pics.edits = None;
    f.import_pictures();
    rest(&mut h, &mut f);
    f.pics.import.as_mut().unwrap().sources = Some(vec![camera::Source { name: "Pike 200".into(), at: demo.0.join("card") }]);
    rest(&mut h, &mut f);
    save(&h, "small2.rgba");
    let b = f.pics.at.expect("the window");
    tap(&mut h, &mut f, b.max.x - 178.0, b.max.y - 23.0);
    save(&h, "small3.rgba");
}

#[test]
#[ignore = "needs a graphics card"]
fn my_stuff_comes_in() {
    use files::{Files, Place};
    use rust_glass::input::Event;
    let demo = Demo::new("stuff");
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = Files::new(Place::Stuff);
    f.places = vec![(demo.0.clone(), "my Documents"), (demo.0.join("Photos"), "my Pictures"), (demo.0.join("Old letters"), "my Downloads")];
    f.setup(&mut h.ctx);
    f.still = false;
    let mut last = 0;
    let mut before = Vec::new();
    for n in 0..60 {
        h.step(&mut f, 1.0 / 60.0, &[]);
        if [0, 6, 14, 24, 45].contains(&n) {
            save(&h, &format!("stuff-{n}.rgba"));
        }
        let now = h.pixels().to_vec();
        if now != before {
            last = n;
        }
        before = now;
    }
    assert!((20..40).contains(&last), "it moved for {last} frames");
    rest(&mut h, &mut f);
    assert!(!h.ctx.wants_repaint());
    let done = h.pixels().to_vec();
    // Other things in the window don't start it again, and what came can be clicked.
    h.step(&mut f, 0.02, &[Event::PointerMoved(vec2(2.0, 2.0))]);
    assert!(h.pixels() == done);
    tap(&mut h, &mut f, 420.0, 400.0);
    assert_ne!(f.place, Place::Stuff);
    // Without animations, all is there at once.
    f.still = true;
    f.go(Place::Stuff);
    h.step(&mut f, 0.02, &[]);
    h.step(&mut f, 0.02, &[]);
    assert_eq!(f.moves.enters, None);
}

/// A folder with some files, which is gone at the end of the test.
struct Demo(PathBuf);

impl Demo {
    fn new(name: &str) -> Demo {
        // SAFETY: a plain call, for reading the pictures and for what Windows does with files.
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let root = std::env::temp_dir().join(format!("LongDays {name} {}", std::process::id()));
        for f in ["Photos", "Old letters"] {
            std::fs::create_dir_all(root.join(f)).unwrap();
        }
        for f in ["Shopping list.txt", "Letter to the landlord about the broken window.docx", "Budget 2026.xlsx", "Trip.pptx", "Song.mp3", "Setup.exe", "notes"] {
            std::fs::write(root.join(f), f.repeat(300)).unwrap();
        }
        for (n, p) in [&include_bytes!("../docs/start.png")[..], include_bytes!("../docs/tiles.png")].into_iter().enumerate() {
            std::fs::write(root.join(format!("Picture {}.png", n + 1)), p).unwrap();
        }
        Demo(root)
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Each change goes to where it belongs, and nothing else is touched.
#[test]
#[ignore = "sets APPDATA for its process, and needs the demo songs"]
fn properties_are_kept() {
    use properties::{Field, keep, know};
    let demo = Demo::new("properties");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("own")) };
    let root = PathBuf::from(std::env::var("DEMO").expect("the demo folder in DEMO").replace('/', "\\"));
    let song = demo.0.join("Real.mp3");
    std::fs::copy(root.join("Music\\Glass Harbour\\01 Morning Low.mp3"), &song).unwrap();
    let get = |d: &properties::Draft, f: Field| d.words.iter().find(|w| w.0 == f).map(|w| w.1.clone());
    fn set(d: &mut properties::Draft, f: Field, to: &str) {
        d.words.iter_mut().find(|w| w.0 == f).unwrap().1 = to.into();
    }

    // Looking at a file leaves it as it is.
    let before = (std::fs::read(&song).unwrap(), song.metadata().unwrap().modified().unwrap());
    let known = know(&song).unwrap();
    assert!(before == (std::fs::read(&song).unwrap(), song.metadata().unwrap().modified().unwrap()));
    assert_eq!(get(&known.kept, Field::Album).as_deref(), Some("Glass Harbour"));
    // A song keeps its words itself, and becomes read-only after that.
    let mut new = known.kept.clone();
    set(&mut new, Field::Artist, "One; Zwei \u{fc}");
    set(&mut new, Field::Comments, "Nice; really");
    set(&mut new, Field::Name, "Better");
    new.read_only = true;
    let now = keep(0, &song, &known, &new).unwrap();
    assert!(now == demo.0.join("Better.mp3") && !song.exists());
    let known = know(&now).unwrap();
    assert_eq!((get(&known.kept, Field::Artist).unwrap(), get(&known.kept, Field::Comments).unwrap()), ("One; Zwei \u{fc}".into(), "Nice; really".into()));
    assert!(known.kept.read_only && !notes::load().unwrap().notes.contains_key(&now));
    // Freed and changed at once, with a word taken away.
    let mut new = known.kept.clone();
    new.read_only = false;
    set(&mut new, Field::Comments, "");
    keep(0, &now, &known, &new).unwrap();
    let known = know(&now).unwrap();
    assert!(!known.kept.read_only && get(&known.kept, Field::Comments).unwrap().is_empty() && get(&known.kept, Field::Album).unwrap() == "Glass Harbour");

    // A text can't keep any, so the book does. The text stays the same.
    let list = demo.0.join("Shopping list.txt");
    let (was, known) = (std::fs::read(&list).unwrap(), know(&list).unwrap());
    let mut new = known.kept.clone();
    set(&mut new, Field::Comments, "for Friday");
    set(&mut new, Field::Name, "Groceries");
    new.hidden = true;
    let now = keep(0, &list, &known, &new).unwrap();
    let known = know(&now).unwrap();
    assert_eq!((std::fs::read(&now).unwrap(), known.kept.hidden, get(&known.kept, Field::Comments).as_deref()), (was, true, Some("for Friday")));
    // Names that Windows doesn't allow change nothing.
    let mut new = known.kept.clone();
    set(&mut new, Field::Name, "a/b");
    new.hidden = false;
    assert!(keep(0, &now, &known, &new).is_err() && know(&now).unwrap().kept.hidden);
    // A folder with a point in its name has no ending.
    let folder = demo.0.join("Old letters.2020");
    std::fs::rename(demo.0.join("Old letters"), &folder).unwrap();
    assert_eq!(get(&know(&folder).unwrap().kept, Field::Name).unwrap(), "Old letters.2020");
    assert!(know(&demo.0.join("gone")).is_err());
    // A program that is protected has no title to write.
    let known = know(&PathBuf::from("C:\\Windows\\notepad.exe")).unwrap();
    assert!(known.lines.iter().any(|l| l.0 == "Version:") && known.kept.words.len() == 2, "{:?}", known.lines);
}

#[test]
#[ignore = "needs a graphics card and the demo folder"]
fn shot_properties() {
    use rust_glass::input::Event;
    let demo = Demo::new("about");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("own")) };
    let root = PathBuf::from(std::env::var("DEMO").expect("the demo folder in DEMO").replace('/', "\\"));
    let mut files: Vec<PathBuf> = Vec::new();
    let mut to_do = vec![root];
    while let Some(f) = to_do.pop() {
        for e in f.read_dir().unwrap().flatten() {
            if e.path().is_dir() { to_do.push(e.path()) } else { files.push(e.path()) }
        }
    }
    files.sort();
    let mut all: Vec<PathBuf> = ["docx", "pdf", "txt", "jpg", "mp3"].iter().filter_map(|k| files.iter().find(|f| f.extension().is_some_and(|e| e == *k)).cloned()).collect();
    let letter = demo.0.join("Letter to Ann.txt");
    let words = "Dear Ann,\n\nthank you for the long letter from the coast. We read it twice, and the children have been asking about the lighthouse ever since.\n\nThe garden is nearly finished. The two apple trees that you gave us stand at the south wall, and the smaller one already has a few leaves.\n\nWill you come in May? The room under the roof is free, and the train stops here again since the bridge has been repaired.\n\nWith love from all of us,\nTom\n";
    std::fs::write(&letter, words.repeat(3)).unwrap();
    all.extend([letter, demo.0.clone(), demo.0.join("Setup.exe")]);
    let n = all.len();
    let mut h = Headless::new(1412, 832, 2.0).unwrap();
    let mut p = properties::Properties::new(all);
    p.setup(&mut h.ctx);
    for i in 0..n {
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(15));
            h.step(&mut p, 1.0 / 60.0, &[]);
        }
        assert!(p.is_known());
        save(&h, &format!("fp{i}.rgba"));
        for e in [Event::PointerMoved(vec2(54.0, 60.0)), Event::PointerDown, Event::PointerUp] {
            h.step(&mut p, 1.0 / 60.0, &[e]);
        }
    }
    println!("{n} pictures");
}

#[test]
fn windows_works_with_files() {
    use shell::Job;
    let demo = Demo::new("jobs");
    let at = |n: &str| demo.0.join(n);
    let past = Default::default();
    let work = |job: Job| shell::work(0, &job, &past).unwrap();
    work(Job::Rename(at("Song.mp3"), "Tune.mp3".into()));
    assert!(!at("Song.mp3").exists() && at("Tune.mp3").exists());
    work(Job::Make(demo.0.clone(), "New Folder".into()));
    work(Job::Copy(vec![at("Tune.mp3"), at("notes")], at("New Folder")));
    work(Job::Move(vec![at("Trip.pptx")], at("New Folder")));
    assert!(at("New Folder\\Tune.mp3").exists() && at("New Folder\\notes").exists() && at("New Folder\\Trip.pptx").exists());
    assert!(at("Tune.mp3").exists() && !at("Trip.pptx").exists());
    assert_eq!(shell::folder(&demo.0.to_string_lossy()), Some(demo.0.clone()));
    assert_eq!(shell::folder(&at("notes").to_string_lossy()), None);
    assert!(shell::known(&windows::Win32::UI::Shell::FOLDERID_Documents).is_some_and(|p| p.is_dir()));
    assert!(shell::drives().iter().any(|d| d.path == std::path::Path::new("C:\\") && d.free.is_some()));
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_files() {
    use files::{Files, Place};
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("shots");
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = Files::new(Place::Folder(demo.0.clone()));
    f.setup(&mut h.ctx);
    let wait = |h: &mut Headless, f: &mut Files| {
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(40));
            h.step(f, 0.04, &[]);
        }
    };
    let send = |h: &mut Headless, f: &mut Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 1.0 / 60.0, std::slice::from_ref(e)));
        (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
    };
    let click = |x, y| [Event::PointerMoved(vec2(x, y)), Event::PointerDown, Event::PointerUp];
    wait(&mut h, &mut f);
    save(&h, "files.rgba");
    // The first file, the next one with the arrow key, and all with Ctrl+A.
    send(&mut h, &mut f, &click(210.0, 250.0));
    assert_eq!(f.chosen.iter().collect::<Vec<_>>(), [&demo.0.join("Old letters")]);
    send(&mut h, &mut f, &[Event::Key(Key::Right)]);
    assert_eq!(f.chosen.iter().collect::<Vec<_>>(), [&demo.0.join("Photos")]);
    f.preview = true;
    f.size = 90.0;
    wait(&mut h, &mut f);
    save(&h, "files2.rgba");
    (f.preview, f.size, f.details) = (false, 50.0, true);
    // A menu.
    send(&mut h, &mut f, &click(190.0, 100.0));
    send(&mut h, &mut f, &click(120.0, 100.0));
    wait(&mut h, &mut f);
    save(&h, "files3.rgba");
    // Letters find a file, unless one is typing.
    send(&mut h, &mut f, &[Event::Key(Key::Escape), Event::Text("s".into()), Event::Text("e".into())]);
    assert_eq!(f.chosen.iter().collect::<Vec<_>>(), [&demo.0.join("Setup.exe")]);
    (f.details, f.folders) = (false, true);
    f.go(Place::Find(Some(demo.0.clone()), shelf::Filter { text: "picture".into(), ..Default::default() }));
    wait(&mut h, &mut f);
    save(&h, "files4.rgba");
    f.folders = false;
    f.go(Place::Stuff);
    wait(&mut h, &mut f);
    save(&h, "stuff.rgba");
}

#[test]
#[ignore = "needs a graphics card"]
fn files_can_be_used() {
    use files::{Files, Place};
    use rust_glass::input::{Event, Key, Modifiers};
    let demo = Demo::new("use");
    let mut h = Headless::new(910, 735, 1.0).unwrap();
    let mut f = Files::new(Place::Folder(demo.0.clone()));
    f.setup(&mut h.ctx);
    let wait = |h: &mut Headless, f: &mut Files, n: usize| {
        for _ in 0..n {
            std::thread::sleep(Duration::from_millis(40));
            h.step(f, 0.04, &[]);
        }
    };
    let send = |h: &mut Headless, f: &mut Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 1.0 / 60.0, std::slice::from_ref(e)));
        (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
    };
    let click = |x, y| [Event::PointerMoved(vec2(x, y)), Event::PointerDown, Event::PointerUp];
    let names = |f: &Files| f.chosen.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
    let text = |t: &str| Event::Text(t.into());
    wait(&mut h, &mut f, 8);
    // A frame around both folders, and Ctrl, which takes one away again.
    let drag = [Event::PointerMoved(vec2(480.0, 300.0)), Event::PointerDown, Event::PointerMoved(vec2(300.0, 280.0)), Event::PointerMoved(vec2(190.0, 230.0)), Event::PointerUp];
    send(&mut h, &mut f, &drag);
    assert_eq!(names(&f), ["Old letters", "Photos"]);
    let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
    send(&mut h, &mut f, &[Event::Modifiers(ctrl)]);
    send(&mut h, &mut f, &click(210.0, 240.0));
    assert_eq!(names(&f), ["Photos"]);
    send(&mut h, &mut f, &[Event::Key(Key::Char('a'))]);
    assert_eq!(f.chosen.len(), 11);
    send(&mut h, &mut f, &[Event::Modifiers(Default::default()), Event::Key(Key::Escape)]);
    assert!(f.chosen.is_empty());
    // F2 renames, with the name but not its ending selected.
    send(&mut h, &mut f, &[text("song")]);
    assert_eq!(names(&f), ["Song.mp3"]);
    send(&mut h, &mut f, &[Event::Key(Key::F(2))]);
    send(&mut h, &mut f, &[text("Tune"), Event::Key(Key::Enter)]);
    wait(&mut h, &mut f, 30);
    assert!(demo.0.join("Tune.mp3").exists() && !demo.0.join("Song.mp3").exists());
    assert_eq!(names(&f), ["Tune.mp3"]);
    // Escape keeps the old name.
    send(&mut h, &mut f, &[Event::Key(Key::F(2))]);
    send(&mut h, &mut f, &[text("no"), Event::Key(Key::Escape)]);
    wait(&mut h, &mut f, 5);
    assert!(demo.0.join("Tune.mp3").exists());
    // A new folder gets its name right away.
    send(&mut h, &mut f, &click(440.0, 130.0));
    wait(&mut h, &mut f, 30);
    send(&mut h, &mut f, &[text("Taxes"), Event::Key(Key::Enter)]);
    wait(&mut h, &mut f, 30);
    assert!(demo.0.join("Taxes").is_dir(), "{:?}", names(&f));
    // A double click opens a folder, and Back returns.
    f.go(Place::Folder(demo.0.clone()));
    wait(&mut h, &mut f, 8);
    send(&mut h, &mut f, &click(210.0, 240.0));
    h.step(&mut f, 1.0 / 60.0, &[Event::PointerDown]);
    h.step(&mut f, 1.0 / 60.0, &[Event::PointerUp]);
    wait(&mut h, &mut f, 5);
    assert_eq!(f.place, Place::Folder(demo.0.join("Old letters")));
    send(&mut h, &mut f, &click(42.0, 52.0));
    assert_eq!(f.place, Place::Folder(demo.0.clone()));
    // A search from the field at the top.
    send(&mut h, &mut f, &click(800.0, 100.0));
    send(&mut h, &mut f, &[text("budget"), Event::Key(Key::Enter)]);
    wait(&mut h, &mut f, 8);
    assert!(matches!(&f.place, Place::Find(Some(p), w) if *p == demo.0 && w.text == "budget"), "{:?}", f.place);
    // An address that is typed.
    send(&mut h, &mut f, &click(660.0, 100.0));
    send(&mut h, &mut f, &[text(&demo.0.join("Photos").to_string_lossy()), Event::Key(Key::Enter)]);
    assert_eq!(f.place, Place::Folder(demo.0.join("Photos")));
    // The filter hides files, and with them the choice.
    f.go(Place::Folder(demo.0.clone()));
    wait(&mut h, &mut f, 8);
    send(&mut h, &mut f, &click(210.0, 240.0));
    assert_eq!(f.chosen.len(), 1);
    send(&mut h, &mut f, &[Event::Key(Key::Escape)]);
    send(&mut h, &mut f, &click(80.0, 462.0));
    send(&mut h, &mut f, &[text("tax")]);
    assert_eq!(f.filter.text, "tax");
    send(&mut h, &mut f, &[Event::Key(Key::Escape), Event::Modifiers(ctrl), Event::Key(Key::Char('a'))]);
    assert_eq!(names(&f), ["Taxes"]);
}

/// Every kind of work is taken back, last first. The files are the test's own, also those that go to the Recycle Bin.
#[test]
fn undoes_what_it_did() {
    use shell::Job;
    let demo = Demo::new("undo");
    let at = |n: &str| demo.0.join(n);
    let list = || {
        let mut l: Vec<_> = [demo.0.clone(), at("Photos")].iter().flat_map(|d| d.read_dir().unwrap().map(|e| e.unwrap().path())).collect();
        l.sort();
        l
    };
    std::fs::write(at("Photos").join("mine.txt"), "must stay").unwrap();
    let past = shell::Past::default();
    let jobs = [
        Job::Rename(at("Song.mp3"), "Tune.mp3".into()),
        Job::Make(demo.0.clone(), "New Folder".into()),
        Job::Copy(vec![at("Tune.mp3"), at("notes")], at("Photos")),
        // Beside itself, under another name.
        Job::Copy(vec![at("notes")], demo.0.clone()),
        Job::Move(vec![at("Trip.pptx"), at("Old letters")], at("Photos")),
        Job::Delete(vec![at("Budget 2026.xlsx"), at("New Folder")]),
    ];
    let mut states = vec![];
    for job in &jobs {
        states.push(list());
        shell::work(0, job, &past).unwrap();
        assert_ne!(states.last(), Some(&list()), "{job:?}");
    }
    assert!(!at("Budget 2026.xlsx").exists() && at("Photos/Trip.pptx").exists());
    let text = "Budget 2026.xlsx".repeat(300);
    for (job, state) in jobs.iter().zip(states).rev() {
        shell::undo(0, &past).unwrap();
        assert_eq!(list(), state, "{job:?}");
    }
    assert_eq!(std::fs::read_to_string(at("Budget 2026.xlsx")).unwrap(), text);
    assert!(past.lock().unwrap().is_empty());
    // Nothing is left to undo, and nothing happens.
    let state = list();
    shell::undo(0, &past).unwrap();
    assert_eq!(list(), state);
}

/// In a window station of its own, which has its own clipboard, so that the user's stays as it is.
#[test]
#[ignore = "changes the window station of the process, so it runs alone"]
fn reads_files_from_the_clipboard() {
    use std::ffi::c_void;
    use windows::Win32::{Foundation::{HANDLE, HGLOBAL}, System::{DataExchange::*, Memory::*}};
    unsafe extern "system" {
        fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, security: *const c_void) -> *mut c_void;
        fn SetProcessWindowStation(station: *mut c_void) -> i32;
    }
    // SAFETY: plain calls. The memory has the size that is written, and belongs to the clipboard afterwards.
    let put = |format: u32, bytes: &[u8]| unsafe {
        let m: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(m).cast(), bytes.len());
        let _ = GlobalUnlock(m);
        SetClipboardData(format, Some(HANDLE(m.0))).unwrap();
    };
    unsafe {
        let station = CreateWindowStationW(std::ptr::null(), 0, 0x37f, std::ptr::null());
        assert!(!station.is_null() && SetProcessWindowStation(station) != 0);
    }
    assert!(!shell::can_paste() && shell::copied(0).is_none());
    // A DROPFILES of 20 bytes, that says the names are wide.
    let mut drop = vec![0u8; 20];
    (drop[0], drop[16]) = (20, 1);
    drop.extend("C:\\a b.txt\0C:\\\u{e9}t\u{e9}\0\0".encode_utf16().flat_map(u16::to_le_bytes));
    for (effect, cut) in [(None, false), (Some(5u32), false), (Some(2), true)] {
        // SAFETY: plain calls.
        unsafe {
            OpenClipboard(None).unwrap();
            EmptyClipboard().unwrap();
            put(15, &drop);
            if let Some(e) = effect {
                put(RegisterClipboardFormatW(windows::core::w!("Preferred DropEffect")), &e.to_le_bytes());
            }
            CloseClipboard().unwrap();
        }
        assert!(shell::can_paste());
        assert_eq!(shell::copied(0), Some((vec!["C:\\a b.txt".into(), "C:\\\u{e9}t\u{e9}".into()], cut)));
    }
    shell::forget_cut(0);
    assert!(!shell::can_paste());
}

/// The page for pictures, with those in the folder `DEMO`, or else some that all look the same.
/// The size that Windows gives a minimized window without a frame. A page that goes on forever there ends the test.
#[test]
#[ignore = "needs a graphics card"]
fn pages_can_be_tiny() {
    use files::{Files, Place};
    let demo = Demo::new("tiny");
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    std::fs::create_dir_all(demo.0.join("Pictures")).unwrap();
    for n in 0..3 {
        std::fs::write(demo.0.join(format!("Pictures\\{n}.jpg")), photo("2026:05:02 01:30:00")).unwrap();
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(40));
        eprintln!("a page goes on forever");
        std::process::exit(1);
    });
    let folder = Place::Folder(demo.0.join("Pictures"));
    for (w, h) in [(160, 28), (300, 90)] {
        for place in [folder.clone(), Place::Pictures, Place::Albums(None), Place::Stuff, Place::Documents, Place::Music, Place::Mail, Place::Contacts, Place::Search] {
            eprintln!("{w} x {h}, {place:?}");
            let mut h = Headless::new(w, h, 1.0).unwrap();
            let mut f = Files::new(place);
            f.places = vec![(demo.0.join("Pictures"), "my Pictures")];
            f.setup(&mut h.ctx);
            for _ in 0..25 {
                std::thread::sleep(Duration::from_millis(20));
                h.step(&mut f, 0.04, &[]);
            }
        }
    }
}

#[test]
#[ignore = "draws pictures of the page for pictures"]
fn shot_pictures() {
    use files::{Files, Place};
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("pictures");
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let root = std::env::var_os("DEMO").map_or(demo.0.clone(), |d| PathBuf::from(d.to_string_lossy().replace('/', "\\")));
    if root == demo.0 {
        std::fs::create_dir_all(root.join("Pictures\\Ridge")).unwrap();
        std::fs::create_dir_all(root.join("Videos")).unwrap();
        for (n, day) in ["02", "02", "05", "11"].iter().enumerate() {
            std::fs::write(root.join(format!("Pictures\\Ridge\\{n}.jpg")), photo(&format!("2026:05:{day} 0{n}:30:00"))).unwrap();
        }
    }
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = Files::new(Place::Pictures);
    f.places = vec![(root.join("Pictures"), "my Pictures"), (root.join("Videos"), "my Videos")];
    f.setup(&mut h.ctx);
    let wait = |h: &mut Headless, f: &mut Files| {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(40));
            h.step(f, 0.04, &[]);
        }
    };
    let send = |h: &mut Headless, f: &mut Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 1.0 / 60.0, std::slice::from_ref(e)));
        (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
    };
    wait(&mut h, &mut f);
    save(&h, "pictures.rgba");
    let mut files = Vec::new();
    shelf::search(vec![root.join("Pictures")], |e| e.kind == shelf::Kind::Picture, 9, |more| {
        files.extend(more.into_iter().map(|e| e.path));
        true
    });
    let album = |name: &str, n: usize| notes::Album { name: name.into(), files: files.iter().cycle().skip(n).take(files.len().min(4)).cloned().collect() };
    notes::edit(|b| {
        b.set(&files[0], notes::Note { keywords: vec!["Family".into(), "Ella".into()], comment: "Our first trip to the ridge. It was windy, but the view was worth it.".into() });
        files.iter().for_each(|f| b.mark(f, "Weekend trips", true));
        files.iter().skip(1).for_each(|f| b.mark(f, "Parties", true));
        ["First year", "Hurricane Ridge", "Ella one week", "Safeco Field 1", "Summer"].into_iter().enumerate().for_each(|(n, a)| b.set_album(None, Some(album(a, n))));
    })
    .unwrap();
    f.go(Place::Albums(None));
    wait(&mut h, &mut f);
    save(&h, "albums.rgba");
    f.go(Place::Albums(Some("Hurricane Ridge".into())));
    wait(&mut h, &mut f);
    save(&h, "album.rgba");
    f.make_album(Some("Hurricane Ridge"));
    wait(&mut h, &mut f);
    save(&h, "making.rgba");
    f.pics.making = None;
    f.go(Place::Pictures);
    wait(&mut h, &mut f);
    // The arrow key goes on from the first one.
    send(&mut h, &mut f, &[Event::Key(Key::Right), Event::Key(Key::Right)]);
    wait(&mut h, &mut f);
    save(&h, "pictures2.rgba");
    let one = f.chosen.first().unwrap().clone();
    // Enter fills the screen, and Escape comes back to the picture that was seen last.
    send(&mut h, &mut f, &[Event::Key(Key::Enter)]);
    assert!(!f.pics.show.as_ref().unwrap().plays);
    send(&mut h, &mut f, &[Event::Key(Key::Right), Event::PointerMoved(vec2(400.0, 300.0))]);
    wait(&mut h, &mut f);
    save(&h, "show.rgba");
    let at = f.pics.show.as_ref().unwrap().at;
    send(&mut h, &mut f, &[Event::Key(Key::Space)]);
    (0..150).for_each(|_| h.step(&mut f, 0.04, &[]));
    assert_ne!(f.pics.show.as_ref().unwrap().at, at, "the slide show goes on by itself");
    send(&mut h, &mut f, &[Event::Key(Key::Left), Event::Key(Key::Left), Event::Key(Key::Escape)]);
    assert!(f.pics.show.is_none());
    assert_eq!(f.chosen.len(), 1);
    assert_eq!(f.chosen.first(), Some(&one));
    f.pics.span = files::rolls::Span::Month;
    f.pics.preview = false;
    f.go(Place::Pictures);
    wait(&mut h, &mut f);
    save(&h, "pictures3.rgba");
}

#[test]
fn albums_are_found() {
    use files::rolls::rolls;
    use shelf::{By, DAY, Entry, Filter, Kind, day};
    let at = |path: &str, taken: u64, size: u64| {
        let path = PathBuf::from(path);
        Entry { name: path.file_name().unwrap().to_string_lossy().into(), kind: Kind::of(path.to_str().unwrap()), path, size, changed: 0, taken }
    };
    let now = day(2026, 5, 20) * DAY + 5;
    let d = |m, n| day(2026, m, n) * DAY;
    let all = [
        at("C:\\P\\Ridge\\b.jpg", d(5, 3), 10), at("C:\\P\\Ridge\\a.jpg", d(5, 2), 10), at("C:\\P\\Ridge\\walk.mp4", d(5, 4), 10), at("C:\\P\\Today\\c.jpg", now, 1),
        at("C:\\P\\loose.jpg", d(1, 9), 1), at("C:\\P\\Old\\Ridge\\d.jpg", day(2024, 7, 1) * DAY, 99),
    ];
    let mut book = notes::Book::default();
    book.set_album(None, Some(notes::Album { name: "Best of".into(), files: [0usize, 4, 1].map(|i| all[i].path.clone()).into() }));
    book.set_album(None, Some(notes::Album { name: "Gone".into(), files: vec!["C:\\P\\gone.jpg".into()] }));
    let show = |f: &Filter, sort| {
        let name = |p: &std::path::Path| p.file_name().unwrap().to_string_lossy().into_owned();
        rolls(&all, f, sort, &book, now, name).into_iter().map(|(w, r)| (w, r.into_iter().map(|r| (r.name, r.files)).collect::<Vec<_>>())).collect::<Vec<_>>()
    };
    let s = |t: &str| t.to_string();
    let every = [
        (s("Today"), vec![(s("Today"), vec![3])]),
        // The pictures of an album stay in the order that the user gave them.
        (s("Earlier this month"), vec![(s("Ridge"), vec![1, 0, 2]), (s("Best of"), vec![0, 4, 1])]),
        (s("Earlier this year"), vec![(s("P"), vec![4])]),
        (s("2024"), vec![(s("Ridge"), vec![5])]),
    ];
    assert_eq!(show(&Filter::default(), By::Date), every);
    let names = |f: &Filter, sort| show(f, sort).into_iter().flat_map(|b| b.1).map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(names(&Filter::default(), By::Name), ["Today", "Best of", "Ridge", "P", "Ridge"]);
    assert_eq!(show(&Filter { kind: Some(Kind::Video), ..Default::default() }, By::Date), [(s("Earlier this month"), vec![(s("Ridge"), vec![2])])]);
}

#[test]
#[ignore = "needs a graphics card"]
fn pictures_by_album() {
    use files::rolls::Span;
    use files::{Files, Place};
    use rust_glass::input::{Event, Key, Modifiers};
    let demo = Demo::new("use albums");
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let pictures = demo.0.join("Pictures");
    std::fs::create_dir_all(demo.0.join("Videos")).unwrap();
    let real = std::env::var("DEMO").ok().map(|d| {
        let mut all = Vec::new();
        shelf::search(vec![d.replace('/', "\\").into()], |e| e.kind == shelf::Kind::Picture, 40, |more| {
            all.extend(more.into_iter().map(|e| e.path));
            true
        });
        all
    });
    let now = std::time::SystemTime::now();
    let mut n = 0;
    for (name, count, days) in [("Andrew and Gina", 3, 9), ("Baby Ho-down", 2, 12), ("Patriotic Pics", 5, 10), ("First haircut", 1, 0), ("Halloween", 4, 500), ("Maine", 2, 510), ("A very long name for a folder", 1, 520)] {
        let folder = pictures.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for i in 0..count {
            let to = folder.join(format!("{i}.jpg"));
            match real.as_ref().filter(|r| !r.is_empty()) {
                Some(r) => _ = std::fs::copy(&r[n % r.len()], &to).unwrap(),
                None => std::fs::write(&to, photo("2026:05:05 10:30:00")).unwrap(),
            }
            std::fs::File::options().write(true).open(&to).unwrap().set_modified(now - Duration::from_secs(86400 * days)).unwrap();
            n += 1;
        }
    }
    notes::edit(|b| {
        b.set_album(None, Some(notes::Album { name: "Our best".into(), files: vec![pictures.join("Halloween\\1.jpg"), pictures.join("Maine\\0.jpg")] }));
        b.set(&pictures.join("Patriotic Pics\\0.jpg"), notes::Note { keywords: vec!["Vacation".into(), "Family Trips".into()], comment: String::new() });
    })
    .unwrap();
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = Files::new(Place::Pictures);
    f.places = vec![(pictures.clone(), "my Pictures"), (demo.0.join("Videos"), "my Videos")];
    f.setup(&mut h.ctx);
    let wait = |h: &mut Headless, f: &mut Files| {
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(40));
            h.step(f, 0.04, &[]);
        }
    };
    let send = |h: &mut Headless, f: &mut Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 1.0 / 60.0, std::slice::from_ref(e)));
        (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
    };
    wait(&mut h, &mut f);
    h.ctx.set_accessibility(true);
    send(&mut h, &mut f, &[]);
    let at = |h: &Headless, name: &str| h.ctx.access_nodes().iter().rfind(|n| n.label.starts_with(name)).unwrap_or_else(|| panic!("no {name}")).rect.center();
    let click = |h: &mut Headless, f: &mut Files, name: &str| {
        let p = at(h, name);
        send(h, f, &[Event::PointerMoved(p), Event::PointerDown, Event::PointerUp]);
    };
    click(&mut h, &mut f, "Group by day");
    run_for(&mut h, &mut f, 0.5);
    click(&mut h, &mut f, "by album");
    assert_eq!(f.pics.span, Span::Album);
    wait(&mut h, &mut f);
    save(&h, "rolls0.rgba");
    let count: usize = f.pics.rolls.iter().map(|b| b.1.len()).sum();
    assert_eq!(count, 8, "seven folders and an album");
    // The keys choose one, and what can't be seen is never chosen.
    let patriotic = Place::Shots(pictures.join("Patriotic Pics"));
    for _ in 0..8 {
        if f.pics.roll.as_ref() != Some(&patriotic) {
            send(&mut h, &mut f, &[Event::Key(Key::Right)]);
        }
    }
    assert_eq!(f.pics.roll, Some(patriotic.clone()));
    send(&mut h, &mut f, &[Event::Modifiers(Modifiers { command: true, ctrl: true, ..Default::default() }), Event::Key(Key::Char('a')), Event::Modifiers(Default::default())]);
    assert!(f.chosen.is_empty());
    wait(&mut h, &mut f);
    assert!(f.pics.stands.1.is_some());
    save(&h, "rolls1.rgba");
    // Enter opens it with only its pictures, and Backspace comes back to the folders.
    send(&mut h, &mut f, &[Event::Key(Key::Enter)]);
    assert_eq!(f.place, patriotic);
    wait(&mut h, &mut f);
    assert_eq!((f.title(), f.pics.rolls.iter().flat_map(|b| &b.1).map(|r| r.files.len()).sum::<usize>(), f.pics.rolls.iter().map(|b| b.1.len()).sum::<usize>()), ("Patriotic Pics".into(), 5, 1));
    save(&h, "rolls2.rgba");
    send(&mut h, &mut f, &[Event::Key(Key::Backspace)]);
    wait(&mut h, &mut f);
    assert_eq!((&f.place, f.pics.rolls.iter().map(|b| b.1.len()).sum::<usize>()), (&Place::Pictures, 8));
    // A click chooses, a click beside them doesn't any more, and a double click opens.
    click(&mut h, &mut f, "Maine");
    assert_eq!(f.pics.roll, Some(Place::Shots(pictures.join("Maine"))));
    let beside = vec2(820.0, at(&h, "Maine").y);
    send(&mut h, &mut f, &[Event::PointerMoved(beside), Event::PointerDown, Event::PointerUp]);
    assert_eq!(f.pics.roll, None);
    run_for(&mut h, &mut f, 1.0);
    let p = at(&h, "Our best");
    send(&mut h, &mut f, &[Event::PointerMoved(p), Event::PointerDown, Event::PointerUp, Event::PointerDown, Event::PointerUp]);
    assert_eq!(f.place, Place::Albums(Some("Our best".into())));
    send(&mut h, &mut f, &[Event::Key(Key::Backspace)]);
    wait(&mut h, &mut f);
    // Another folder comes while the page is open. It is in one that keeps its own pictures.
    std::fs::create_dir_all(pictures.join("Patriotic Pics\\New one")).unwrap();
    std::fs::write(pictures.join("Patriotic Pics\\New one\\a.jpg"), photo("2026:05:05 10:30:00")).unwrap();
    wait(&mut h, &mut f);
    wait(&mut h, &mut f);
    assert_eq!(f.pics.rolls.iter().map(|b| b.1.len()).sum::<usize>(), 9);
    f.go(patriotic);
    wait(&mut h, &mut f);
    assert_eq!(f.pics.rolls.iter().flat_map(|b| &b.1).map(|r| r.files.len()).collect::<Vec<_>>(), [5]);
}

#[test]
#[ignore = "needs a graphics card"]
fn tasks_can_be_folded() {
    use files::{Files, Place};
    use rust_glass::input::Event;
    let demo = Demo::new("fold");
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    for (n, (place, key)) in [
        (Place::Folder(demo.0.clone()), ("view ", "tasks")),
        (Place::Documents, ("document ", "activities")),
        (Place::Pictures, ("enjoy ", "pictures")),
        (Place::Music, ("enjoy ", "music")),
        (Place::Contacts, ("people ", "tasks")),
        (Place::Panel, ("control ", "tasks")),
        (Place::Programs(None), ("program ", "tasks")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut f = Files::new(place);
        f.places = ["Documents", "Pictures", "Videos", "Music"].iter().zip(["my Documents", "my Pictures", "my Videos", "my Music"]).map(|(d, n)| (demo.0.join(d), n)).collect();
        f.places.iter().for_each(|p| std::fs::create_dir_all(&p.0).unwrap());
        f.setup(&mut h.ctx);
        f.still = false;
        let run = |h: &mut Headless, f: &mut Files, frames: usize| (0..frames).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
        run(&mut h, &mut f, 60);
        save(&h, &format!("fold{n}.rgba"));
        assert!(f.folds.is_empty());
        // The arrow beside the first heading.
        let click = [Event::PointerMoved(vec2(33.0, 166.0)), Event::PointerDown, Event::PointerUp];
        click.iter().for_each(|e| h.step(&mut f, 1.0 / 60.0, std::slice::from_ref(e)));
        assert!(f.folds.contains(&key), "{key:?}: {:?}", f.folds);
        run(&mut h, &mut f, 6);
        if n == 0 {
            save(&h, "fold-half.rgba");
        }
        run(&mut h, &mut f, 60);
        save(&h, &format!("folded{n}.rgba"));
        click.iter().for_each(|e| h.step(&mut f, 1.0 / 60.0, std::slice::from_ref(e)));
        assert!(f.folds.is_empty());
        run(&mut h, &mut f, 60);
        save(&h, &format!("fold-again{n}.rgba"));
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn pictures_can_be_used() {
    use files::{Files, Place};
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("use pictures");
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let ridge = demo.0.join("Pictures\\Ridge");
    std::fs::create_dir_all(&ridge).unwrap();
    std::fs::create_dir_all(demo.0.join("Videos")).unwrap();
    for (n, day) in ["05", "05", "11", "02"].iter().enumerate() {
        std::fs::write(ridge.join(format!("{n}.jpg")), photo(&format!("2026:05:{day} 0{n}:30:00"))).unwrap();
    }
    std::fs::write(ridge.join("notes.txt"), "not a picture").unwrap();
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = Files::new(Place::Pictures);
    f.places = vec![(demo.0.join("Pictures"), "my Pictures"), (demo.0.join("Videos"), "my Videos")];
    f.setup(&mut h.ctx);
    let wait = |h: &mut Headless, f: &mut Files| {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(40));
            h.step(f, 0.04, &[]);
        }
    };
    let send = |h: &mut Headless, f: &mut Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 1.0 / 60.0, std::slice::from_ref(e)));
        (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
    };
    let click = |x, y| [Event::PointerMoved(vec2(x, y)), Event::PointerDown, Event::PointerUp];
    let names = |f: &Files| f.chosen.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
    wait(&mut h, &mut f);
    let all = |h: &mut Headless, f: &mut Files| {
        f.chosen.clear();
        // Ctrl+A chooses what the page shows.
        send(h, f, &[Event::Modifiers(rust_glass::input::Modifiers { command: true, ctrl: true, ..Default::default() }), Event::Key(Key::Char('a')), Event::Modifiers(Default::default())]);
        names(f)
    };
    assert_eq!(all(&mut h, &mut f), ["0.jpg", "1.jpg", "2.jpg", "3.jpg"]);
    // The fifth of May in the calendar, and once more to see everything.
    send(&mut h, &mut f, &click(73.0, 471.0));
    assert_eq!(f.filter.when, shelf::When::Day(shelf::day(2026, 5, 5)));
    assert_eq!(all(&mut h, &mut f), ["0.jpg", "1.jpg"]);
    send(&mut h, &mut f, &click(73.0, 471.0));
    assert_eq!(all(&mut h, &mut f).len(), 4);
    // The newest first, so the arrow goes from the 11th to the 5th. When that one is gone, the next takes its place.
    send(&mut h, &mut f, &[Event::Key(Key::Home)]);
    wait(&mut h, &mut f);
    send(&mut h, &mut f, &click(350.0, 431.0));
    assert_eq!(names(&f), ["0.jpg"]);
    std::fs::remove_file(ridge.join("0.jpg")).unwrap();
    wait(&mut h, &mut f);
    assert!(f.chosen.is_empty());
    send(&mut h, &mut f, &click(350.0, 431.0));
    assert_eq!(names(&f), ["3.jpg"]);
}

#[test]
fn documents_by_project() {
    use shelf::{By, DAY, Filter, Kind, projects};
    let mut all = [
        file("Trip\\2024\\Plan.txt", 10, JUNE - DAY),
        file("Loose.txt", 10, JUNE - 9 * DAY),
        file("Trip\\Budget.xlsx", 10, JUNE),
        file("letters\\To Ann.docx", 10, JUNE - 2 * DAY),
    ];
    all.iter_mut().for_each(|e| e.name = e.path.file_name().unwrap().to_string_lossy().into());
    let show = |f: &Filter, group, sort| projects(&all, f, "C:\\x".as_ref(), group, sort, JUNE).into_iter().map(|g| (g.what, g.files)).collect::<Vec<_>>();
    let s = |w: &str| w.to_string();
    let any = Filter::default();
    // Loose ones first, then as in the alphabet, and the newest first in each.
    assert_eq!(show(&any, By::Folder, By::Date), [(s("my Documents"), vec![1]), (s("letters"), vec![3]), (s("Trip"), vec![2, 0])]);
    assert_eq!(show(&any, By::Kind, By::Name), [(s("documents"), vec![1, 0, 3]), (s("spreadsheet"), vec![2])]);
    // Words may be in the name of any folder, but not of those that my Documents is in.
    assert_eq!(show(&Filter { text: "trip 2024".into(), ..any.clone() }, By::Folder, By::Date), [(s("Trip"), vec![0])]);
    assert_eq!(show(&Filter { text: "x\\".into(), ..any.clone() }, By::Folder, By::Date), []);
    assert_eq!(show(&Filter { kind: Some(Kind::Spreadsheet), ..any }, By::Folder, By::Date), [(s("Trip"), vec![2])]);
}

#[test]
fn texts_fit_on_a_page() {
    use files::documents::page;
    assert!(page(b"").lines.is_empty() && page(b" \r\n\r\n").lines.is_empty());
    assert_eq!(page(b"\xef\xbb\xbfOne\r\n\r\n\tTwo\x07").text, "One\n\n    Two\n");
    assert_eq!(page(b"\xff\xfeH\0i\0").text, "Hi\n");
    assert_eq!(page(b"\xfe\xff\0H\0i").text, "Hi\n");
    // Between words, and in a word that is longer than the page is wide. A letter may be cut in the middle at the end.
    let long = page(format!("{} {}", "word ".repeat(20), "x".repeat(150)).as_bytes());
    assert!(long.lines.iter().all(|l| *l <= 1.0) && long.text.starts_with("word word"));
    assert_eq!(long.text.matches('x').count(), 150);
    assert_eq!(long.text.matches("word").count(), 20);
    assert_eq!(page("line\n".repeat(500).as_bytes()).lines.len(), 29);
    page(&"\u{e9}".repeat(20).as_bytes()[..39]);
}

/// Projects with documents, whose dates are set so that the order is always the same.
fn documents_page(demo: &Demo) -> (Headless, files::Files) {
    let root = demo.0.join("Documents");
    let letter = "Dear Ann,\n\nthank you for the long letter from the coast. We read it twice, and the children have been asking about the lighthouse ever since.\n\nThe garden is nearly finished. The two apple trees that you gave us stand at the south wall, and the smaller one already has a few leaves. If the weather holds, we will build the bench next week.\n\nWill you come in May? The room under the roof is free, and the train stops here again since the bridge has been repaired.\n\nWith love from all of us,\nTom\n";
    let list = "Packing list\n============\n\n- tent and poles\n- two sleeping bags\n- stove, gas, matches\n- map of the ridge\n- rain jackets\n- first aid kit\n- camera and charger\n\nDay 1  Drive to the trailhead\nDay 2  Ridge walk, 14 km\nDay 3  Lake and back\n";
    let files = [
        ("Reading list.txt", list), ("House notes.txt", letter), ("Garden\\Trees and beds.txt", letter), ("Garden\\Costs.xlsx", "x"),
        ("Letters\\To Ann.txt", letter), ("Letters\\To the landlord.docx", "x"), ("Letters\\2024\\Old letter.txt", letter),
        ("Trip to the ridge\\Packing.txt", list), ("Trip to the ridge\\Slides.pptx", "x"), ("Trip to the ridge\\Route.md", list),
        ("Trip to the ridge\\A.txt", list), ("Trip to the ridge\\B.txt", letter), ("Trip to the ridge\\C.txt", list), ("Trip to the ridge\\D.txt", letter),
        ("Trip to the ridge\\E.txt", list), ("Trip to the ridge\\F.txt", letter), ("Trip to the ridge\\photo.jpg", "not a document"),
    ];
    for (n, (name, text)) in files.into_iter().enumerate() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text.repeat(1 + n % 3)).unwrap();
        let time = std::time::SystemTime::now() - Duration::from_secs(86400 * (n as u64 + 1));
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    }
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = files::Files::new(files::Place::Documents);
    f.places = vec![(root, "my Documents")];
    f.setup(&mut h.ctx);
    (h, f)
}

#[test]
#[ignore = "draws pictures of the page for documents"]
fn shot_documents() {
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("documents shot");
    let (mut h, mut f) = documents_page(&demo);
    run_for(&mut h, &mut f, 3.0);
    save(&h, "documents.rgba");
    h.step(&mut f, 0.04, &[Event::Key(Key::Right)]);
    h.step(&mut f, 0.04, &[Event::Key(Key::Right)]);
    run_for(&mut h, &mut f, 1.5);
    save(&h, "documents2.rgba");
    // The last group, which has more than one row.
    h.step(&mut f, 0.04, &[Event::Key(Key::End)]);
    run_for(&mut h, &mut f, 0.6);
    save(&h, "documents5.rgba");
    h.step(&mut f, 0.04, &[Event::Key(Key::Home)]);
    f.docs.preview = false;
    f.size = 110.0;
    run_for(&mut h, &mut f, 1.0);
    save(&h, "documents3.rgba");
    (f.size, f.details, f.docs.preview) = (50.0, true, true);
    run_for(&mut h, &mut f, 1.0);
    save(&h, "documents4.rgba");
    // The smallest window, and one that fills a screen.
    for (n, w, high, scale) in [(6, 560, 380, 1.0), (7, 1920, 1080, 1.0)] {
        let mut h = Headless::new(w, high, scale).unwrap();
        let mut f = files::Files::new(files::Place::Documents);
        f.places = vec![(demo.0.join("Documents"), "my Documents")];
        f.setup(&mut h.ctx);
        run_for(&mut h, &mut f, 1.5);
        save(&h, &format!("documents{n}.rgba"));
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn documents_can_be_used() {
    use rust_glass::input::{Event, Key, Modifiers};
    let demo = Demo::new("use documents");
    let (mut h, mut f) = documents_page(&demo);
    let root = demo.0.join("Documents");
    let press = |h: &mut Headless, f: &mut files::Files, keys: &[Key]| {
        keys.iter().for_each(|k| h.step(f, 1.0 / 60.0, &[Event::Key(*k)]));
        (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
    };
    let all = |h: &mut Headless, f: &mut files::Files| {
        f.chosen.clear();
        h.step(f, 0.02, &[Event::Modifiers(Modifiers { command: true, ctrl: true, ..Default::default() })]);
        press(h, f, &[Key::Char('a')]);
        h.step(f, 0.02, &[Event::Modifiers(Default::default())]);
        f.chosen.len()
    };
    run_for(&mut h, &mut f, 2.0);
    // One row of the trip, which has nine, so what can't be seen is not chosen.
    let row = f.docs.row;
    assert!((5..9).contains(&row), "{row}");
    assert_eq!(all(&mut h, &mut f), 7 + row);
    // The arrow of the preview goes on to one that is hidden, and opens its group.
    f.chosen.clear();
    press(&mut h, &mut f, &[Key::End]);
    let last = f.chosen.first().unwrap().clone();
    click_at(&mut h, &mut f, 203.0, 164.0, 1);
    assert_eq!(f.chosen.len(), 1);
    assert_ne!(f.chosen.first(), Some(&last));
    assert_eq!(all(&mut h, &mut f), 16);
    // Words in the name of a folder.
    f.filter.text = "letters 2024".into();
    f.read();
    run_for(&mut h, &mut f, 1.0);
    assert_eq!(all(&mut h, &mut f), 1);
    // A new document shows everything again and waits for its name.
    f.chosen.clear();
    click_at(&mut h, &mut f, 90.0, 189.0, 1);
    run_for(&mut h, &mut f, 2.0);
    assert!(root.join("New Document.txt").is_file());
    assert_eq!(f.filter, shelf::Filter::default());
    assert_eq!(f.chosen.iter().collect::<Vec<_>>(), [&root.join("New Document.txt")]);
    h.step(&mut f, 0.04, &[Event::Text("Plan".into())]);
    press(&mut h, &mut f, &[Key::Enter]);
    run_for(&mut h, &mut f, 1.5);
    assert!(root.join("Plan.txt").is_file() && !root.join("New Document.txt").exists());
    // What is written elsewhere is seen here.
    std::fs::write(root.join("Plan.txt"), "Something new").unwrap();
    run_for(&mut h, &mut f, 1.5);
    assert_eq!(f.docs.pages.lock().unwrap()[&root.join("Plan.txt")].1.text, "Something new\n");
}

/// A window with the page for music, whose folder is `root`.
fn music_page(root: &std::path::Path) -> (Headless, files::Files) {
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = files::Files::new(files::Place::Music);
    f.places = vec![(root.to_path_buf(), "my Music")];
    f.setup(&mut h.ctx);
    (h, f)
}

fn run_for(h: &mut Headless, f: &mut impl App, seconds: f32) {
    for _ in 0..(seconds * 25.0) as usize {
        std::thread::sleep(Duration::from_millis(40));
        h.step(f, 0.04, &[]);
    }
}

fn click_at(h: &mut Headless, f: &mut impl App, x: f32, y: f32, times: usize) {
    use rust_glass::input::Event;
    h.step(f, 1.0 / 60.0, &[Event::PointerMoved(vec2(x, y))]);
    for _ in 0..times {
        h.step(f, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(f, 1.0 / 60.0, &[Event::PointerUp]);
    }
    (0..3).for_each(|_| h.step(f, 1.0 / 60.0, &[]));
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_music() {
    let demo = Demo::new("music shot");
    let root = std::env::var_os("DEMO").map_or(demo.0.clone(), |d| PathBuf::from(d.to_string_lossy().replace('/', "\\")).join("Music"));
    let (mut h, mut f) = music_page(&root);
    run_for(&mut h, &mut f, 3.0);
    save(&h, "music.rgba");
    click_at(&mut h, &mut f, 208.0, 415.0, 1);
    run_for(&mut h, &mut f, 1.5);
    save(&h, "music2.rgba");
    f.tunes.view = songs::View::Songs;
    f.tunes.group = Some(songs::Order::Artist);
    f.chosen.clear();
    f.read();
    run_for(&mut h, &mut f, 1.0);
    save(&h, "music3.rgba");
}

/// Each tone moves the bar it belongs to, and silence moves none.
#[test]
fn tones_have_their_bars() {
    use spectrum::{BARS, bars};
    let tone = |hz: f32| -> Vec<f32> { (0..2048).map(|i| (std::f32::consts::TAU * hz * i as f32 / 44100.0).sin()).collect() };
    assert_eq!(bars(&vec![0.0; 2048], 44100.0), [0; BARS]);
    // Too few samples at the end, and a file with a low rate, whose high bars have no tones.
    bars(&[0.5; 3], 8000.0);
    for hz in [220.0, 1000.0, 6000.0] {
        let all = bars(&tone(hz), 44100.0);
        let most = (0..BARS).max_by_key(|i| all[*i]).unwrap() as f32;
        let wanted = (hz / 50.0f32).log(280.0) * BARS as f32;
        assert!((most - wanted).abs() < 2.5, "{hz} is at {most} and not at {wanted}");
    }
}

/// A click on the dial means the place where the needle then points.
#[test]
fn dial_and_needle_agree() {
    for part in [0.0, 0.2, 0.5, 0.77, 1.0] {
        let at = media::PIVOT + media::needle(part) * 100.0;
        assert!((media::part_at(at) - part).abs() < 0.002, "{part}");
    }
}

/// The small player with a song of the demo, which plays without a sound.
#[test]
#[ignore = "needs a graphics card and the demo songs"]
fn shot_player() {
    use rust_glass::input::{Event, Key};
    let root = PathBuf::from(std::env::var("SHOTS").expect("a folder with some songs in tunes").replace('/', "\\")).join("tunes");
    let mut songs: Vec<PathBuf> = root.read_dir().unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "mp3")).collect();
    songs.sort();
    let mut h = Headless::new(716, 566, 2.0).unwrap();
    let mut m = media::Media::new(None);
    m.waits = songs.into_iter().map(|path| player::Track { path, ..Default::default() }).collect();
    m.volume = 0.0;
    App::setup(&mut m, &mut h.ctx);
    let run = |h: &mut Headless, m: &mut media::Media, seconds: f32| {
        for _ in 0..(seconds * 30.0) as usize {
            std::thread::sleep(Duration::from_millis(33));
            h.step(m, 1.0 / 30.0, &[]);
        }
    };
    run(&mut h, &mut m, 1.0);
    save(&h, "player.rgba");
    let p = vec2(101.0, 214.0);
    click_at(&mut h, &mut m, p.x, p.y, 1);
    run(&mut h, &mut m, 2.5);
    let first = m.track().unwrap();
    assert!(!first.title.is_empty() && m.player.as_ref().unwrap().plays(), "{first:?} {:?}", m.player.as_ref().unwrap().error());
    let length = m.player.as_ref().unwrap().time().1;
    // The whole song was read ahead.
    let read = m.heard.lock().unwrap().len() as f32 / spectrum::RATE as f32;
    assert!((read - length).abs() < 0.5, "{read} of {length}");
    assert!(m.level.iter().any(|l| *l > 0.1), "the bars don't move");
    save(&h, "player1.rgba");
    // A click on the dial goes there.
    let p = vec2(43.0 + 127.0, 41.0 + 60.0);
    click_at(&mut h, &mut m, p.x, p.y, 1);
    run(&mut h, &mut m, 0.8);
    let at = m.player.as_ref().unwrap().time().0;
    assert!((at - length / 2.0).abs() < length * 0.05 + 1.5, "{at} of {length}");
    // Next, by the button, and the volume by the keys without making it loud.
    let p = vec2(239.0, 214.0);
    click_at(&mut h, &mut m, p.x, p.y, 1);
    run(&mut h, &mut m, 1.5);
    assert!(m.track().unwrap().path != first.path);
    save(&h, "player2.rgba");
    let p = vec2(127.5, 214.0);
    click_at(&mut h, &mut m, p.x, p.y, 1);
    run(&mut h, &mut m, 1.0);
    let p = m.player.as_ref().unwrap();
    assert!(!p.plays() && p.time().0 < 0.3, "{:?}", p.time());
    // Now it is still, the knob can be heard by nobody.
    h.step(&mut m, 0.03, &[Event::Key(Key::Up)]);
    assert!((m.volume - 0.05).abs() < 0.001);
    m.volume = 0.7;
    run(&mut h, &mut m, 1.5);
    assert!(m.level.iter().all(|l| *l <= 0.0));
    save(&h, "player3.rgba");
}

/// Songs that sound alike are near each other, and an album doesn't fill the list.
#[test]
fn alike_songs_are_found() {
    use sounds::{Mood, Scale, Sound, Sounds, alike};
    use spectrum::BARS;
    // Loud with a beat or soft without one, and with high or low tones.
    let sound = |lively: bool, bright: bool, n: u8| {
        let bar = |t: usize, i: usize| {
            let on = if bright { i > BARS / 2 } else { i < BARS / 2 };
            if !on { 0 } else if lively { if t % 15 == 0 { 230 - n } else { 120 + n } } else { 60 + n }
        };
        Sound::of(&(0..300).map(|t| std::array::from_fn(|i| bar(t, i))).collect::<Vec<_>>()).unwrap()
    };
    assert!(Sound::of(&[]).is_none());
    // Silence is a sound like any other.
    let quiet = Sound::of(&[[0; BARS]; 50]).unwrap();
    let mut songs = Vec::new();
    let mut heard = Sounds::new();
    for n in 0..16u8 {
        let path = PathBuf::from(format!("C:\\m\\{n}.mp3"));
        let album = format!("Album {}", n / 8);
        songs.push((shelf::Entry { path: path.clone(), name: String::new(), kind: shelf::Kind::Music, size: 0, changed: 1, taken: 0 }, songs::Info { album, ..Default::default() }));
        heard.insert(path, (1, Some(sound(n % 2 == 0, n / 2 % 2 == 0, n))));
    }
    let scale = Scale::of(heard.values().filter_map(|s| s.1.as_ref()));
    let moods: Vec<Mood> = (0..4).map(|n| scale.mood(heard[&songs[n].0.path].1.as_ref().unwrap())).collect();
    assert_eq!(moods, [Mood::Upbeat, Mood::Dreamy, Mood::Intense, Mood::Mellow]);
    let all: Vec<usize> = (0..16).collect();
    let near = alike(&songs, &heard, &[0], &all);
    assert_eq!(near.len(), 15);
    let mut first = near[..3].to_vec();
    first.sort();
    assert_eq!(first, [4, 8, 12]);
    // What wasn't heard, or is silent, breaks nothing.
    heard.insert(songs[3].0.path.clone(), (1, None));
    heard.insert(songs[5].0.path.clone(), (1, Some(quiet)));
    assert_eq!(alike(&songs, &heard, &[3], &all).len(), 15);
    assert!(alike(&songs, &Sounds::new(), &[], &[]).is_empty());
    // As it is remembered.
    let back = sounds::parse(&(sounds::write(&heard) + "x\t1 2\tC:\\bad.mp3\n5\tNaN\tC:\\bad.mp3\n"));
    assert_eq!(back.len(), 15);
    let again = alike(&songs, &back, &[0], &all);
    assert_eq!(again[..2], alike(&songs, &heard, &[0], &all)[..2]);
}

/// What the databases of the web answer becomes songs like those of my Music.
#[test]
fn the_web_knows_alike_music() {
    use online::{Who, albums, choose, place};
    let id = |n: u32| format!("{n:08}-0000-4000-8000-000000000000");
    let near = serde_json::json!([{ "artist_mbid": id(2) }, { "artist_mbid": id(3) }]);
    let songs = |a: u32| serde_json::json!([{ "recording_mbid": id(a * 10) }, { "recording_mbid": id(a * 10 + 1) }]);
    let known = serde_json::json!({ id(1): songs(1), id(3): songs(3), id(4): [], id(2): songs(2), "x\\..": songs(5) });
    let wanted = choose(&id(1), &near, &known);
    // Not the artist, and the nearest first, each once before the second songs.
    assert_eq!(wanted.iter().map(|w| w.1.clone()).collect::<Vec<_>>(), [id(20), id(30), id(21), id(31)]);
    let song = |title: &str, by: &str, album: u32, long: Option<u32>| serde_json::json!({ "recording": { "name": title, "length": long }, "artist": { "name": by }, "release": { "name": format!("Album {album}"), "release_group_mbid": id(album) } });
    let found = serde_json::json!({ id(30): song("Three", "C", 7, None), id(20): song("Two", "B", 6, Some(185_000)), id(21): { "recording": { "name": "No album" } } });
    let all = albums(&wanted, &found);
    assert_eq!(all.iter().map(|a| (a.1.title.as_str(), a.1.artist.as_str(), a.1.album.as_str(), a.1.length)).collect::<Vec<_>>(), [("Two", "B", "Album 6", 185), ("Three", "C", "Album 7", 0)]);
    let several = serde_json::json!([{ "artist_credit_name": "Guns & Others", "recording_mbid": id(8) }, { "artist_credit_name": "Guns N\u{2019} Roses", "recording_mbid": id(9) }]);
    assert_eq!(online::by("guns n' roses", &several), Some(id(9)));
    assert_eq!(online::by("nobody", &several), None);
    assert_eq!(place(&all[0].0.path), Some((id(2), id(6))));
    assert_eq!(Who::of(&all[0]), Some(Who::Id(id(2))));
    let song = |artist: &str| Who::of(&(shelf::Entry { path: "C:\\a.mp3".into(), ..all[0].0.clone() }, songs::Info { artist: artist.into(), ..Default::default() }));
    assert_eq!(song("The Band feat. Someone; Else"), Some(Who::Name("the band".into())));
    assert_eq!(song(" "), None);
    let archive = |url| online::archive(url);
    assert_eq!(archive("http://ia800.us.archive.org/a.jpg").as_deref(), Some("https://ia800.us.archive.org/a.jpg"));
    assert!(["https://evil-archive.org/a", "https://archive.org.evil.com/a", "https://archive.org@evil.com/a", "/a", "file:///a"].into_iter().all(|u| archive(u).is_none()));
    // Nonsense is nothing.
    let none = serde_json::json!({ "error": "busy" });
    assert!(choose(&id(1), &none, &none).is_empty() && albums(&wanted, &none).is_empty());
}

/// The same page with what the web answers for a well-known artist.
#[test]
#[ignore = "asks the web, sets APPDATA for its process, and needs a graphics card and songs in SHOTS/mix"]
fn shot_online() {
    use files::alike::Do;
    let demo = Demo::new("online");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("own")) };
    let music = demo.0.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let mix = PathBuf::from(std::env::var("SHOTS").unwrap()).join("mix").join("Glass Harbour");
    for n in 1..3 {
        std::fs::copy(mix.join(format!("0{n} Song 1-{n}.mp3")), music.join(format!("{n}.mp3"))).unwrap();
    }
    let start = std::time::Instant::now();
    let all = online::look(&online::Who::Name("nina hagen".into())).unwrap();
    println!("{} songs in {:.1} s", all.len(), start.elapsed().as_secs_f32());
    assert!(all.len() > 20);
    let (mut h, mut f) = music_page(&music);
    run_for(&mut h, &mut f, 1.5);
    f.alike_act(Do::Open);
    f.alike_act(Do::Online);
    let home = f.tunes.like.middle.clone();
    run_for(&mut h, &mut f, 1.0);
    let who = f.tunes.like.asked.keys().next().unwrap().clone();
    assert_eq!(who, online::Who::Name("glass harbour".into()));
    save(&h, "online1.rgba");
    let next = online::Who::of(&all[1]).unwrap();
    f.take_online(who.clone(), Err("the server is too busy".into()));
    f.alike_act(Do::Online);
    assert_eq!(f.tunes.like.asked[&who], None);
    f.take_online(who, Ok(all.clone()));
    let albums: std::collections::BTreeSet<String> = all.iter().map(|s| online::place(&s.0.path).unwrap().1).collect();
    let albums: Vec<String> = albums.into_iter().collect();
    let mut covers = Vec::new();
    std::thread::scope(|s| {
        let parts: Vec<_> = albums.chunks(albums.len().div_ceil(4)).map(|part| s.spawn(move || part.iter().map(|a| (a.clone(), online::cover(a))).collect::<Vec<_>>())).collect();
        covers.extend(parts.into_iter().flat_map(|p| p.join().unwrap()));
    });
    println!("{} of {} covers after {:.1} s", covers.iter().filter(|c| c.1.is_some()).count(), covers.len(), start.elapsed().as_secs_f32());
    for (album, cover) in covers {
        f.take_cover(&mut h.ctx, album, cover);
    }
    run_for(&mut h, &mut f, 1.5);
    save(&h, "online2.rgba");
    // The files of the middle are all that can be played.
    assert_eq!(f.list_alike().len(), home.len());
    // One of the web in the middle, whose artist is asked for by number, and back.
    let album: Vec<PathBuf> = all.iter().filter(|s| online::place(&s.0.path) == online::place(&all[1].0.path)).map(|s| s.0.path.clone()).collect();
    f.alike_act(Do::Middle(album));
    run_for(&mut h, &mut f, 1.0);
    assert!(f.tunes.like.asked.contains_key(&next) && f.list_alike().is_empty());
    f.take_online(next, Ok(all[3..].to_vec()));
    run_for(&mut h, &mut f, 1.2);
    save(&h, "online3.rgba");
    f.alike_act(Do::From(songs::View::Songs));
    run_for(&mut h, &mut f, 0.5);
    assert_eq!(f.tunes.like.middle, home);
    assert!(!f.list_alike().is_empty());
}

/// The page "Soundslike" with a library that was made for this.
#[test]
#[ignore = "sets APPDATA for its process, and needs a graphics card and songs in SHOTS/mix"]
fn shot_alike() {
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("alike");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("own")) };
    let music = demo.0.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let mix = PathBuf::from(std::env::var("SHOTS").unwrap().replace('/', "\\")).join("mix");
    for album in mix.read_dir().unwrap() {
        let album = album.unwrap().path();
        std::fs::create_dir_all(music.join(album.file_name().unwrap())).unwrap();
        for song in album.read_dir().unwrap() {
            let song = song.unwrap().path();
            std::fs::copy(&song, music.join(song.strip_prefix(&mix).unwrap())).unwrap();
        }
    }
    let (mut h, mut f) = music_page(&music);
    run_for(&mut h, &mut f, 2.0);
    assert_eq!(f.tunes.lib.songs.len(), 48);
    f.alike_act(files::alike::Do::Open);
    let start = std::time::Instant::now();
    while start.elapsed().as_secs() < 40 && (f.tunes.like.hears.is_some() || f.tunes.sounds.len() < 48) {
        run_for(&mut h, &mut f, 0.2);
    }
    println!("heard {} songs in {:.1} s", f.tunes.sounds.len(), start.elapsed().as_secs_f32());
    assert!(f.tunes.sounds.values().all(|s| s.1.is_some()));
    run_for(&mut h, &mut f, 1.2);
    save(&h, "alike1.rgba");
    // Most of the nearest are of the same kind, which the albums tell.
    let kind = |f: &files::Files, i: usize| f.tunes.lib.songs[i].1.album.rsplit(' ').next().unwrap().to_string();
    let list = f.list_alike();
    let same = list[1..6].iter().filter(|i| kind(&f, **i) == kind(&f, list[0])).count();
    assert!(same >= 4, "{:?}", list.iter().map(|i| kind(&f, *i)).collect::<Vec<_>>());
    let time: u32 = list.iter().map(|i| f.tunes.lib.songs[*i].1.length).sum();
    assert!((3600..4900).contains(&time), "{time}");
    // A shorter list, and another one in the middle.
    let was = f.tunes.like.middle.clone();
    f.tunes.like.long.0 = 1800.0;
    let next = f.tunes.lib.songs[list[1]].0.path.clone();
    f.alike_act(files::alike::Do::Middle(vec![next.clone()]));
    run_for(&mut h, &mut f, 0.12);
    save(&h, "alike2.rgba");
    run_for(&mut h, &mut f, 1.2);
    assert!(f.tunes.like.middle != was && f.list_alike().len() < list.len());
    save(&h, "alike3.rgba");
    f.alike_act(files::alike::Do::Save);
    run_for(&mut h, &mut f, 0.4);
    save(&h, "alike4.rgba");
    let wanted: Vec<PathBuf> = f.list_alike().iter().map(|i| f.tunes.lib.songs[*i].0.path.clone()).collect();
    h.step(&mut f, 0.02, &[Event::Text(" 2".into())]);
    h.step(&mut f, 0.02, &[Event::Key(Key::Enter)]);
    run_for(&mut h, &mut f, 0.6);
    assert!(f.tunes.like.saving.is_none());
    let lists: Vec<PathBuf> = music.read_dir().unwrap().map(|e| e.unwrap().path()).filter(|p| songs::is_list(p)).collect();
    assert_eq!(lists.len(), 1, "{lists:?}");
    assert_eq!(songs::read_list(&lists[0]), wanted);
    println!("{}", lists[0].file_name().unwrap().display());
    save(&h, "alike5.rgba");
    // The library changes while another page is shown, and one goes back.
    f.go(files::Place::Music);
    run_for(&mut h, &mut f, 0.8);
    assert!(f.list_alike().is_empty());
    f.go(files::Place::Soundslike);
    run_for(&mut h, &mut f, 1.0);
    assert_eq!(f.list_alike().len(), wanted.len());
    // Told in songs.
    f.alike_act(files::alike::Do::Songs(true));
    assert_eq!(f.list_alike().len(), 20);
    // Each mood has some songs, and all together are all.
    f.music_act(files::music::Do::Show(songs::View::Songs));
    run_for(&mut h, &mut f, 1.0);
    let mut all = 0;
    for m in sounds::Mood::ALL {
        f.music_act(files::music::Do::Mood(Some(m)));
        let kinds: Vec<String> = (0..f.tunes.lib.songs.len()).map(|i| kind(&f, i)).collect();
        println!("{}: {kinds:?}", m.word());
        all += f.tunes.sets.len();
        assert!(!kinds.is_empty());
    }
    assert_eq!(all, 48);
    run_for(&mut h, &mut f, 0.5);
    save(&h, "alike6.rgba");
}

/// "Open Media Player" hands over what is wanted: all songs in their order, or the chosen one with those below it.
#[test]
#[ignore = "sets APPDATA for its process, and needs the demo songs"]
fn music_goes_to_the_player() {
    let demo = Demo::new("to player");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("own")) };
    let root = PathBuf::from(std::env::var("DEMO").expect("the demo folder in DEMO").replace('/', "\\")).join("Music");
    let (mut h, mut f) = music_page(&root);
    f.tunes.view = songs::View::Songs;
    f.read();
    run_for(&mut h, &mut f, 1.5);
    let all = f.tunes.sets.len();
    assert!(all > 20);
    // What it starts is this test program, for which these words mean nothing.
    f.music_act(files::music::Do::Small);
    let list = songs::read_list(&pins::file().with_file_name("playing.m3u8"));
    assert_eq!(list.len(), all);
    let one = list[0].clone();
    let m = media::Media::new(Some((list, 3, 0.0)));
    assert_eq!(m.track().unwrap().path, m.waits[3].path);
    // Nothing breaks with a list that is empty by now, or a number that is too large.
    assert!(media::Media::new(Some((Vec::new(), 5, 0.0))).track().is_none());
    assert!(media::Media::new(Some((vec![one], 5, f32::NAN))).track().is_some());
}

/// The slab as it comes, sways and turns to an album, and what the last pictures were made with.
#[test]
#[ignore = "needs a graphics card"]
fn shot_cube() {
    let demo = Demo::new("cube shot");
    let root = std::env::var_os("DEMO").map_or(demo.0.clone(), |d| PathBuf::from(d.to_string_lossy().replace('/', "\\")).join("Music"));
    let (mut h, mut f) = music_page(&root);
    // Until the songs are read and the shader is made, no time goes by.
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(30));
        h.step(&mut f, 0.0, &[]);
    }
    let film = |h: &mut Headless, f: &mut files::Files, name: &str, n: usize, dt: f64| {
        for i in 0..n {
            h.step(f, dt, &[]);
            save(h, &format!("cube-{name}{i:02}.rgba"));
            // Covers are read while the clock stands.
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    film(&mut h, &mut f, "a", 12, 0.12);
    film(&mut h, &mut f, "b", 6, 1.6);
    click_at(&mut h, &mut f, 208.0, 415.0, 1);
    std::thread::sleep(Duration::from_millis(400));
    film(&mut h, &mut f, "c", 12, 0.09);
    film(&mut h, &mut f, "d", 6, 1.6);
    println!("{:?}", h.info);
}

/// A second of silence.
fn silence(seconds: u32) -> Vec<u8> {
    let data = 8000 * seconds;
    let mut w = Vec::new();
    w.extend(b"RIFF");
    w.extend((36 + data).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend([8000u32, 8000].map(u32::to_le_bytes).concat());
    w.extend(b"\x01\0\x08\0data");
    w.extend(data.to_le_bytes());
    w.resize(w.len() + data as usize, 128);
    w
}

#[test]
#[ignore = "needs a graphics card and a loudspeaker"]
fn music_can_be_used() {
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("use music");
    // The history of the user is not touched.
    // SAFETY: nothing else runs yet, for this test has a process of its own.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let root = demo.0.join("Music");
    std::fs::create_dir_all(root.join("100% #1")).unwrap();
    for (name, seconds) in [("Alpha", 2), ("100% #1\\Beta \u{e9}", 60), ("Gamma", 60)] {
        std::fs::write(root.join(format!("{name}.wav")), silence(seconds)).unwrap();
    }
    std::fs::write(root.join("Broken.mp3"), "this is no song").unwrap();
    std::fs::write(root.join("notes.txt"), "not music").unwrap();
    let (mut h, mut f) = music_page(&root);
    run_for(&mut h, &mut f, 1.5);
    let names = |f: &files::Files| f.tunes.sets.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&f), ["Songs without an album"]);
    // "All songs" at the left, whose first one is played.
    let views = 347.0;
    click_at(&mut h, &mut f, 60.0, views + 3.0 * 19.0, 1);
    assert_eq!(f.tunes.view, songs::View::Songs);
    assert_eq!(names(&f), ["Alpha", "Beta \u{e9}", "Broken", "Gamma"]);
    let playing = |f: &files::Files| f.tunes.player.as_ref().and_then(|p| p.track()).map(|t| t.title);
    let send = |h: &mut Headless, f: &mut files::Files, k: Key| {
        h.step(f, 0.02, &[Event::Key(k)]);
        h.step(f, 0.02, &[]);
    };
    send(&mut h, &mut f, Key::Home);
    send(&mut h, &mut f, Key::Enter);
    run_for(&mut h, &mut f, 1.0);
    assert_eq!(playing(&f).as_deref(), Some("Alpha"));
    assert!(f.tunes.player.as_ref().unwrap().plays());
    // It ends and the next one begins. The one after that can't be played and is left out.
    run_for(&mut h, &mut f, 2.5);
    assert_eq!(playing(&f).as_deref(), Some("Beta \u{e9}"));
    assert_eq!(songs::load_played().keys().collect::<Vec<_>>(), [&root.join("Alpha.wav")]);
    f.tunes.player.as_ref().unwrap().step(1);
    run_for(&mut h, &mut f, 1.5);
    assert_eq!(playing(&f).as_deref(), Some("Gamma"));
    assert!(f.tunes.player.as_ref().unwrap().error().is_some_and(|e| e.contains("Broken")));
    // Pause and stop, on the strip below the banner.
    f.chosen.clear();
    click_at(&mut h, &mut f, 414.0, 326.5, 1);
    run_for(&mut h, &mut f, 0.5);
    save(&h, "music4.rgba");
    assert!(!f.tunes.player.as_ref().unwrap().plays());
    click_at(&mut h, &mut f, 440.5, 326.5, 1);
    assert_eq!(playing(&f), None);
    // A playlist of two songs, which gets its name at once.
    f.chosen = ["Alpha.wav", "Gamma.wav"].map(|n| root.join(n)).into();
    run_for(&mut h, &mut f, 0.2);
    click_at(&mut h, &mut f, 75.0, 252.0, 1);
    run_for(&mut h, &mut f, 1.5);
    assert_eq!((names(&f), f.tunes.view), (vec!["New Playlist".into()], songs::View::Playlists));
    h.step(&mut f, 0.02, &[Event::Text("Two".into())]);
    send(&mut h, &mut f, Key::Enter);
    run_for(&mut h, &mut f, 1.5);
    assert_eq!(names(&f), ["Two"]);
    assert_eq!(songs::read_list(&root.join("Two.m3u8")), ["Alpha.wav", "Gamma.wav"].map(|n| root.join(n)));
    assert_eq!(f.tunes.sets[0].songs.len(), 2);
}

/// Only counts, for the letters are nobody's business.
#[test]
#[ignore = "reads the notifications of this computer"]
fn sees_the_notifications() {
    let Some(b) = mail::Box::new() else { return println!("no access") };
    let all = b.programs().unwrap();
    // The one with the most stands in for a mail program.
    let most = all.iter().max_by_key(|a| all.iter().filter(|b| b == a).count()).cloned().unwrap_or_default();
    let mut b = b.taking(&most);
    let began = Instant::now();
    let letters = b.letters().unwrap();
    let first = began.elapsed();
    assert_eq!(b.letters().unwrap().len(), letters.len());
    println!("first {first:?}, then {:?}", began.elapsed() - first);
    println!("{} notifications, {} letters, from {:?}", all.len(), letters.len(), all.iter().collect::<std::collections::BTreeSet<_>>());
    println!("lengths: {:?}", letters.iter().map(|l| (l.from.len(), l.subject.len(), l.from == l.subject)).collect::<Vec<_>>());
}

/// The list of music next to the sidebar: the songs, those of another app, the choices, and an empty one.
#[test]
#[ignore = "needs a graphics card"]
fn shot_flyout() {
    use rust_glass::input::Event;
    let demo = Demo::new("flyout shot");
    let root = std::env::var_os("DEMO").map_or(demo.0.clone(), |d| PathBuf::from(d.to_string_lossy().replace('/', "\\")).join("Music"));
    let mut h = Headless::new(2 * flyout::SIZE.x as u32, 2 * flyout::SIZE.y as u32, 2.0).unwrap();
    let mut f = flyout::Flyout::default();
    f.setup(&mut h.ctx);
    h.step(&mut f, 0.04, &[]);
    save(&h, "flyout0.rgba");
    f.read(root);
    let run = |h: &mut Headless, f: &mut flyout::Flyout| {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(40));
            f.hear(&mut h.ctx);
            f.other = Some(live::Now { title: "A song with a rather long name".into(), artist: "Somebody".into(), plays: true, ..Default::default() });
            h.step(f, 0.04, &[]);
        }
    };
    run(&mut h, &mut f);
    h.step(&mut f, 0.04, &[Event::PointerMoved(vec2(100.0, 120.0))]);
    run(&mut h, &mut f);
    save(&h, "flyout1.rgba");
    // The arrow, and then the second choice.
    for at in [vec2(232.0, 18.0), vec2(100.0, 78.0)] {
        for e in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
            h.step(&mut f, 0.02, &[e]);
        }
        run(&mut h, &mut f);
        if f.choosing {
            save(&h, "flyout2.rgba");
        }
    }
    assert!(!f.choosing && f.view == songs::View::Added);
}

/// Made-up appointments in the sidebar: all of them, few lines for them, none, and a file that can't be read.
#[test]
#[ignore = "needs a graphics card"]
fn shot_calendar_tile() {
    // SAFETY: a plain call.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let minute = t.wHour as u64 * 60 + t.wMinute as u64;
    let due = |id: &str, title: &str, tomorrow, time| agenda::Due { id: id.into(), title: title.into(), tomorrow, time };
    let some = vec![
        due("a", "Pick up car", false, Some((0, 1))),
        due("b", "Results meeting with everyone", false, Some((minute.saturating_sub(5), minute + 60))),
        due("c", "Lunch", false, Some((1439, 1440))),
        due("d", "Holiday", true, None),
        due("e", "Review", true, Some((690, 720))),
    ];
    for (i, (agenda, tall)) in [(Some(some.clone()), 2116), (Some(some), 1300), (Some(vec![]), 2116), (None, 2116)].into_iter().enumerate() {
        let mut h = Headless::new(214, tall, 2.0).unwrap();
        let mut s = side::Side::default();
        s.still = true;
        s.setup(&mut h.ctx);
        s.live = None;
        s.agenda = agenda;
        (0..5).for_each(|_| h.step(&mut s, 1.0 / 60.0, &[]));
        save(&h, &format!("ct{i}.rgba"));
    }
}

/// The sidebar hears of a new appointment by itself, and of a broken file.
#[test]
#[ignore = "asks Windows for what the sidebar shows, and uses an own folder"]
fn sidebar_hears_of_appointments() {
    let demo = Demo::new("agenda");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", &demo.0) };
    let (_orders, news) = live::start(|| {});
    let next = || {
        let until = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            if let live::News::Agenda(a) = news.recv_timeout(until.saturating_duration_since(std::time::Instant::now())).unwrap() {
                return a.map(|a| a.iter().map(|d| d.title.clone()).collect::<Vec<_>>());
            }
        }
    };
    assert_eq!(next(), Some(vec![]));
    let t = shelf::date(shelf::now());
    let item = serde_json::json!({ "kind": "date", "title": "Lunch", "from": 720, "to": 780, "day": format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay) });
    let answer = agenda::answer(&serde_json::json!({ "id": "a", "item": item }).to_string());
    assert!(!answer.contains("error"), "{answer}");
    assert_eq!(next(), Some(vec!["Lunch".to_string()]));
    std::fs::write(agenda::file(), "{").unwrap();
    assert_eq!(next(), None);
}

/// Takes the player to the top with the mouse. A click on a tile that moved must not count.
#[test]
#[ignore = "needs a graphics card, and writes the order of the tiles into an own folder"]
fn tiles_can_be_dragged() {
    use rust_glass::input::Event;
    let demo = Demo::new("dragging");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", &demo.0) };
    let mut h = Headless::new(214, 2116, 2.0).unwrap();
    let mut s = side::Side::default();
    s.setup(&mut h.ctx);
    s.still = false;
    s.pins = Pins::parse("person = Example Person | a@example.com");
    let l = |id, subject: &str, new| mail::Letter { id, from: "A".into(), subject: subject.into(), new, at: id as i64 };
    s.mail = Some(vec![l(3, "Hey, check it out", true), l(2, "Are you going to the party", true), l(1, "Last time we met", false)]);
    (0..60).for_each(|_| h.step(&mut s, 1.0 / 60.0, &[]));
    save(&h, "drag0.rgba");
    let shown = side::layout(1058.0, &side::arranged(&[]), [1, 3, 0, 1, 0], |_| false);
    let top = shown.iter().find(|t| t.0 == side::Tile::Player).unwrap().1;
    // On the button that stops the music.
    let from = vec2(46.0, top + 39.0);
    h.step(&mut s, 1.0 / 60.0, &[Event::PointerMoved(from)]);
    h.step(&mut s, 1.0 / 60.0, &[Event::PointerDown]);
    for i in 1..=20 {
        h.step(&mut s, 1.0 / 60.0, &[Event::PointerMoved(from + vec2(0.0, (60.0 - from.y) * i as f32 / 20.0))]);
        if i == 14 {
            save(&h, "drag1.rgba");
        }
    }
    assert_eq!(s.pins.order()[..2], ["Player", "User"]);
    h.step(&mut s, 1.0 / 60.0, &[Event::PointerUp]);
    (0..60).for_each(|_| h.step(&mut s, 1.0 / 60.0, &[]));
    save(&h, "drag2.rgba");
    assert!(pins::file().starts_with(&demo.0));
    assert_eq!(pins::load().unwrap().order()[..3], ["Player", "User", "City"]);
}

#[test]
fn a_city_has_its_time() {
    let mut p = Pins::parse("# mine\ncity = |\n");
    assert_eq!(p.city(), ("Seattle".into(), "Pacific Standard Time".into()));
    p.set_city("Tokyo", "Tokyo Standard Time");
    p.set_city("Oslo", "W. Europe Standard Time");
    assert_eq!(p.write(), "# mine\ncity = |\ncity = Oslo | W. Europe Standard Time\n");
    assert_eq!(Pins::parse(&p.write()).city().0, "Oslo");
    // No two of these zones ever have the same time.
    let times = ["Tokyo Standard Time", "India Standard Time", "Hawaiian Standard Time"].map(|z| side::time_in(Some(&side::zone(z).unwrap())));
    assert!(times[0] != times[1] && times[1] != times[2] && times[0] != times[2], "{times:?}");
    assert!(side::zone("nowhere").is_none() && side::zone("").is_none() && side::time_in(None).split(' ').count() < 3);
}

/// What moves in the file window: it sets out from where it was, gets to its place, and then nothing is drawn any more.
#[test]
#[ignore = "needs a graphics card"]
fn pages_move() {
    use files::{Files, Place};
    use rust_glass::input::Event;
    let demo = Demo::new("moves");
    std::fs::create_dir_all(demo.0.join("Videos")).unwrap();
    let ridge = demo.0.join("Pictures\\Ridge");
    std::fs::create_dir_all(&ridge).unwrap();
    let real: Vec<PathBuf> = std::env::var_os("PHOTOS").map_or(Vec::new(), |d| std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect());
    for n in 0..if real.is_empty() { 36 } else { real.len() as u32 } {
        let to = ridge.join(format!("{n:02}.jpg"));
        match real.get(n as usize) {
            Some(p) => _ = std::fs::copy(p, to).unwrap(),
            None => std::fs::write(to, photo(&format!("2026:{:02}:{:02} 0{}:30:00", 3 + n / 12, 1 + n / 4, n % 10))).unwrap(),
        }
    }
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let start = |h: &mut Headless, place| {
        let mut f = Files::new(place);
        f.places = vec![(demo.0.join("Pictures"), "my Pictures"), (demo.0.join("Videos"), "my Videos")];
        f.setup(&mut h.ctx);
        f.still = false;
        run_for(h, &mut f, 1.5);
        f
    };
    // Until it rests, with a picture of some of the frames.
    let film = |h: &mut Headless, f: &mut Files, name: &str, frames: &[usize]| {
        for n in 0..75 {
            h.step(f, 1.0 / 60.0, &[]);
            if frames.contains(&n) {
                save(h, &format!("move-{name}-{n}.rgba"));
            }
        }
        // Thumbnails that are still being read fade in too.
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while h.ctx.wants_repaint() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
            h.step(f, 0.02, &[]);
        }
        assert!(!h.ctx.wants_repaint(), "{name} goes on and on");
    };
    let mut f = start(&mut h, Place::Pictures);
    f.pics.preview = false;
    film(&mut h, &mut f, "open", &[4]);
    let one = ridge.join("30.jpg");
    let at = |f: &Files| f.moves.files.get(&one).map(|s| s.0);
    let before = at(&f).unwrap();
    // To the months, and back to the days.
    f.pics.span = files::rolls::Span::Month;
    f.go(Place::Pictures);
    film(&mut h, &mut f, "months", &[]);
    run_for(&mut h, &mut f, 0.6);
    let small = at(&f).unwrap();
    assert!(small.width() < before.width() * 0.8);
    // The one under the pointer gets large after a moment.
    let c = f.moves.at + small.center();
    h.step(&mut f, 0.02, &[Event::PointerMoved(c)]);
    run_for(&mut h, &mut f, 0.9);
    save(&h, "move-larger.rgba");
    assert_eq!(f.moves.over.as_ref().map(|o| &o.0), Some(&one));
    h.step(&mut f, 0.02, &[Event::PointerMoved(vec2(5.0, 5.0))]);
    f.arrange_pictures(files::rolls::Span::Day);
    let mut way = Vec::new();
    for n in 0..60 {
        h.step(&mut f, 1.0 / 60.0, &[]);
        way.push(at(&f).unwrap().width());
        if [3, 7, 11, 15, 20, 28].contains(&n) {
            save(&h, &format!("move-days-{n}.rgba"));
        }
    }
    assert!(way[0] < small.width() + 2.0 && (way[59] - before.width()).abs() < 0.1, "{way:?}");
    assert!(way.windows(2).all(|w| w[1] >= w[0] - 0.01) && way[8] > way[0] && way[8] < way[59], "{way:?}");
    // The next picture in the large preview.
    f.pics.preview = true;
    film(&mut h, &mut f, "top", &[3, 8]);
    // The wheel moves the page softly, but as far as it says.
    let c = f.moves.at + vec2(200.0, 100.0);
    h.step(&mut f, 0.02, &[Event::PointerMoved(c)]);
    let low = f.moves.files.iter().max_by(|a, b| a.1.0.min.y.total_cmp(&b.1.0.min.y)).unwrap().0.clone();
    let y = |f: &Files| f.moves.files[&low].0.min.y;
    let top = y(&f);
    h.step(&mut f, 1.0 / 60.0, &[Event::Scroll(vec2(0.0, -40.0))]);
    h.step(&mut f, 1.0 / 60.0, &[]);
    assert!((top - 39.0..top - 5.0).contains(&y(&f)), "{top} {}", y(&f));
    film(&mut h, &mut f, "wheel", &[]);
    assert!((y(&f) - top + 40.0).abs() < 0.1, "{top} {}", y(&f));
    run_for(&mut h, &mut f, 0.8);
    f.step(1);
    run_for(&mut h, &mut f, 0.8);
    f.step(1);
    film(&mut h, &mut f, "turn", &[3, 7, 11, 16, 22]);
    // Without animations, everything is there at once.
    f.still = true;
    f.arrange_pictures(files::rolls::Span::Month);
    h.step(&mut f, 1.0 / 60.0, &[]);
    assert!((at(&f).map_or(small.width(), |r| r.width()) - small.width()).abs() < 0.1);

    // A folder: a new file, one with another name, one that goes, and the columns.
    let mut f = start(&mut h, Place::Folder(demo.0.clone()));
    let song = demo.0.join("Shopping list.txt");
    let rests = f.moves.files[&song].0;
    std::fs::write(demo.0.join("A new letter.txt"), "new").unwrap();
    let mut seen = 0;
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(10));
        h.step(&mut f, 1.0 / 60.0, &[]);
        if f.moves.files.contains_key(&demo.0.join("A new letter.txt")) {
            seen += 1;
            if [5, 9, 14].contains(&seen) {
                save(&h, &format!("move-new-{seen}.rgba"));
            }
        }
    }
    let new = f.moves.files[&demo.0.join("A new letter.txt")].0;
    assert!(seen > 20 && f.moves.files[&song].0.min != rests.min && new.min.x < rests.max.x + 400.0);
    std::fs::remove_file(&song).unwrap();
    let mut faded = false;
    for _ in 0..120 {
        std::thread::sleep(Duration::from_millis(10));
        h.step(&mut f, 1.0 / 60.0, &[]);
        faded |= f.moves.gone.iter().any(|g| g.0 == song);
    }
    assert!(faded && f.moves.gone.is_empty());
    for (name, change) in [("tasks", (|f: &mut Files| f.tasks = !f.tasks) as fn(&mut Files)), ("folders", |f| f.folders = true), ("pane", |f| f.preview = true), ("list", |f| f.details = true)] {
        change(&mut f);
        film(&mut h, &mut f, name, &[4, 9]);
    }
    f.go(Place::Folder(demo.0.join("Pictures")));
    film(&mut h, &mut f, "go", &[3, 7]);
}

/// Another player stops when ours begins. It does nothing while the user listens to something.
#[test]
#[ignore = "plays silence"]
fn only_one_plays_at_a_time() {
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSessionManager as M, GlobalSystemMediaTransportControlsSessionPlaybackStatus as S};
    let demo = Demo::new("quiet");
    let song = demo.0.join("silence.wav");
    std::fs::write(&song, silence(20)).unwrap();
    // Not on this thread, which is one for windows but has none to wait with.
    let playing = || std::thread::spawn(|| {
        let all = M::RequestAsync().unwrap().join().unwrap().GetSessions().unwrap();
        all.into_iter().filter(|s| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(S::Playing)).count()
    }).join().unwrap();
    if playing() > 0 {
        return println!("the user is listening to something");
    }
    let p = player::Player::new(|| {}).unwrap();
    p.play(vec![player::Track { path: song, title: "Silence".into(), ..Default::default() }], 0);
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if playing() == 1 {
            break;
        }
    }
    assert!(playing() == 1 && p.plays(), "{} {} {:?}", playing(), p.plays(), p.error());
    std::thread::spawn(live::quiet).join().unwrap().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(playing() == 0 && !p.plays());
    println!("it was quiet");
}

/// Speaks as much of IMAP as the shell needs, and remembers what it was asked.
struct Pretend(std::sync::Arc<std::sync::Mutex<PretendBox>>);

#[derive(Default)]
struct PretendBox {
    /// Number, folder, whether it was read, and the letter.
    letters: Vec<(u32, String, bool, String)>,
    asked: Vec<String>,
    /// Ends the connection at the next order.
    ends: bool,
    /// What was sent: to whom, and the letter.
    sent: Vec<(Vec<String>, String)>,
    /// Ends the connection after it got a letter to send.
    ends_late: bool,
}

/// Speaks as much of SMTP as the shell needs.
fn pretend_to_send(it: std::sync::Arc<std::sync::Mutex<PretendBox>>) {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    *send::tests::PRETEND.lock().unwrap() = Some(server.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for wire in server.incoming() {
            let mut wire = wire.unwrap();
            let mut lines = BufReader::new(wire.try_clone().unwrap()).lines();
            let (mut to, mut signed) = (Vec::new(), false);
            wire.write_all(b"220 ready\r\n").unwrap();
            while let Some(Ok(line)) = lines.next() {
                let out = match line.split([' ', ':']).next().unwrap() {
                    "EHLO" => "250-smtp.example.com at your service\r\n250-AUTH LOGIN PLAIN\r\n250 8BITMIME",
                    "AUTH" => {
                        signed = line == "AUTH PLAIN AHNvbmRyYUBnbWFpbC5jb20AYWJjZGVmZ2hpamtsbW5vcA==";
                        if signed { "235 2.7.0 Accepted" } else { "535 5.7.8 Username and Password not accepted" }
                    }
                    "MAIL" if signed && line == "MAIL FROM:<sondra@gmail.com>" => "250 OK",
                    "RCPT" if line.contains("nobody@") => "550-5.1.1 There is\r\n550 5.1.1 no such address",
                    "RCPT" => {
                        to.push(line["RCPT TO:<".len()..line.len() - 1].to_string());
                        "250 OK"
                    }
                    "DATA" => {
                        wire.write_all(b"354 Go ahead\r\n").unwrap();
                        let mut all = String::new();
                        for l in lines.by_ref().map_while(Result::ok).take_while(|l| l != ".") {
                            all += l.strip_prefix('.').unwrap_or(&l);
                            all += "\r\n";
                        }
                        let mut it = it.lock().unwrap();
                        it.sent.push((std::mem::take(&mut to), all));
                        if std::mem::take(&mut it.ends_late) {
                            break;
                        }
                        "250 2.0.0 OK"
                    }
                    "QUIT" => "221 bye",
                    _ => "500 what?",
                };
                wire.write_all(format!("{out}\r\n").as_bytes()).unwrap();
            }
        }
    });
}

impl Drop for Pretend {
    fn drop(&mut self) {
        post::forget();
    }
}

impl Pretend {
    fn new() -> Pretend {
        use std::io::{BufRead, BufReader, Read, Write};
        let from = |name: &str, subject: &str, more: &str| format!("From: {name}\r\nTo: Sondra Mitchell <sondra@example.com>\r\nSubject: {subject}\r\n{more}");
        let mut it = PretendBox::default();
        let long = "Hey Sondra!\r\n\r\nYou know, we think alike or something! I went to a poster exhibit just a couple of days ago, and it was a pretty good exhibition.\r\n\r\n\r\n\r\nAnyhow, I will talk to you later no doubt,\r\nLouis\r\n";
        for (n, (name, subject, more)) in [
            ("\"Greggy\" <greggy@example.com>", "Introducing the amazing breakfast food", "\r\nIt is amazing.\r\n".to_string()),
            ("Louis Palermo <louis@example.com>", "Poster Design Exhibit", format!("\r\n{long}{}", "And another line of this letter, so that there is something to scroll.\r\n\r\n".repeat(20))),
            ("=?UTF-8?Q?J=C3=B6rg_M=C3=BCller?= <joerg@example.com>", "=?UTF-8?B?R3LDvMOfZSBhdXMgS8O2bG4=?=", "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<style>p{color:red}</style><p>Hallo &amp; guten Tag</p><script>alert(1)</script><p>Bis bald</p>\r\n--x\r\nContent-Type: application/pdf; name=\"Plan.pdf\"\r\nContent-Disposition: attachment; filename=\"Plan.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n--x--\r\n".into()),
            ("Chuck Yeager <chuck@example.com>", "Synch practice tonight", "Reply-To: team@example.com\r\n\r\nAre you ready?\r\n".into()),
            ("Joe Daniels <joe@example.com>", "Lunch tomorrow?", "\r\nLunch tomorrow will have to wait.\r\n".into()),
        ]
        .into_iter()
        .enumerate()
        {
            it.letters.push((n as u32 + 11, "INBOX".into(), n < 3, from(name, subject, &more)));
        }
        let it = std::sync::Arc::new(std::sync::Mutex::new(it));
        pretend_to_send(it.clone());
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        *post::PRETEND.lock().unwrap() = Some(server.local_addr().unwrap().port());
        let shared = it.clone();
        std::thread::spawn(move || {
            for wire in server.incoming() {
                let (mut wire, it) = (wire.unwrap(), shared.clone());
                std::thread::spawn(move || {
                    let mut from = BufReader::new(wire.try_clone().unwrap());
                    let (mut open, mut told) = (String::new(), 0);
                    wire.write_all(b"* OK ready\r\n").unwrap();
                    loop {
                        let mut line = String::new();
                        if from.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let line = line.trim_end();
                        let mut it = it.lock().unwrap();
                        if std::mem::take(&mut it.ends) {
                            return;
                        }
                        let (tag, what) = line.split_once(' ').unwrap();
                        it.asked.push(if what.starts_with("LOGIN") { "LOGIN".into() } else { what.into() });
                        let words: Vec<&str> = what.split(' ').collect();
                        let last = what.rsplit('"').nth(1).unwrap_or_default().to_string();
                        let there = |it: &PretendBox, open: &str| it.letters.iter().filter(|l| l.1 == open).count();
                        let uids: Vec<u32> = words.get(2).map_or(Vec::new(), |w| w.split(',').filter_map(|n| n.parse().ok()).collect());
                        let (mut out, mut end) = (String::new(), "OK done");
                        let head = |n: usize, l: &(u32, String, bool, String)| {
                            let head = format!("{}\r\n\r\n", l.3.split("\r\n\r\n").next().unwrap());
                            let flags = if l.2 { "\\Seen" } else { "" };
                            format!("* {n} FETCH (X-GM-THRID 255 UID {} RFC822.SIZE {} INTERNALDATE \"{:02}-May-2024 10:20:30 +0000\" FLAGS ({flags}) BODY[HEADER.FIELDS (FROM TO REPLY-TO SUBJECT)] {{{}}}\r\n{head})\r\n", l.0, l.3.len(), l.0 % 28 + 1, head.len())
                        };
                        match words[..] {
                            ["APPEND", ..] => {
                                let mut raw = vec![0; what.rsplit_once('{').unwrap().1.trim_end_matches('}').parse().unwrap()];
                                wire.write_all(b"+ go ahead\r\n").unwrap();
                                from.read_exact(&mut raw).unwrap();
                                from.read_line(&mut String::new()).unwrap();
                                let uid = it.letters.iter().map(|l| l.0).max().unwrap() + 1;
                                it.letters.push((uid, last, true, String::from_utf8(raw).unwrap()));
                                wire.write_all(format!("{tag} OK [APPENDUID 7 {uid}] done\r\n").as_bytes()).unwrap();
                                continue;
                            }
                            ["UID", "SEARCH", "FROM", _] => {
                                let found = it.letters.iter().filter(|l| l.1 == open && l.3.lines().next().unwrap().contains(&last));
                                out = format!("* SEARCH{}\r\n", found.map(|l| format!(" {}", l.0)).collect::<String>());
                            }
                            ["LOGIN", _, password] if password != "\"abcdefghijklmnop\"" => end = "NO [AUTHENTICATIONFAILED] Invalid credentials (Failure)",
                            ["LIST", ..] => {
                                for (flags, name) in [("\\HasNoChildren", "INBOX"), ("\\HasNoChildren", "Aunt Sally &- B&APY-rse"), ("\\HasChildren \\Noselect", "[Gmail]"), ("\\Drafts", "[Gmail]/Drafts"), ("\\Sent", "[Gmail]/Sent Mail"), ("\\Junk", "[Gmail]/Spam"), ("\\Trash", "[Gmail]/Trash")] {
                                    out += &format!("* LIST ({flags}) \"/\" \"{name}\"\r\n");
                                }
                            }
                            ["SELECT", ..] => {
                                open = last;
                                told = there(&it, &open);
                                out = format!("* FLAGS (\\Seen)\r\n* {told} EXISTS\r\n* 0 RECENT\r\n");
                            }
                            ["NOOP"] if there(&it, &open) != told => {
                                told = there(&it, &open);
                                out = format!("* {told} EXISTS\r\n");
                            }
                            ["FETCH", ..] => {
                                let from: usize = words[1].trim_end_matches(":*").parse().unwrap();
                                for (n, l) in it.letters.iter().filter(|l| l.1 == open).enumerate().skip(from - 1) {
                                    out += &head(n + 1, l);
                                }
                            }
                            ["UID", "FETCH", ..] if what.contains("HEADER") => {
                                it.letters.iter().filter(|l| l.1 == open && uids.contains(&l.0)).for_each(|l| out += &head(1, l));
                            }
                            ["UID", "FETCH", ..] => {
                                if let Some(l) = it.letters.iter().find(|l| l.1 == open && uids.contains(&l.0)) {
                                    out = format!("* 1 FETCH (UID {} BODY[]<0> {{{}}}\r\n{})\r\n", l.0, l.3.len(), l.3);
                                }
                            }
                            ["UID", "STORE", ..] => it.letters.iter_mut().filter(|l| uids.contains(&l.0)).for_each(|l| l.2 = words[3].starts_with('+')),
                            ["UID", "MOVE", ..] => {
                                for l in it.letters.iter_mut().filter(|l| l.1 == open && uids.contains(&l.0)) {
                                    l.1 = last.clone();
                                    out += "* 1 EXPUNGE\r\n";
                                }
                                told = there(&it, &open);
                            }
                            _ => {}
                        }
                        wire.write_all(format!("{out}{tag} {end}\r\n").as_bytes()).unwrap();
                    }
                });
            }
        });
        Pretend(it)
    }

    fn asked(&self, what: &str) -> usize {
        self.0.lock().unwrap().asked.iter().filter(|a| a.contains(what)).count()
    }
}

#[test]
fn reads_the_language_of_mail_servers() {
    use post::{Item, body, clean, folder_name, head, items};
    let t = |s: &str| Item::Text(s.into());
    let answer = b"* 1 FETCH (FLAGS (\\Seen) X NIL \"a \\\"b\\\"\" BODY[HEADER.FIELDS (FROM TO)] {5}\r\n(a)\r\n)\r\n";
    assert_eq!(items(answer, &mut 0, 0), [t("*"), t("1"), t("FETCH"), Item::List(vec![t("FLAGS"), Item::List(vec![t("\\Seen")]), t("X"), t(""), t("a \"b\""), t("BODY[HEADER.FIELDS (FROM TO)]"), t("(a)\r\n")])]);
    // Broken ones end, and don't take the program with them.
    for broken in ["(", "\"a", "\"a\\", "{9}\r\nab", "{x", ")", "[", &"(".repeat(5000)] {
        items(broken.as_bytes(), &mut 0, 0);
    }
    assert_eq!(["A &- B", "B&APY-rse", "&ZeVnLIqe-", "a&b"].map(folder_name), ["A & B", "B\u{f6}rse", "\u{65e5}\u{672c}\u{8a9e}", "a&b"]);
    let one = |date: &str, from: &str| head(&[t("UID"), t("7"), t("FLAGS"), Item::List(vec![]), t("INTERNALDATE"), t(date), t("BODY[HEADER.FIELDS (FROM)]"), t(from)]).unwrap();
    let h = one(" 5-Dec-2025 10:00:00 -0500", "From: \"A\u{202e} B\" <a@b.c>\r\n\r\n");
    assert_eq!((h.uid, &h.from[..], &h.address[..], &h.reply[..], &h.subject[..], h.new), (7, "A B", "a@b.c", "a@b.c", "(no subject)", true));
    assert_eq!(h.at, shelf::local((1_764_946_800 + 11_644_473_600) * 10_000_000));
    assert_eq!(one("", "").from, "(nobody)");
    assert_eq!(clean("\n\n a\t\n\n\n\n\u{200b}\nb\u{feff}\n\n"), " a\n\nb");
    assert!(clean(&"long ".repeat(50_000).replace("g l", "g\nl")).len() < 61_000);
    assert_eq!(body(b""), Default::default());
}

/// The password is kept by Windows, under a name of its own in tests.
fn mail_page() -> (Headless, files::Files) {
    // SAFETY: a plain call, for reading the pictures.
    let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = files::Files::new(files::Place::Mail);
    f.setup(&mut h.ctx);
    (h, f)
}

#[test]
#[ignore = "needs a graphics card, and writes to the Credential Manager"]
fn mail_can_be_used() {
    use rust_glass::input::{Event, Key};
    post::forget();
    let server = Pretend::new();
    let (mut h, mut f) = mail_page();
    run_for(&mut h, &mut f, 0.4);
    save(&h, "mail0.rgba");
    // A wrong password is not kept.
    f.post.address = " sondra ".into();
    f.post.password = "wrong".into();
    f.mail_act(files::mail::Do::SignIn);
    run_for(&mut h, &mut f, 0.6);
    save(&h, "mail1.rgba");
    assert!(f.post.error.as_ref().is_some_and(|e| e.contains("app password")) && post::account().is_none());
    assert_eq!((server.asked("LOGIN"), &f.post.address[..]), (1, "sondra@gmail.com"));
    // As Google shows it.
    f.post.password = "abcd efgh ijkl mnop".into();
    f.mail_act(files::mail::Do::SignIn);
    run_for(&mut h, &mut f, 0.8);
    assert!(post::account().is_some_and(|a| a.address == "sondra@gmail.com" && a.password.len() == 19) && f.post.password.is_empty());
    let subjects = |f: &files::Files| f.letters_shown().into_iter().map(|i| f.post.heads[i].subject.clone()).collect::<Vec<_>>();
    assert_eq!(subjects(&f), ["Lunch tomorrow?", "Synch practice tonight", "Gr\u{fc}\u{df}e aus K\u{f6}ln", "Poster Design Exhibit", "Introducing the amazing breakfast food"]);
    assert_eq!(f.post.folders.iter().map(|f| &f.title[..]).collect::<Vec<_>>(), ["Inbox", "Sent Messages", "Drafts", "Trash Can", "Junk Mail", "Aunt Sally & B\u{f6}rse"]);
    assert_eq!(f.post.heads.iter().filter(|h| h.new).count(), 2);
    // Reading marks a letter as read, and nothing else does.
    assert_eq!(server.asked("STORE"), 0);
    f.choose_letter(14, false, false);
    run_for(&mut h, &mut f, 0.4);
    assert_eq!(f.post.bodies[&14].text, "Are you ready?");
    assert_eq!((server.asked("UID STORE 14 +FLAGS"), f.post.heads.iter().filter(|h| h.new).count()), (1, 1));
    assert_eq!(f.post.heads.iter().find(|h| h.uid == 14).unwrap().reply, "team@example.com");
    // HTML becomes text, without what is not meant for reading.
    h.step(&mut f, 0.02, &[Event::Key(Key::Down)]);
    run_for(&mut h, &mut f, 0.4);
    let b = &f.post.bodies[&13];
    assert!(b.text.contains("Hallo & guten Tag") && b.text.contains("Bis bald") && !b.text.contains("alert") && !b.text.contains("color") && b.files == ["Plan.pdf"], "{b:?}");
    f.choose_letter(12, false, false);
    run_for(&mut h, &mut f, 0.4);
    save(&h, "mail2.rgba");
    // Deleting moves to the trash, also if the connection has just ended.
    server.0.lock().unwrap().ends = true;
    h.step(&mut f, 0.02, &[Event::Key(Key::Delete)]);
    run_for(&mut h, &mut f, 0.6);
    assert_eq!((subjects(&f).len(), f.post.error.clone()), (4, None));
    assert_eq!(server.0.lock().unwrap().letters.iter().find(|l| l.0 == 12).unwrap().1, "[Gmail]/Trash");
    f.mail_act(files::mail::Do::Folder("[Gmail]/Trash".into()));
    run_for(&mut h, &mut f, 0.4);
    assert_eq!(subjects(&f), ["Poster Design Exhibit"]);
    // From there, nothing is deleted for good.
    f.choose_letter(12, false, false);
    h.step(&mut f, 0.02, &[Event::Key(Key::Delete)]);
    run_for(&mut h, &mut f, 0.3);
    assert_eq!((subjects(&f).len(), server.asked("UID MOVE"), server.asked("EXPUNGE")), (1, 1, 0));
    f.mail_act(files::mail::Do::Move("INBOX".into()));
    f.mail_act(files::mail::Do::Folder("INBOX".into()));
    run_for(&mut h, &mut f, 0.4);
    assert_eq!(subjects(&f).len(), 5);
    // Sorting, filtering, and a new letter that arrives.
    f.mail_act(files::mail::Do::Sort(files::mail::Sorting::From, true));
    assert_eq!(subjects(&f)[0], "Synch practice tonight");
    f.filter.text = "JOE lunch".into();
    assert_eq!(subjects(&f), ["Lunch tomorrow?"]);
    f.filter.text.clear();
    f.mail_act(files::mail::Do::Sort(files::mail::Sorting::Date, true));
    server.0.lock().unwrap().letters.push((21, "INBOX".into(), false, "From: New <new@example.com>\r\nSubject: Fresh\r\n\r\nHi\r\n".into()));
    h.step(&mut f, 0.02, &[Event::Key(Key::F(5))]);
    run_for(&mut h, &mut f, 0.4);
    assert_eq!((subjects(&f).len(), &subjects(&f)[0][..]), (6, "Fresh"));
    f.post.pane = false;
    run_for(&mut h, &mut f, 0.2);
    save(&h, "mail3.rgba");
    // The sidebar sees the new ones.
    let mut watch = post::Watch::default();
    let letters = watch.letters(&post::account().unwrap()).unwrap().unwrap();
    assert_eq!(letters.iter().map(|l| (l.id, &l.subject[..])).collect::<Vec<_>>(), [(21, "Fresh"), (15, "Lunch tomorrow?")]);
    assert!(watch.letters(&post::account().unwrap()).is_none());
    // Another window signs in by itself, and opens the letter that was clicked in the sidebar.
    let (mut h2, mut f2) = mail_page();
    f2.post.goto = Some(15);
    run_for(&mut h2, &mut f2, 0.8);
    assert_eq!(f2.post.bodies.get(&15).map(|b| &b.text[..]), Some("Lunch tomorrow will have to wait."));
    f.mail_act(files::mail::Do::SignOut);
    assert!(post::account().is_none() && f.post.heads.is_empty());
}

fn sign_in() {
    post::keep(&post::Account { address: "sondra@gmail.com".into(), password: "abcd efgh ijkl mnop".into() }).unwrap();
}

/// Writes with the keyboard, saves, sends, and answers.
#[test]
#[ignore = "needs a graphics card, and writes to the Credential Manager"]
fn letters_can_be_written() {
    use rust_glass::input::{Event, Key, Modifiers};
    use write::{Do, Write};
    let demo = Demo::new("writing");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", &demo.0) };
    pins::edit(|p| *p = Pins::parse("person = Louis Palermo | louis@example.com\nperson = Lou Two | lou@example.com\nperson = Nomail | https://a.example")).unwrap();
    let server = Pretend::new();
    sign_in();
    server.0.lock().unwrap().letters.push((9, "[Gmail]/Sent Mail".into(), true, "From: Sondra M <sondra@gmail.com>\r\nSubject: old\r\n\r\nx\r\n".into()));
    let mut h = Headless::new(1200, 1040, 2.0).unwrap();
    let open = |h: &mut Headless, what: &str| {
        let mut w = Write::new(what);
        w.setup(&mut h.ctx);
        run_for(h, &mut w, 0.6);
        w
    };
    let keys = |h: &mut Headless, w: &mut Write, events: &[Event]| {
        for e in events {
            h.step(w, 0.02, std::slice::from_ref(e));
        }
        run_for(h, w, 0.2);
    };
    let text = |s: &str| Event::Text(s.into());
    let mut w = open(&mut h, "");
    keys(&mut h, &mut w, &[text("Lo")]);
    save(&h, "write1.rgba");
    // Enter takes the first name, and typing goes on behind it.
    keys(&mut h, &mut w, &[Event::Key(Key::Enter)]);
    keys(&mut h, &mut w, &[text("x@example.com")]);
    assert_eq!(w.draft.to, "Louis Palermo <louis@example.com>, x@example.com");
    keys(&mut h, &mut w, &[Event::Key(Key::Tab), text("nobody"), Event::Key(Key::Tab), text("Poster")]);
    assert_eq!((&w.draft.cc[..], &w.draft.subject[..]), ("nobody", "Poster"));
    keys(&mut h, &mut w, &[Event::Key(Key::Enter), text("Hello"), Event::Key(Key::Enter), text(".dot")]);
    assert_eq!(w.draft.text, "Hello\n.dot");
    w.act(Do::Send);
    assert!(w.error.as_ref().is_some_and(|e| e.contains("nobody")) && w.busy.is_none());
    w.draft.cc.clear();
    w.act(Do::Level(1));
    w.attach(vec![demo.0.join("notes"), demo.0.join("Picture 1.png"), demo.0.join("Photos")]);
    run_for(&mut h, &mut w, 0.3);
    assert_eq!(w.draft.files.iter().map(|f| (&f.name[..], &f.kind[..])).collect::<Vec<_>>(), [("notes", "application/octet-stream"), ("Picture 1.png", "image/png")]);
    assert!(w.error.as_ref().is_some_and(|e| e.contains("folder")));
    save(&h, "write2.rgba");
    // Closing asks, for this is nowhere else.
    assert!(!w.close_requested(&mut h.ctx) && w.asks);
    run_for(&mut h, &mut w, 0.2);
    save(&h, "write3.rgba");
    w.asks = false;
    let sent = || server.0.lock().unwrap().sent.len();
    let drafts = || server.0.lock().unwrap().letters.iter().filter(|l| l.1 == "[Gmail]/Drafts").map(|l| l.0).collect::<Vec<_>>();
    w.act(Do::Save);
    run_for(&mut h, &mut w, 0.5);
    assert_eq!((w.error.clone(), drafts().len()), (None, 1));
    w.draft.text += "\nmore";
    keys(&mut h, &mut w, &[Event::Modifiers(Modifiers { command: true, ..Default::default() }), Event::Key(Key::Char('s')), Event::Modifiers(Modifiers::default())]);
    run_for(&mut h, &mut w, 0.5);
    // The newer one takes the place of the older one, which is in the trash.
    let draft = drafts();
    assert_eq!((draft.len(), server.asked("APPEND"), server.asked("EXPUNGE")), (1, 2, 0));
    // From there it goes on in another window, as it was.
    let mut again = open(&mut h, &format!("edit:{}:[Gmail]/Drafts", draft[0]));
    assert_eq!(again.draft, w.draft);
    // The server refuses an address, and then ends the connection too early. Nothing is sent twice by itself.
    again.draft.cc = "nobody@example.com".into();
    again.act(Do::Send);
    run_for(&mut h, &mut again, 0.5);
    assert!(again.error.as_ref().is_some_and(|e| e.contains("no such address")), "{:?}", again.error);
    assert_eq!((sent(), drafts().len()), (0, 1));
    again.draft.cc.clear();
    server.0.lock().unwrap().ends_late = true;
    again.act(Do::Send);
    run_for(&mut h, &mut again, 0.5);
    assert!(again.error.as_ref().is_some_and(|e| e.contains("Sent Messages")) && again.sent.is_none());
    assert_eq!((sent(), drafts().len()), (1, 1));
    again.act(Do::Send);
    run_for(&mut h, &mut again, 0.5);
    assert!(again.sent.is_some() && again.error.is_none());
    save(&h, "write4.rgba");
    assert!(drafts().is_empty());
    let sent = server.0.lock().unwrap().sent.pop().unwrap();
    assert_eq!(sent.0, ["louis@example.com", "x@example.com"]);
    let got = send::begin(sent.1.as_bytes(), send::How::Edit, "");
    assert_eq!(got, w.draft);
    assert!(sent.1.contains("Sondra M") && sent.1.contains("<sondra@gmail.com>"));
    // An answer, with what it is about below, where the wheel works.
    let mut w = open(&mut h, "reply:12:INBOX");
    assert_eq!((&w.draft.to[..], &w.draft.subject[..]), ("Louis Palermo <louis@example.com>", "Re: Poster Design Exhibit"));
    keys(&mut h, &mut w, &[Event::Modifiers(Modifiers { command: true, ..Default::default() }), Event::Key(Key::Home), Event::Modifiers(Modifiers::default()), text("Me too!")]);
    assert!(w.draft.text.starts_with("Me too!\n\nLouis Palermo") && w.draft.text.contains(" wrote:\n> Hey Sondra!"), "{}", w.draft.text);
    save(&h, "write5.rgba");
    let before = h.pixels();
    keys(&mut h, &mut w, &[Event::PointerMoved(vec2(300.0, 350.0)), Event::Scroll(vec2(0.0, -200.0))]);
    run_for(&mut h, &mut w, 0.4);
    save(&h, "write6.rgba");
    assert!(h.pixels() != before);
    // Files that come with a letter are passed on.
    assert_eq!(open(&mut h, "forward:13:INBOX").draft.files.len(), 1);
    // What isn't there is said, and what isn't a command does nothing.
    assert!(open(&mut h, "reply:999:INBOX").error.is_some());
    assert_eq!(Write::new("to:a@b.c\r\nx").draft.to, "");
    // An empty window closes at once.
    assert!(open(&mut h, "").draft == Default::default());
}

/// The page my Contacts: adds, changes, finds, deletes, and puts back.
#[test]
#[ignore = "needs a graphics card, and writes the contacts into an own folder"]
fn contacts_can_be_used() {
    use files::people::Do;
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("contacts");
    // SAFETY: this test runs alone in its process.
    unsafe { std::env::set_var("APPDATA", &demo.0) };
    let picture = std::env::var_os("DEMO").map(|d| PathBuf::from(d.to_string_lossy().replace('/', "\\")).join("Pictures\\Birthday\\DSC_125.jpg")).unwrap_or(demo.0.join("Picture 1.png"));
    let today = shelf::date(shelf::now() + 3 * shelf::DAY);
    let lines = format!("hide = Notes\nperson = Ichiro Ito | ichiro@example.com | 555 0100 | Designer | {}/{} | {} | chat.example/ichiro\nperson = Anthony Smith | anthony@example.com\nperson = Zed | https://chat.example/zed", today.wMonth, today.wDay, picture.display());
    pins::edit(|p| *p = Pins::parse(&lines)).unwrap();
    let mut h = Headless::new(1820, 1470, 2.0).unwrap();
    let mut f = files::Files::new(files::Place::Contacts);
    f.people.goto = Some(0);
    f.setup(&mut h.ctx);
    run_for(&mut h, &mut f, 1.5);
    save(&h, "people1.rgba");
    let names = |f: &files::Files| f.people_shown().into_iter().map(|p| p.name).collect::<Vec<_>>();
    assert_eq!((names(&f), &f.people.chosen.as_ref().unwrap().name[..]), (vec!["Anthony Smith".into(), "Ichiro Ito".into(), "Zed".into()], "Ichiro Ito"));
    let step = |h: &mut Headless, f: &mut files::Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 0.02, std::slice::from_ref(e)));
        run_for(h, f, 0.2);
    };
    let text = |s: &str| Event::Text(s.into());
    f.people_act(Do::New);
    run_for(&mut h, &mut f, 0.2);
    step(&mut h, &mut f, &[text("Bea Example"), Event::Key(Key::Tab), text("no address"), Event::Key(Key::Tab), text("555 0199")]);
    assert_eq!(f.people.edits.as_ref().unwrap().1.phone, "555 0199");
    // Mistakes stay in the fields.
    f.people_act(Do::Save);
    run_for(&mut h, &mut f, 0.2);
    save(&h, "people2.rgba");
    assert!(f.people.edits.is_some() && names(&f).len() == 3);
    f.people.edits.as_mut().unwrap().1.mail = "bea@example.com".into();
    step(&mut h, &mut f, &[Event::Key(Key::Enter)]);
    assert!(f.people.edits.is_none());
    assert_eq!((names(&f).len(), &f.people.chosen.as_ref().unwrap().name[..]), (4, "Bea Example"));
    assert!(pins::load().unwrap().write().ends_with("person = Bea Example | bea@example.com | 555 0199\n"));
    // Leaving the page keeps what was typed, and Cancel does not.
    f.people_act(Do::Edit);
    f.people.edits.as_mut().unwrap().1.job = "Baker".into();
    f.people_act(Do::Choose(f.people_shown()[0].clone()));
    assert!(pins::load().unwrap().people().any(|p| p.job == "Baker"));
    f.people_act(Do::Edit);
    f.people.edits.as_mut().unwrap().1.name = "Wrong".into();
    f.people_act(Do::Cancel);
    run_for(&mut h, &mut f, 0.2);
    assert_eq!(names(&f), ["Anthony Smith", "Bea Example", "Ichiro Ito", "Zed"]);
    step(&mut h, &mut f, &[Event::Key(Key::Down), Event::Key(Key::Delete)]);
    assert_eq!(names(&f), ["Anthony Smith", "Ichiro Ito", "Zed"]);
    save(&h, "people3.rgba");
    f.people_act(Do::Undo);
    assert_eq!(names(&f).len(), 4);
    f.filter.text = "0100 design".into();
    assert_eq!(names(&f), ["Ichiro Ito"]);
    f.filter.text.clear();
    // All other lines are still there.
    assert!(pins::load().unwrap().write().starts_with("hide = Notes\nperson = Ichiro Ito"));
}

/// The card of someone, with their letters.
#[test]
#[ignore = "needs a graphics card, and writes to the Credential Manager"]
fn shot_card() {
    use rust_glass::input::Event;
    let _demo = Demo::new("card");
    let server = Pretend::new();
    sign_in();
    {
        let mut it = server.0.lock().unwrap();
        for n in 21..25 {
            it.letters.push((n, "INBOX".into(), n != 24, format!("From: Joe Daniels <joe@example.com>\r\nSubject: Letter {n} with a rather long subject line\r\n\r\nx\r\n")));
        }
    }
    let mut h = Headless::new(2 * flyout::SIZE.x as u32, 2 * flyout::SIZE.y as u32, 2.0).unwrap();
    let mut f = flyout::Flyout::default();
    f.setup(&mut h.ctx);
    let d = shelf::date(shelf::now() + shelf::DAY);
    let picture = std::env::var_os("DEMO").map(|d| d.to_string_lossy().replace('/', "\\") + "\\Pictures\\Birthday\\DSC_125.jpg").unwrap_or_default();
    let line = format!("person = Joe Daniels | joe@example.com | 555 0100 | Pilot | {}/{} | {picture} | chat.example/joe\nperson = Someone With A Very Long Name Indeed |", d.wMonth, d.wDay);
    let people: Vec<Person> = Pins::parse(&line).people().cloned().collect();
    f.meet(0, people[0].clone());
    let run = |h: &mut Headless, f: &mut flyout::Flyout| {
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(40));
            f.hear(&mut h.ctx);
            h.step(f, 0.04, &[]);
        }
    };
    run(&mut h, &mut f);
    h.step(&mut f, 0.04, &[Event::PointerMoved(vec2(100.0, 88.0))]);
    run(&mut h, &mut f);
    save(&h, "card1.rgba");
    let letters = f.card.as_ref().unwrap().letters.clone().unwrap().unwrap();
    assert_eq!(letters.iter().map(|l| (l.uid, l.new)).collect::<Vec<_>>(), [(24, true), (23, false), (22, false)]);
    f.meet(1, people[1].clone());
    run(&mut h, &mut f);
    save(&h, "card2.rgba");
}

/// Only greets it, for the tests have no account.
#[test]
#[ignore = "needs the internet"]
fn gmail_answers_with_encryption() {
    let mut wire = post::encrypted(post::HOST, 993).unwrap_or_else(|e| panic!("{e:?}"));
    let mut b = [0; 200];
    let n = wire.read(&mut b).unwrap();
    assert!(b[..n].starts_with(b"* OK Gimap ready"));
    let nobody = post::Account { address: "nobody".into(), password: String::new() };
    drop(wire);
    let refused = post::Session::over(post::encrypted(post::HOST, 993).unwrap_or_else(|e| panic!("{e:?}")), &nobody).map(|_| ());
    println!("without a password: {refused:?}");
}

#[test]
fn pictures_are_read_on_any_thread() {
    let read = || picture::from_png(include_bytes!("../assets/flag.png")).map(|p| (p.width, p.height));
    assert_eq!(std::thread::spawn(read).join().unwrap().unwrap(), (300, 280));
}

#[test]
fn menus_have_their_place() {
    use windows::Win32::Foundation::{POINT, RECT};
    let r = |left, top, right, bottom| RECT { left, top, right, bottom };
    let (free, mouse) = (r(0, 0, 1000, 800), POINT { x: 300, y: 200 });
    let at = |wanted, parent, size| {
        let p = menus::place(wanted, mouse, parent, size, free);
        (p.left, p.top, p.right, p.bottom)
    };
    assert_eq!(at(r(300, 200, 500, 500), None, (148, 236)), (300, 200, 448, 436));
    // Windows opened it upwards and to the left.
    assert_eq!(at(r(100, 0, 300, 200), None, (148, 150)), (152, 50, 300, 200));
    // It never leaves the screen, even if it is larger.
    assert_eq!(at(r(950, 700, 990, 790), None, (148, 236)), (852, 564, 1000, 800));
    assert_eq!(at(r(300, 200, 500, 900), None, (148, 900)), (300, 0, 448, 900));
    // Beside the row that it opens from, or on the other side.
    assert_eq!(at(r(0, 0, 0, 0), Some((r(300, 200, 448, 436), 247)), (148, 100)), (445, 246, 593, 346));
    assert_eq!(at(r(0, 0, 0, 0), Some((r(800, 200, 948, 436), 247)), (148, 100)), (655, 246, 803, 346));
    assert_eq!(menus::words("Save && &Close\tCtrl+S"), ("Save & Close".into(), "Ctrl+S".into()));
    // "Properties" for an icon on the desktop, where the numbers begin at 1 or at 0x7901.
    let rows = |ids: &[u32]| ids.iter().map(|id| menus::Row { id: *id, ..Default::default() }).collect::<Vec<_>>();
    assert!(menus::is_properties(&rows(&[0x7912, 0x7914]), 1) && menus::is_properties(&rows(&[0x12, 0x14]), 1));
    assert!(!menus::is_properties(&rows(&[0x14, 0x12]), 0) && !menus::is_properties(&rows(&[0x14, 0x12]), 1));
}

/// Only reads. Prints how many are chosen, and not which.
#[test]
#[ignore = "asks the real desktop"]
fn desktop_tells_what_is_chosen() {
    // SAFETY: once on this thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    println!("chosen: {:?}", folders::on_desktop().map(|c| c.len()));
}

/// The menu of the design, and a longer one that scrolls.
#[test]
#[ignore = "needs a graphics card"]
fn shot_menus() {
    use menus::Row;
    #[derive(Default)]
    struct Show(Option<ImageId>, Vec<Row>, f32);
    impl App for Show {
        fn setup(&mut self, ctx: &mut Context) {
            look::setup(ctx);
            self.0 = Some(menus::paper().upload(ctx));
        }
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let screen = ctx.screen;
            region(ctx, "menus", screen, |ui| {
                ui.painter().gradient(screen, 0.0, Color::hex(0x1A4FAE), Color::hex(0x6FA8E8), vec2(1.0, 0.0));
                let size = menus::size(ui, &self.1);
                let last = self.1.len() - 1;
                menus::draw(ui, Rect::from_min_size(vec2(2.5, 2.0), vec2(size.x, size.y.min(238.0))), &self.1, Some(last), self.2, self.0.unwrap(), None);
            });
        }
    }
    let row = |text: &str| Row { text: text.trim_end_matches('>').into(), line: text.is_empty(), sub: text.ends_with('>'), ..Default::default() };
    let mut s = Show(None, ["Open", "Print", "Open With>", "", "Send to>", "", "Cut", "Copy", "", "Create Shortcut", "Delete", "Rename", "", "Properties"].map(row).to_vec(), 0.0);
    assert_eq!(menus::places(&s.1).last(), Some((13, 212.0, 23.0)));
    let mut h = Headless::new(620, 972, 4.0).unwrap();
    s.setup(&mut h.ctx);
    (0..3).for_each(|_| h.step(&mut s, 0.04, &[]));
    save(&h, "menu0.rgba");
    s.1.extend((0..6).map(|n| Row { text: format!("Number {n}"), keys: "Ctrl+N".into(), on: n % 2 == 0, off: n % 3 == 0, ..Default::default() }));
    s.2 = 100.0;
    (0..3).for_each(|_| h.step(&mut s, 0.04, &[]));
    save(&h, "menu1.rgba");
}

#[test]
fn favorites_are_kept() {
    use files::{Place, favorites::{read, typed, write}};
    use pins::Favorite;
    use shelf::{Kind, When};
    let one = |name: &str, to: &str, bar| Favorite { name: name.into(), to: to.into(), bar };
    let text = "labels = below\nfolder = C:\\Work\nbar = Mail | my Mail\nfavorite = A | https://a.example/?x=1|2\nfavorite = nothing\n";
    let mut p = Pins::parse(text);
    assert_eq!(p.write(), text);
    assert_eq!(p.favorites(), [one("Mail", "my Mail", true), one("A", "https://a.example/?x=1|2", false), one("Work", "C:\\Work", false)]);
    // A pinned folder stays in the sidebar when it also comes on the bar.
    p.set_favorite(Some("C:\\Work"), one("Job | x\nhide = y", "C:\\work", true));
    assert_eq!(p.write(), format!("{text}bar = Job / x hide = y | C:\\work\n"));
    assert_eq!(p.favorites().len(), 3);
    // Changed, one keeps its place and there is never a second one that leads to the same.
    p.set_favorite(Some("my Mail"), one("A", "https://a.example/?x=1|2", true));
    assert_eq!(p.favorites().iter().map(|f| &f.name[..]).collect::<Vec<_>>(), ["A", "Job | x\nhide = y"]);
    p.drop_favorite("c:\\WORK");
    assert!(p.below());
    p.set_below(false);
    p.0.rotate_right(1);
    assert_eq!(p.write(), "folder = C:\\Work\nlabels = beside\nbar = A | https://a.example/?x=1|2\nfavorite = nothing\n".trim_start_matches("folder = C:\\Work\n"));

    let filter = shelf::Filter { kind: Some(Kind::Picture), letters: Some(('A', 'G')), when: When::Days(7), text: "a > b".into(), ..Default::default() };
    let all = [
        Place::Stuff,
        Place::Contacts,
        Place::Find(None, filter),
        Place::Find(Some("C:\\a".into()), shelf::Filter { when: When::Year(2024), ..Default::default() }),
        Place::Find(None, Default::default()),
    ];
    for place in all {
        assert_eq!(read(&write(&place).unwrap()), Some(place));
    }
    assert_eq!((read("find>x"), read("C:\\Windows"), write(&Place::Search)), (None, None, None));
    assert_eq!(typed(" example.com/a ").as_deref(), Some("https://example.com/a"));
    assert_eq!(typed("\"C:\\Windows\"").as_deref(), Some("C:\\Windows"));
    assert_eq!(["", "word", "a b.c", "C:\\no such folder.x", "javascript:a.b", "x..y", "..\\a.b"].map(typed), [const { None }; 7]);
    assert_eq!(files::search::web("a&b \u{e9}"), "https://www.google.com/search?q=a%26b%20%C3%A9");
}

/// A window with favorites and contacts of its own.
fn with_favorites(demo: &Demo, place: files::Place, size: (u32, u32), scale: f32) -> (Headless, files::Files) {
    // SAFETY: these tests run alone in their process.
    unsafe { std::env::set_var("APPDATA", demo.0.join("settings")) };
    let folder = demo.0.join("Photos");
    let lines = format!(
        "person = Ichiro Budget | ichiro@example.com | 555 0100 | Designer\nfolder = {}\nbar = google.com | https://www.google.com\nfavorite = my Mail | my Mail\nfavorite = Weather | https://weather.example\nfavorite = pictures from this week | find>pictures>>7 days>>\nfavorite = Shopping list | {}\nfavorite = my Contacts | my Contacts\nfavorite = my Music | my Music\n",
        folder.display(),
        demo.0.join("Shopping list.txt").display()
    );
    pins::edit(|p| *p = Pins::parse(&lines)).unwrap();
    let mut h = Headless::new(size.0, size.1, scale).unwrap();
    let mut f = files::Files::new(place);
    f.places = vec![(demo.0.clone(), "my Files"), (demo.0.join("Old letters"), "my Documents"), (folder, "my Music")];
    f.places.iter_mut().filter(|p| p.1 == "my Files").for_each(|p| p.1 = "my Downloads");
    f.finds.folder = Some(demo.0.join("recent"));
    f.setup(&mut h.ctx);
    (h, f)
}

/// A picture as it is kept of a website.
fn demo_look() -> picture::Picture {
    let rgba = (0..240 * 180).flat_map(|i| if i / 240 < 40 { [200, 30, 40, 255] } else if i % 240 < 70 { [40, 120, 60, 255] } else { [250, 250, 240, 255] }).collect();
    picture::Picture { width: 240, height: 180, rgba }
}

/// Links as Windows makes them for files that were opened.
fn links(demo: &Demo, names: &[&str]) {
    let to = demo.0.join("recent");
    std::fs::create_dir_all(&to).unwrap();
    let text = |p: PathBuf| p.to_string_lossy().replace('\'', "''");
    let lines: Vec<String> = names
        .iter()
        .map(|n| format!("$l = $s.CreateShortcut('{}'); $l.TargetPath = '{}'; $l.Save(); Start-Sleep -Milliseconds 30", text(to.join(format!("{n}.lnk"))), text(demo.0.join(n))))
        .collect();
    let script = format!("$s = New-Object -ComObject WScript.Shell; {}", lines.join("; "));
    assert!(std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status().unwrap().success());
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_search() {
    use files::Place;
    let demo = Demo::new("search shot");
    links(&demo, &["Setup.exe", "Trip.pptx", "Budget 2026.xlsx", "Picture 1.png", "Letter to the landlord about the broken window.docx", "Song.mp3", "Photos", "Picture 2.png"]);
    let (mut h, mut f) = with_favorites(&demo, Place::Search, (1820, 1470), 2.0);
    f.keep_look("https://www.google.com", &demo_look());
    f.keep_look("https://weather.example", &demo_look());
    run_for(&mut h, &mut f, 2.0);
    save(&h, "search1.rgba");
    f.go(Place::Find(None, shelf::Filter { text: "budget".into(), ..Default::default() }));
    run_for(&mut h, &mut f, 1.0);
    f.favorite_act(files::favorites::Do::List, h.ctx.time);
    run_for(&mut h, &mut f, 1.0);
    save(&h, "search2.rgba");
    f.favorite_act(files::favorites::Do::Edit(f.favs.all[0].clone()), 0.0);
    run_for(&mut h, &mut f, 0.5);
    save(&h, "search3.rgba");
    f.favs.edits = None;
    f.favorite_act(files::favorites::Do::Below(true), 0.0);
    f.go(Place::Search);
    run_for(&mut h, &mut f, 1.0);
    save(&h, "search6.rgba");
    f.favorite_act(files::favorites::Do::List, h.ctx.time);
    run_for(&mut h, &mut f, 0.5);
    save(&h, "search7.rgba");
    for (n, w, high) in [(4, 560, 380), (5, 1920, 1080)] {
        let (mut h, mut f) = with_favorites(&demo, Place::Search, (w, high), 1.0);
        run_for(&mut h, &mut f, 1.0);
        save(&h, &format!("search{n}.rgba"));
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn search_and_favorites_can_be_used() {
    use files::{Place, favorites::Do};
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("favorites");
    links(&demo, &["Trip.pptx", "Photos", "Song.mp3"]);
    std::fs::remove_file(demo.0.join("Trip.pptx")).unwrap();
    let (mut h, mut f) = with_favorites(&demo, Place::Folder(demo.0.clone()), (910, 735), 1.0);
    run_for(&mut h, &mut f, 0.4);
    let send = |h: &mut Headless, f: &mut files::Files, events: &[Event]| {
        events.iter().for_each(|e| h.step(f, 0.02, std::slice::from_ref(e)));
        run_for(h, f, 0.3);
    };
    let text = |t: &str| Event::Text(t.into());
    // The magnifier opens the page, where one can type at once.
    click_at(&mut h, &mut f, 230.0, 53.0, 1);
    run_for(&mut h, &mut f, 1.0);
    assert_eq!(f.place, Place::Search);
    // Neither folders nor what is gone.
    assert_eq!(f.finds.recent.iter().map(|e| &e.name[..]).collect::<Vec<_>>(), ["Song.mp3"]);
    send(&mut h, &mut f, &[text("budget"), Event::Key(Key::Enter)]);
    run_for(&mut h, &mut f, 0.5);
    assert!(matches!(&f.place, Place::Find(None, w) if w.text == "budget"), "{:?}", f.place);
    // The search becomes a favorite on the bar.
    let star = |f: &files::Files| f.favs.button.center();
    let c = star(&f);
    click_at(&mut h, &mut f, c.x, c.y, 1);
    assert!(f.favs.open.is_some());
    click_at(&mut h, &mut f, c.x, c.y, 1);
    assert!(f.favs.open.is_none());
    click_at(&mut h, &mut f, c.x, c.y, 1);
    let b = f.favs.button;
    click_at(&mut h, &mut f, b.max.x - 60.0, b.max.y + 24.0, 1);
    assert!(f.favs.edits.is_some() && f.favs.open.is_none());
    f.favs.edits.as_mut().unwrap().new.bar = true;
    send(&mut h, &mut f, &[Event::Key(Key::Enter)]);
    assert!(f.favs.edits.is_none());
    let kept = pins::load().unwrap().favorites();
    let mine = kept.iter().find(|p| p.to == "find>>>>>budget").unwrap().clone();
    assert!(mine.bar && f.favs.all == kept);
    // Escape and a wrong address keep nothing.
    f.go(Place::Search);
    run_for(&mut h, &mut f, 0.3);
    let c = star(&f);
    click_at(&mut h, &mut f, c.x, c.y, 1);
    let b = f.favs.button;
    click_at(&mut h, &mut f, b.max.x - 60.0, b.max.y + 24.0, 1);
    run_for(&mut h, &mut f, 0.2);
    send(&mut h, &mut f, &[text("Site"), Event::Key(Key::Tab), text("no address"), Event::Key(Key::Enter)]);
    assert_eq!(f.favs.edits.as_ref().map(|e| (&e.new.name[..], &e.new.to[..])), Some(("Site", "no address")));
    send(&mut h, &mut f, &[Event::Key(Key::Escape)]);
    assert!(f.favs.edits.is_none() && pins::load().unwrap().favorites() == kept);
    // One leads back to the search, another to a folder.
    f.favorite_act(Do::Open(mine.to.clone()), 0.0);
    assert!(matches!(&f.place, Place::Find(None, w) if w.text == "budget"));
    f.favorite_act(Do::Open(demo.0.join("Photos").to_string_lossy().into_owned()), 0.0);
    assert_eq!(f.place, Place::Folder(demo.0.join("Photos")));
    // A folder also comes into the sidebar, and goes from both.
    let letters = demo.0.join("Old letters");
    f.go(Place::Folder(letters.clone()));
    click_at(&mut h, &mut f, 90.0, 252.0, 1);
    run_for(&mut h, &mut f, 0.2);
    assert_eq!(f.favs.edits.as_ref().map(|e| &e.new.to[..]), letters.to_str());
    send(&mut h, &mut f, &[Event::Key(Key::Enter)]);
    let count = || pins::load().unwrap().0.iter().filter(|l| matches!(l, Line::Folder(p) if *p == letters)).count();
    assert_eq!((count(), f.favs.all.iter().filter(|p| p.is(&letters.to_string_lossy())).count()), (1, 1));
    f.favorite_act(Do::Delete(letters.to_string_lossy().into_owned()), 0.0);
    assert_eq!((count(), f.favs.all.len()), (0, kept.len()));
    // Labels below the icons, from the menu of the star, and the star still opens its list.
    let c = star(&f);
    h.step(&mut f, 0.02, &[Event::PointerMoved(c), Event::SecondaryDown]);
    run_for(&mut h, &mut f, 0.3);
    click_at(&mut h, &mut f, c.x + 40.0, c.y + 36.0, 1);
    run_for(&mut h, &mut f, 0.2);
    assert!(f.favs.below && pins::load().unwrap().below());
    let c = star(&f);
    click_at(&mut h, &mut f, c.x, c.y, 1);
    assert!(f.favs.open.is_some());
    click_at(&mut h, &mut f, c.x, c.y, 1);
    f.favorite_act(Do::Below(false), 0.0);
    assert_eq!(pins::load().unwrap().0.iter().filter(|l| matches!(l, Line::Below(_))).count(), 1);
    f.favorite_act(Do::Bar(mine.clone()), 0.0);
    assert!(!f.favs.all.iter().any(|p| p.is(&mine.to) && p.bar));
    f.favorite_act(Do::Delete(mine.to.clone()), 0.0);
    assert_eq!(f.favs.all.len(), kept.len() - 1);
    // The magnifier goes off the bar with its menu, what is next takes its place, and the star brings it back.
    f.go(Place::Panel);
    run_for(&mut h, &mut f, 0.5);
    h.step(&mut f, 0.02, &[Event::PointerMoved(vec2(230.0, 53.0)), Event::SecondaryDown]);
    run_for(&mut h, &mut f, 0.3);
    click_at(&mut h, &mut f, 260.0, 66.0, 1);
    run_for(&mut h, &mut f, 0.3);
    assert_eq!(f.favs.off, ["Search"]);
    assert!(pins::load().unwrap().hides("bar Search") && !pins::load().unwrap().hides("Search"));
    click_at(&mut h, &mut f, 230.0, 53.0, 1);
    assert_eq!(f.place, Place::Mail);
    f.favorite_act(Do::First("Search"), 0.0);
    assert!(f.favs.off.is_empty());
    // A picture of a website stays as long as its favorite.
    let site = f.favs.all.iter().find(|p| p.is("https://www.google.com")).unwrap().to.clone();
    let sites = || std::fs::read_dir(pins::file().with_file_name("sites")).unwrap().count();
    f.keep_look("http://google.com/", &demo_look());
    f.keep_look("https://elsewhere.example", &demo_look());
    assert_eq!(sites(), 2);
    f.read_favorites();
    assert_eq!(sites(), 1);
    f.favorite_act(Do::Delete(site), 0.0);
    assert_eq!(sites(), 0);
}

#[test]
fn links_are_read() {
    let demo = Demo::new("links");
    links(&demo, &["Trip.pptx", "Photos"]);
    std::fs::remove_file(demo.0.join("Trip.pptx")).unwrap();
    let link = |n: &str| demo.0.join("recent").join(format!("{n}.lnk"));
    let start = std::time::Instant::now();
    assert_eq!(shell::target(&link("Photos")).map(|p| p.is_dir()), Some(true));
    // One whose file is gone must not hold up the window.
    assert!(shell::linked(&link("Trip.pptx")).is_some_and(|p| p.ends_with("Trip.pptx")));
    assert_eq!((shell::target(&link("Trip.pptx")), shell::linked(&demo.0.join("notes"))), (None, None));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn programs_have_a_category() {
    let of = |name: &str| apps::KINDS[apps::kind(name)];
    for (name, kind) in [
        ("Notepad", "Accessories"),
        ("7-Zip File Manager", "Accessories"),
        ("Voice access", "Accessories"),
        ("Discord", "Communications"),
        ("Windows Media Player Legacy", "Entertainment"),
        ("REAPER (x64) (create new project)", "Entertainment"),
        ("Solitaire & Casual Games", "Games"),
        ("Adobe Photoshop 2026", "Imaging"),
        ("Google Chrome", "Internet"),
        ("Word", "Productivity"),
        ("Visual Studio Code", "Development"),
        ("Task Manager", "System Tools"),
        ("Swordfish", "More Programs"),
    ] {
        assert_eq!(of(name), kind, "{name}");
    }
    assert!(apps::runs("Microsoft.Paint_8wekyb3d8bbwe!App") && !apps::runs("https://docs.python.org/3.15/") && !apps::runs("C:\\Rar\\Rar.TXT"));
}

fn some_programs() -> Vec<apps::Program> {
    let all = [("Bridge", 0), ("Discord", 40), ("Notepad", 3), ("Paint", 9), ("Calculator", 7), ("Slack", 0)];
    all.map(|(n, uses)| apps::Program { app: apps::App { name: n.into(), id: n.into() }, kind: apps::kind(n), uses, last: 0 }).into()
}

#[test]
fn programs_are_grouped_and_settings_found() {
    use files::{panel, programs};
    let all = some_programs();
    let groups = |only, text: &str, letters, often| programs::groups(&all, only, &shelf::Filter { text: text.into(), letters, ..Default::default() }, often);
    assert_eq!(groups(None, "", None, false), [(0, vec![2, 4]), (1, vec![1, 5]), (4, vec![3]), (9, vec![0])]);
    assert_eq!(groups(Some(0), "", None, true), [(0, vec![4, 2])]);
    assert_eq!(groups(None, " PA", None, false), [(0, vec![2]), (4, vec![3])]);
    assert_eq!(groups(None, "", Some(('A', 'G')), false), [(0, vec![4]), (1, vec![1]), (9, vec![0])]);
    assert_eq!(panel::find("").len(), panel::PAGES.len());
    assert_eq!(panel::find("BLUEtooth").iter().map(|c| (c.0.0, c.1.len())).collect::<Vec<_>>(), [("Devices", 1)]);
    assert_eq!(panel::find("security")[0].1.len(), 4);
    assert!(panel::find("no such thing").is_empty());
}

#[test]
#[ignore = "needs a graphics card and lists the installed programs"]
fn shot_programs() {
    use files::Place;
    let demo = Demo::new("programs shot");
    let (mut h, mut f) = with_favorites(&demo, Place::Programs(None), (1820, 1470), 2.0);
    run_for(&mut h, &mut f, 5.0);
    save(&h, "programs1.rgba");
    f.progs.tiles = true;
    run_for(&mut h, &mut f, 2.0);
    save(&h, "programs2.rgba");
    f.progs.tiles = false;
    f.go(Place::Panel);
    run_for(&mut h, &mut f, 3.0);
    save(&h, "panel1.rgba");
    f.filter.text = "so".into();
    run_for(&mut h, &mut f, 1.0);
    save(&h, "panel2.rgba");
}

#[test]
#[ignore = "needs a graphics card and lists the installed programs"]
fn shot_programs_in_sizes() {
    use files::Place;
    let demo = Demo::new("programs sizes");
    for (n, place) in [(3, Place::Programs(None)), (4, Place::Panel)] {
        for (size, w, high) in [("small", 560, 380), ("full", 1920, 1080)] {
            let (mut h, mut f) = with_favorites(&demo, place.clone(), (w, high), 1.0);
            run_for(&mut h, &mut f, 3.0);
            save(&h, &format!("programs{n}{size}.rgba"));
        }
    }
}

#[test]
#[ignore = "needs a graphics card and lists the installed programs"]
fn programs_and_settings_can_be_used() {
    use files::Place;
    use rust_glass::input::{Event, Key};
    let demo = Demo::new("programs");
    let (mut h, mut f) = with_favorites(&demo, Place::Programs(None), (910, 735), 1.0);
    run_for(&mut h, &mut f, 3.0);
    assert!(f.progs.all.len() > 10 && f.progs.all.iter().all(|p| apps::runs(&p.app.id)));
    f.progs.all = some_programs();
    run_for(&mut h, &mut f, 0.2);
    // The name of a category opens it, and Back leads out.
    click_at(&mut h, &mut f, 316.0, 386.0, 1);
    assert_eq!((f.place.clone(), f.title()), (Place::Programs(Some(0)), "Accessories".into()));
    run_for(&mut h, &mut f, 3.0);
    f.progs.all = some_programs();
    run_for(&mut h, &mut f, 0.2);
    // The menu of the first one, Notepad, pins it.
    let pinned = || pins::load().unwrap().apps().iter().any(|a| a.0 == "Notepad");
    assert!(!pins::load().unwrap().write().contains("app = Notepad"));
    let was = pinned();
    h.step(&mut f, 0.02, &[Event::PointerMoved(vec2(260.0, 235.0)), Event::SecondaryDown]);
    run_for(&mut h, &mut f, 0.3);
    save(&h, "programs5.rgba");
    click_at(&mut h, &mut f, 300.0, 282.0, 1);
    assert_ne!(pinned(), was);
    h.step(&mut f, 0.02, &[Event::Key(Key::Backspace)]);
    run_for(&mut h, &mut f, 0.3);
    assert_eq!(f.place, Place::Programs(None));
    // Letters and words narrow it down.
    click_at(&mut h, &mut f, 40.0, 412.0, 1);
    assert_eq!(f.filter.letters, Some(('A', 'G')));
    click_at(&mut h, &mut f, 85.0, 369.0, 1);
    h.step(&mut f, 0.02, &[Event::Text("calc".into())]);
    run_for(&mut h, &mut f, 0.2);
    assert_eq!(f.filter.text, "calc");
    // The control panel has a way back to the programs, and can be a favorite.
    f.go(Place::Panel);
    run_for(&mut h, &mut f, 2.0);
    assert!(f.panel.len() > 10 && f.panel.iter().all(|a| a.id.starts_with("::")), "{:?}", f.panel);
    click_at(&mut h, &mut f, 80.0, 273.0, 1);
    assert_eq!(f.place, Place::Programs(None));
    for place in [Place::Panel, Place::Programs(None)] {
        assert_eq!(files::favorites::read(&files::favorites::write(&place).unwrap()), Some(place));
    }
}

/// What was kept under the old name comes along once, and never over something newer.
#[test]
fn moves_in_from_the_old_name() {
    let demo = Demo::new("moving");
    let (old, new) = (demo.0.join(shelf::OLD_NAME), demo.0.join(shelf::NAME));
    pins::move_in(&new).unwrap();
    assert!(!new.exists());
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("pins.txt"), "a pin").unwrap();
    std::fs::write(old.join("note.txt"), "a note").unwrap();
    pins::move_in(&new).unwrap();
    assert_eq!((std::fs::read_to_string(new.join("pins.txt")).unwrap(), std::fs::read_to_string(new.join("note.txt")).unwrap()), ("a pin".into(), "a note".into()));
    assert!(old.join("pins.txt").exists() && !demo.0.join("LongDays.part").exists());
    std::fs::write(new.join("pins.txt"), "newer").unwrap();
    pins::move_in(&new).unwrap();
    assert_eq!(std::fs::read_to_string(new.join("pins.txt")).unwrap(), "newer");
}

#[test]
fn knows_which_login_is_on() {
    use login::{Do, Login, State, state};
    let windows = ["%SystemRoot%\\system32\\Windows.UI.Logon.dll", "%SystemRoot%\\system32\\logoncontroller.dll"].map(String::from);
    let ours = ["C:\\WINDOWS\\system32\\LonghornLogin.dll"; 2].map(String::from);
    let other = ["C:\\x\\AuthUX.dll"; 2].map(String::from);
    assert_eq!([(&windows, false, true), (&windows, false, false), (&ours, true, true), (&ours, false, true), (&other, false, true)].map(|(p, t, b)| state(p, t, b)), [State::Off, State::Missing, State::Trial, State::On, State::Foreign]);
    // Half of ours can still be taken back.
    assert_eq!(state(&[windows[0].clone(), ours[1].clone()], false, true), State::On);
    // Nobody can keep it without a trial before.
    let has = |state, what| Login::new(state, String::new()).choices().iter().any(|c| c.1 == what);
    assert!(!has(State::Off, Do::Keep) && has(State::Trial, Do::Keep) && has(State::Trial, Do::Undo) && has(State::On, Do::Undo));
}

/// Windows of the Explorer that stay minimized, with folders made for this.
#[test]
fn new_programs_are_marked_until_they_are_opened() {
    let day = 24 * 3600;
    // The first time, nothing is new.
    let (file, new) = fresh::merge(None, &[("a", false), ("b c", true)], 100 * day);
    assert_eq!((file.as_str(), new.len()), ("0 a\n0 b c\n", 0));
    let (file, new) = fresh::merge(Some(&file), &[("a", false), ("b c", true), ("d", false)], 101 * day);
    assert_eq!(new, ["d"]);
    let all = [("a", false), ("b c", true), ("d", false), ("e", false)];
    let (file, new) = fresh::merge(Some(&file), &all, 102 * day);
    assert_eq!(new, ["e", "d"]);
    // Opened, and later too old.
    let opened = [("a", false), ("d", true), ("e", false)];
    let (after, new) = fresh::merge(Some(&file), &opened, 103 * day);
    assert_eq!(new, ["e"]);
    assert!(after.contains("0 d\n"));
    assert!(fresh::merge(Some(&file), &all, 120 * day).1.is_empty());
    // With the file.
    assert!(fresh::find(&all[..2]).is_empty());
    assert_eq!(fresh::find(&all).len(), 2);
    fresh::opened("d");
    assert_eq!(fresh::find(&all), ["e"]);
}

#[test]
fn folders_come_as_windows_writes_them() {
    // What is left of "C:\\" in quotes.
    assert_eq!(folders::asked("C:\""), "C:\\");
    assert_eq!(folders::asked("C:\\"), "C:\\");
    assert_eq!(folders::asked("D:\\a b\\c"), "D:\\a b\\c");
    assert_eq!(folders::asked("\\\\pc\\share"), "\\\\pc\\share");
}

#[test]
#[ignore = "opens windows of the Explorer"]
fn folders_of_the_explorer_are_taken() {
    use folders::{Shows, is_explorer, look, take};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{HSTRING, w};
    let demo = Demo::new("taking");
    let title = demo.0.file_name().unwrap().to_string_lossy().into_owned();
    let open = |what: &std::path::Path| unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWMINNOACTIVE);
    };
    let find = |title: &str| {
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(25));
            for name in [title.to_string(), format!("{title} - File Explorer")] {
                if let Ok(h) = unsafe { FindWindowW(w!("CabinetWClass"), &HSTRING::from(name)) } {
                    return h;
                }
            }
        }
        panic!("no window {title}")
    };
    let gone = |h: HWND| (0..100).any(|_| { std::thread::sleep(Duration::from_millis(30)); !unsafe { IsWindow(Some(h)) }.as_bool() });
    open(&demo.0);
    let h = find(&title);
    assert!(is_explorer(h));
    let since = Instant::now();
    assert_eq!(look(h), Shows::Folder(demo.0.clone(), None));
    println!("read in {:?}", since.elapsed());
    let took = std::cell::RefCell::new(None);
    assert!(take(h, |f, c| {
        *took.borrow_mut() = Some((f.map(PathBuf::from), c.map(PathBuf::from)));
        None
    }));
    assert_eq!(took.take(), Some((Some(demo.0.clone()), None)));
    assert!(gone(h), "it closes");
}

#[test]
#[ignore = "needs a graphics card"]
fn shot_login() {
    use login::{Login, SIZE, State};
    for (n, state) in [State::Off, State::Trial, State::On, State::Foreign].into_iter().enumerate() {
        let mut h = Headless::new(SIZE.x as u32, SIZE.y as u32, 1.0).unwrap();
        h.ctx.clear_color = Color::TRANSPARENT;
        let mut l = Login::new(state, if n == 1 { "It is on. Press Ctrl+Alt+Del to look at it, then Cancel. After that, press Win+L and sign in.".into() } else { String::new() });
        l.setup(&mut h.ctx);
        (0..5).for_each(|_| h.step(&mut l, 0.05, &[]));
        save(&h, &format!("login{n}.rgba"));
    }
}
