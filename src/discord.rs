//! "Listening to Nightglass" on the user's Discord profile, through the local connection the Discord
//! app offers to other programs. Nothing is sent anywhere else, and without Discord nothing happens.

use std::io::{self, Read, Write};
use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use serde_json::{Value, json};

use crate::tidal::{self, Item, Track};

/// Nightglass's application on Discord, which names the status.
const CLIENT_ID: &str = "1587761981690089539";

/// How the last try went, in words for the settings page.
static STATE: Mutex<String> = Mutex::new(String::new());

/// What to say about Discord in the settings while the status is on.
pub fn state() -> String {
    let state = STATE.lock().unwrap().clone();
    if state.is_empty() { "Play a song to show it on your Discord profile".into() } else { state }
}

fn note(text: impl Into<String>) {
    *STATE.lock().unwrap() = text.into();
}

/// The status as last sent, so it is sent again only when it changes.
#[derive(Default)]
pub struct Discord {
    /// The connection's thread, started the first time there is something to show.
    tx: Option<Sender<Value>>,
    /// The track shown and when it started (Unix seconds).
    shown: Option<(u64, i64)>,
}

impl Discord {
    /// Shows `track` as having started at `started` (Unix seconds), or clears the status.
    pub fn show(&mut self, now: Option<(&Track, i64)>) {
        let key = now.map(|(t, started)| (t.id, started));
        // A second or two of drift is the clock, not a seek.
        let same = match (self.shown, key) {
            (Some((a, s)), Some((b, t))) => a == b && (s - t).abs() <= 2,
            (shown, key) => shown == key,
        };
        if same {
            return;
        }
        self.shown = key;
        let activity = now.map_or(Value::Null, |(t, started)| {
            let mut activity = json!({
                "type": 2,
                // The member list's one line names the artist rather than Nightglass.
                "status_display_type": 1,
                "details": fit(&t.title),
                "state": fit(&t.artist),
                "timestamps": { "start": started * 1000, "end": (started + i64::from(t.duration)) * 1000 },
                "buttons": [{ "label": "Open in Tidal", "url": Item::Track(t.id).link() }],
            });
            if let Some(cover) = tidal::image(t.cover.as_deref(), 640) {
                activity["assets"] = json!({ "large_image": cover, "large_text": fit(&t.album) });
            }
            activity
        });
        if self.tx.is_some() || !activity.is_null() {
            let _ = self.tx.get_or_insert_with(spawn).send(activity);
        }
    }
}

/// Text as Discord takes it: from 2 to 128 characters, or it refuses the whole status.
fn fit(text: &str) -> String {
    let mut text: String = text.trim().chars().take(120).collect();
    while text.chars().count() < 2 {
        text.push('\u{2800}');
    }
    text
}

/// The thread that talks to Discord: it connects when there is something to show, and tries again
/// now and then while Discord isn't running.
fn spawn() -> Sender<Value> {
    let (tx, rx) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        let (mut pipe, mut latest, mut nonce) = (None, Value::Null, 0u64);
        loop {
            match rx.recv_timeout(Duration::from_secs(30)) {
                // Quick skips settle into one update: Discord takes only a few every 20 seconds.
                Ok(activity) => {
                    std::thread::sleep(Duration::from_secs(1));
                    latest = rx.try_iter().last().unwrap_or(activity);
                }
                Err(RecvTimeoutError::Timeout) if pipe.is_none() && !latest.is_null() => {}
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            nonce += 1;
            let set = json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id(), "activity": latest }, "nonce": nonce.to_string() });
            // A connection Discord closed is opened again once.
            for last in [false, true] {
                let sent = match &mut pipe {
                    Some(open) => send(open, 1, &set),
                    None => connect().and_then(|open| send(pipe.insert(open), 1, &set)),
                };
                match sent {
                    Ok(_) if latest.is_null() => note(""),
                    Ok(_) => note("Connected: the song playing shows on your Discord profile"),
                    // Discord understood and said no: asking the same thing again won't help.
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => note(format!("Discord refused the status: {e}")),
                    Err(e) => {
                        pipe = None;
                        if last {
                            note(format!("Can't reach the Discord app, trying again every 30 seconds: {e}"));
                        }
                        continue;
                    }
                }
                break;
            }
        }
    });
    tx
}

