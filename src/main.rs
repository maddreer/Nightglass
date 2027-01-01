#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod art;
mod backdrop;
mod cache;
mod decode;
mod dialogs;
mod discord;
mod engine;
mod equalizer;
#[cfg(windows)]
mod eye;
mod follow;
mod fonts;
mod glass;
mod json;
mod lastfm;
mod leave;
mod links;
mod player;
mod queue;
mod settings;
#[cfg(windows)]
mod signin;
mod skin;
mod solid;
mod spectrum;
mod stream;
mod theme;
mod through;
mod tidal;
mod updates;
mod view;
mod visual;
#[cfg(windows)]
mod web;
mod widgets;

use std::io::Write;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use player::{Cmd, Event, Player};
use tidal::{Quality, Tidal};

pub const CACHE_BYTES: u64 = 2 << 30;
pub const ART_BYTES: u64 = 256 << 20;

/// Where Nightglass keeps its data and cache: beside the program on Windows, so one folder holds all
/// of it; elsewhere in the usual per-user place, since the program's own folder may be read-only.
fn home() -> Result<std::path::PathBuf> {
    if cfg!(windows) {
        return Ok(std::env::current_exe()?.parent().context("the program has no folder")?.into());
    }
    let user = std::path::PathBuf::from(std::env::var_os("HOME").context("no home folder")?);
    Ok(if cfg!(target_os = "macos") {
        user.join("Library/Application Support/Nightglass")
    } else {
        std::env::var_os("XDG_DATA_HOME").map_or_else(|| user.join(".local/share"), Into::into).join("nightglass")
    })
}

fn main() -> Result<()> {
    let dir = home()?;
    let data = dir.join("data");
    std::fs::create_dir_all(&data)?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {
            // One copy at a time: launching again brings the running one's window up.
            let slot = fastframe_instance::Slot::at(&data, "nightglass");
            let guard = match slot.claim("show", app::surface_request) {
                fastframe_instance::Claim::First(guard) => guard,
                _ => return Ok(()),
            };
            let settings = settings::Settings::load(&data);
            let icon = egui::IconData { rgba: theme::logo(256), width: 256, height: 256 };
            let mut viewport = egui::ViewportBuilder::default()
                .with_title("Nightglass")
                .with_icon(icon)
                .with_inner_size([1200.0, 800.0])
                .with_min_inner_size([800.0, 500.0])
                // The app draws its own title bar (see `app::window`).
                .with_decorations(false)
                .with_maximized(settings.maximized);
            if let Some([x, y, width, height]) = settings.window {
                viewport = viewport.with_position([x, y]).with_inner_size([width, height]);
            }
            let options = eframe::NativeOptions { viewport, ..Default::default() };
            eframe::run_native("nightglass", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, &dir, settings)?)))).map_err(|e| anyhow!("{e}"))?;
            drop(guard);
            #[cfg(windows)]
            leave::now();
        }
        // The app starts itself this way to show TIDAL's sign-in page (see `signin`).
        #[cfg(windows)]
        ["sign-in", url] => {
            let icon = winit::window::Icon::from_rgba(theme::logo(64), 64, 64).ok();
            if let Some(address) = signin::window(url, tidal::REDIRECT, icon)? {
                println!("{address}");
            }
        }
        ["play", id, rest @ ..] => {
            let quality = match rest.first() {
                Some(name) => Quality::parse(name).context("quality must be low, high or max")?,
                None => Quality::Max,
            };
            let cache_dir = dir.join("cache");
            std::fs::create_dir_all(&cache_dir)?;
            cache::evict(&cache_dir, CACHE_BYTES)?;
            let rt = tokio::runtime::Runtime::new()?;
            let tidal = rt.block_on(Tidal::load(&tidal::session_path(&data)))?;
            let reader = {
                let _runtime = rt.enter();
                stream::track(&tidal, &cache_dir, id.parse()?, quality)?
            };
            let (tx, rx) = channel();
            let player = Player::start(None, move |e| {
                let _ = tx.send(e);
            });
            player.send(Cmd::Load((Box::new(decode::Decoder::open(reader)?), 1.0), true, None));
            loop {
                match rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(Event::Ended) | Err(RecvTimeoutError::Disconnected) => break,
                    Ok(Event::Error(e)) => bail!(e),
                    Ok(Event::Advanced(_) | Event::Forgotten) => {}
                    Err(RecvTimeoutError::Timeout) => {
                        let (_, format) = player.status.format.lock().unwrap().clone();
                        print!("\r{:>5.0}s {format}", player.status.position());
                        std::io::stdout().flush()?;
                    }
                }
            }
            println!();
        }
        _ => eprintln!("usage: nightglass [play <track-id> [low|high|max]]"),
    }
    Ok(())
}
