//! New versions, from the repository's `builds` branch: looking for one, and handing over to its
//! setup. `packaging/windows/publish.sh` puts them there.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The repository's files as they are, after which comes a branch or a commit. A branch's can be a few
/// minutes old, a commit's never are.
const FILES: &str = "https://raw.githubusercontent.com/maddreer/Nightglass";
/// Which commit each branch is at, as git itself asks for it: always the newest.
const TIPS: &str = "https://github.com/maddreer/Nightglass.git/info/refs?service=git-upload-pack";
const PAGE: &str = "https://github.com/maddreer/Nightglass";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// Where people get it, for a copy that can't update itself.
    pub page: String,
    /// The setup's address and SHA-256.
    setup: (String, String),
    /// The setup itself, once it is here and checked.
    ready: Option<Arc<Vec<u8>>>,
}

/// How the last look went, in words for the settings page.
static STATE: Mutex<String> = Mutex::new(String::new());

pub fn state() -> String {
    let state = STATE.lock().unwrap().clone();
    if state.is_empty() { "Finds new versions by itself, and installs them when Nightglass closes".into() } else { state }
}

pub fn note(text: impl Into<String>) {
    *STATE.lock().unwrap() = text.into();
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(concat!("Nightglass/", env!("CARGO_PKG_VERSION"))).build()?)
}

/// The latest release, if it is newer than this copy.
pub async fn check() -> Result<Option<Release>> {
    let client = client()?;
    let tips = match client.get(TIPS).send().await.and_then(|a| a.error_for_status()) {
        Ok(answer) => answer.text().await.unwrap_or_default(),
        Err(_) => String::new(),
    };
    let at = tip(&tips).unwrap_or("builds");
    let answer = client.get(format!("{FILES}/{at}/latest.json")).send().await?;
    // Nothing published yet.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(read(&serde_json::from_slice(&answer.error_for_status()?.bytes().await?)?, at).filter(|r| newer(&r.version, env!("CARGO_PKG_VERSION"))))
}

/// The commit that `builds` is at, from git's list of `<length><commit> <branch>` lines.
fn tip(tips: &str) -> Option<&str> {
    let line = tips.lines().find_map(|l| l.strip_suffix(" refs/heads/builds"))?;
    line.get(4..).filter(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn read(latest: &Value, at: &str) -> Option<Release> {
    let text = |key: &str| latest[key].as_str().map(String::from);
    // Only a plain file name: what is fetched stays in the branch.
    let file = text("file").filter(|f| f.ends_with(".exe") && f.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))?;
    let sum = text("sha256").filter(|s| s.len() == 64)?.to_lowercase();
    Some(Release { version: text("version")?, page: PAGE.into(), setup: (format!("{FILES}/{at}/{file}"), sum), ready: None })
}

/// Whether version `a` comes after `b`.
fn newer(a: &str, b: &str) -> bool {
    let numbers = |v: &str| v.split('.').map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a > b)
}

/// The folder of this copy, if the setup put it there: only then can the next one replace it.
fn installed() -> Option<std::path::PathBuf> {
    let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
    (cfg!(windows) && folder.join("uninstall.exe").exists()).then_some(folder)
}

impl Release {
    /// What the settings say about it.
    pub fn words(&self) -> String {
        let how = if self.ready.is_some() {
            "installs when Nightglass closes, or now with the button at the top"
        } else {
            "is ready: the button is at the top of the window"
        };
        format!("Version {} {how}", self.version)
    }

    /// Downloads the setup and checks it. Returns false when this copy can't be updated that way.
    pub async fn fetch(&mut self) -> Result<bool> {
        if installed().is_none() {
            return Ok(false);
        }
        if self.ready.is_none() {
            self.ready = Some(Arc::new(self.download().await?));
        }
        Ok(true)
    }

    async fn download(&self) -> Result<Vec<u8>> {
        let (url, sum) = &self.setup;
        let bytes = client()?.get(url).send().await?.error_for_status()?.bytes().await?;
        let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        ensure!(got == *sum, "the download arrived damaged, please try again");
        Ok(bytes.into())
    }

    /// Starts the setup, if it is here. It waits for the app to quit and replaces it, and then
    /// starts it again if `again` says so.
    pub fn start(&self, again: bool) -> Result<()> {
        let (Some(folder), Some(bytes)) = (installed(), &self.ready) else { return Ok(()) };
        let setup = std::env::temp_dir().join(format!("Nightglass-Setup-{}.exe", self.version));
        std::fs::write(&setup, &**bytes).context("couldn't save the update")?;
        let mut command = std::process::Command::new(&setup);
        command.args(["/S", "/UPDATE"]);
        if !again {
            command.arg("/LATER");
        }
        // NSIS wants the folder last and without quotes, whatever is in it.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::raw_arg(&mut command, format!("/D={}", folder.display()));
        #[cfg(not(windows))]
        command.arg(format!("/D={}", folder.display()));
        command.spawn().context("couldn't start the update")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_are_compared_by_number() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.9.9") && newer("0.3.1", "0.3.0"));
        assert!(!newer("0.3.0", "0.3.0") && !newer("0.2.9", "0.3.0") && !newer("next", "0.3.0") && !newer("", "0.3.0"));
    }

    #[test]
    fn only_a_checked_setup_from_the_branch_counts() {
        let latest = |file: &str, sum: &str| read(&json!({ "version": "9.0.0", "file": file, "sha256": sum }), "builds");
        let sum = "AB".repeat(32);
        assert_eq!(latest("Nightglass-Setup.exe", &sum).unwrap().setup, (format!("{FILES}/builds/Nightglass-Setup.exe"), sum.to_lowercase()));
        for file in ["../../other/main/x.exe", "https://example.com/x.exe", "x.zip", ""] {
            assert_eq!(latest(file, &sum), None);
        }
        assert_eq!(latest("Nightglass-Setup.exe", "ab"), None);
        assert_eq!(read(&json!({ "message": "Not Found" }), "builds"), None);
    }

    #[test]
    fn the_newest_commit_is_found_in_gits_list() {
        let (one, two) = ("a1".repeat(20), "b2".repeat(20));
        let list = format!("001e# service=git-upload-pack\n0000015949{one} HEAD\0multi_ack\n003f{two} refs/heads/builds\n003d{one} refs/heads/main\n0000");
        assert_eq!(tip(&list), Some(&*two));
        assert_eq!(tip("<html>refs/heads/builds</html>"), None);
        assert_eq!(tip("003f../../other refs/heads/builds"), None);
    }

    /// Asks GitHub for real: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn the_published_version_can_be_had() {
        let tips = client().unwrap().get(TIPS).send().await.unwrap().error_for_status().unwrap().text().await.unwrap();
        let at = tip(&tips).expect("a commit");
        let answer = client().unwrap().get(format!("{FILES}/{at}/latest.json")).send().await.unwrap().error_for_status().unwrap().bytes().await.unwrap();
        let release = read(&serde_json::from_slice(&answer).unwrap(), at).expect("a version");
        println!("{release:?}");
        assert!(release.download().await.unwrap().len() > 1_000_000);
    }
}