#[cfg(windows)]
type Pipe = std::fs::File;
#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;

/// Opens the first of Discord's pipes that welcomes this application, or says why none did.
fn connect() -> io::Result<Pipe> {
    let mut failed = io::Error::new(io::ErrorKind::NotFound, "is the desktop app open?");
    for n in 0..10 {
        let tried = open(n).and_then(|mut pipe| send(&mut pipe, 0, &json!({ "v": 1, "client_id": CLIENT_ID })).map(|()| pipe));
        match tried {
            Ok(pipe) => return Ok(pipe),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

#[cfg(windows)]
fn open(n: u32) -> io::Result<Pipe> {
    Pipe::options().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}"))
}

/// Discord's socket, in the first of the folders it may use that has one.
#[cfg(unix)]
fn open(n: u32) -> io::Result<Pipe> {
    let dirs = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(std::env::var_os).map(std::path::PathBuf::from);
    dirs.chain([std::path::PathBuf::from("/tmp")])
        .find_map(|dir| Pipe::connect(dir.join(format!("discord-ipc-{n}"))).ok())
        .ok_or(io::ErrorKind::NotFound.into())
}

/// One message: its kind and length, then the JSON. Discord answers each, and its answer is read:
/// a refusal comes back as `InvalidData`, in Discord's own words.
fn send(pipe: &mut Pipe, op: u32, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    pipe.write_all(&[&op.to_le_bytes()[..], &(body.len() as u32).to_le_bytes(), body.as_bytes()].concat())?;
    loop {
        let mut head = [0; 8];
        pipe.read_exact(&mut head)?;
        let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let mut answer = Vec::new();
        (&mut *pipe).take(number(4).into()).read_to_end(&mut answer)?;
        let answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
        let words = |v: &Value| v["message"].as_str().unwrap_or("no reason given").to_string();
        match number(0) {
            1 if answer["evt"] == "ERROR" => return Err(io::Error::new(io::ErrorKind::InvalidData, words(&answer["data"]))),
            // Something other than the answer, such as news of the account: keep reading for it.
            1 if op == 1 && answer["cmd"] == "DISPATCH" => {}
            1 => return Ok(()),
            // Discord closed the connection, as it does for an application it doesn't know.
            2 => return Err(io::Error::new(io::ErrorKind::ConnectionRefused, words(&answer))),
            // A ping wants its own words back.
            3 => {
                let text = answer.to_string();
                pipe.write_all(&[&4u32.to_le_bytes()[..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat())?;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_fits_what_discord_takes() {
        assert_eq!(fit("Song"), "Song");
        assert_eq!(fit("x").chars().count(), 2);
        assert_eq!(fit("").chars().count(), 2);
        assert_eq!(fit(&"é".repeat(300)).chars().count(), 120);
    }

    #[cfg(unix)]
    #[test]
    fn answers_are_read_and_refusals_reported() {
        let answer = |op: u32, body: Value| {
            let body = body.to_string();
            [&op.to_le_bytes()[..], &(body.len() as u32).to_le_bytes(), body.as_bytes()].concat()
        };
        let ask = |op: u32, answers: Vec<u8>| {
            let (mut ours, mut theirs) = Pipe::pair().unwrap();
            theirs.write_all(&answers).unwrap();
            send(&mut ours, op, &json!({}))
        };
        let ready = answer(1, json!({ "cmd": "DISPATCH", "evt": "READY" }));
        assert!(ask(0, ready.clone()).is_ok());
        assert!(ask(1, [ready, answer(1, json!({ "cmd": "SET_ACTIVITY", "evt": null }))].concat()).is_ok());
        let refused = ask(1, answer(1, json!({ "cmd": "SET_ACTIVITY", "evt": "ERROR", "data": { "code": 4000, "message": "child fails" } }))).unwrap_err();
        assert_eq!((refused.kind(), refused.to_string()), (io::ErrorKind::InvalidData, "child fails".into()));
        let closed = ask(0, answer(2, json!({ "code": 4000, "message": "Invalid Client ID" }))).unwrap_err();
        assert_eq!(closed.to_string(), "Invalid Client ID");
    }
}
