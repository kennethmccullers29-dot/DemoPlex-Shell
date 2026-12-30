//! A desktop for Windows 11 in the style of the Longhorn "Days" concept. Without arguments this is the
//! parent, which starts itself once for each piece: the taskbar, Start and the sidebar, which in turn starts the window for its tiles.
//! File windows are processes of their own too, one for each.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agenda;
mod apps;
mod balloons;
mod bar;
mod browse;
mod camera;
mod cube;
mod desk;
mod files;
mod flyout;
mod fluxer;
mod folders;
mod fresh;
mod live;
mod login;
mod look;
mod mail;
mod media;
mod menus;
mod notes;
mod parent;
mod photos;
mod picture;
mod piece;
mod post;
mod retouch;
mod send;
mod online;
mod pins;
mod player;
mod preview;
mod shelf;
mod shell;
mod properties;
mod side;
mod songs;
mod sounds;
mod spectrum;
mod stage;
mod start;
mod tiles;
#[cfg(test)]
mod tests;
mod web;
mod window;
mod write;
mod windows_list;

use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

fn main() -> Result<(), String> {
    start_up()?;
    piece::end()
}

fn start_up() -> Result<(), String> {
    // SAFETY: a plain call before any window exists. It fails only if this is already set.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => parent::run(),
        ["--restore"] => {
            desk::restore();
            folders::restore();
            Ok(())
        }
        // These go on when the shell ends, for Windows may still be copying something for them.
        ["folder"] => folders::open(None),
        ["folder", what] => folders::open(Some(folders::asked(what).into())),
        ["files"] => files::run(None, None),
        ["files", folder] => files::run(Some(folder.into()), None),
        ["files", folder, chosen] => files::run(Some(folder.into()), Some(chosen.into())),
        ["msn"] => files::run_msn(files::msn::HOME),
        ["msn", url] => files::run_msn(url),
        ["write", what] => write::run(what),
        ["fluxer"] => fluxer::run(0),
        ["fluxer", channel] => fluxer::run(channel.parse().map_err(|_| "not a channel")?),
        ["login"] => login::run(),
        ["player"] => media::run(None),
        ["player", list, at, from] => media::run(Some((list, at, from))),
        ["properties", _, ..] => properties::run(args[1..].iter().map(Into::into).collect()),
        [name, pid] => {
            piece::end_with(pid.parse().map_err(|_| "not a process id")?, match name {
                "bar" => Some(desk::restore),
                "folders" => Some(folders::restore),
                _ => None,
            });
            match name {
                "bar" => bar::run(),
                "start" => start::run(),
                "side" => side::run(),
                "music" => flyout::run(),
                "menus" => menus::run(),
                "folders" => folders::run(),
                "balloons" => balloons::run(),
                "preview" => preview::run(),
                "tiles" => tiles::run(),
                _ => Err(format!("no piece is called {name}")),
            }
        }
        _ => Err("usage: longdays [--restore]".into()),
    }
}
