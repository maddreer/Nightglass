//! New versions, from the repository's `builds` branch: looking for one, and handing over to its
//! setup. `packaging/windows/publish.sh` puts them there.

use std::sync::Mutex;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The branch's files as they are. GitHub may show an older `latest.json` for a few minutes.
const BUILDS: &str = "https://raw.githubusercontent.com/maddreer/Nightglass/builds";
const PAGE: &str = "https://github.com/maddreer/Nightglass";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// Where people get it, for a copy that can't update itself.
    pub page: String,
    /// The setup's address and SHA-256.
    setup: (String, String),
}

/// How the last look went, in words for the settings page.
static STATE: Mutex<String> = Mutex::new(String::new());

pub fn state() -> String {
    let state = STATE.lock().unwrap().clone();
    if state.is_empty() { "Looks for a new version when Nightglass starts".into() } else { state }
}

pub fn note(text: impl Into<String>) {
    *STATE.lock().unwrap() = text.into();
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(concat!("Nightglass/", env!("CARGO_PKG_VERSION"))).build()?)
}

/// The latest release, if it is newer than this copy.
pub async fn check() -> Result<Option<Release>> {
    let answer = client()?.get(format!("{BUILDS}/latest.json")).send().await?;
    // Nothing published yet.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(read(&serde_json::from_slice(&answer.error_for_status()?.bytes().await?)?).filter(|r| newer(&r.version, env!("CARGO_PKG_VERSION"))))
}

fn read(latest: &Value) -> Option<Release> {
    let text = |key: &str| latest[key].as_str().map(String::from);
    // Only a plain file name: what is fetched stays in the branch.
    let file = text("file").filter(|f| f.ends_with(".exe") && f.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))?;
    let sum = text("sha256").filter(|s| s.len() == 64)?.to_lowercase();
    Some(Release { version: text("version")?, page: PAGE.into(), setup: (format!("{BUILDS}/{file}"), sum) })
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

/// Downloads the setup, checks it and starts it. It waits for the app to quit, replaces it and
/// starts it again. Returns false when this copy can't be updated that way.
pub async fn install(release: &Release) -> Result<bool> {
    let Some(folder) = installed() else { return Ok(false) };
    let (url, sum) = &release.setup;
    let bytes = client()?.get(url).send().await?.error_for_status()?.bytes().await?;
    let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    ensure!(got == *sum, "the download arrived damaged, please try again");
    let setup = std::env::temp_dir().join(format!("Nightglass-Setup-{}.exe", release.version));
    std::fs::write(&setup, &bytes).context("couldn't save the update")?;
    let mut command = std::process::Command::new(&setup);
    command.args(["/S", "/UPDATE"]);
    // NSIS wants the folder last and without quotes, whatever is in it.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut command, format!("/D={}", folder.display()));
    #[cfg(not(windows))]
    command.arg(format!("/D={}", folder.display()));
    command.spawn().context("couldn't start the update")?;
    Ok(true)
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
        let latest = |file: &str, sum: &str| read(&json!({ "version": "9.0.0", "file": file, "sha256": sum }));
        let sum = "AB".repeat(32);
        assert_eq!(latest("Nightglass-Setup.exe", &sum).unwrap().setup, (format!("{BUILDS}/Nightglass-Setup.exe"), sum.to_lowercase()));
        for file in ["../../other/main/x.exe", "https://example.com/x.exe", "x.zip", ""] {
            assert_eq!(latest(file, &sum), None);
        }
        assert_eq!(latest("Nightglass-Setup.exe", "ab"), None);
        assert_eq!(read(&json!({ "message": "Not Found" })), None);
    }

    /// Asks GitHub for real: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn the_published_version_can_be_had() {
        let answer = client().unwrap().get(format!("{BUILDS}/latest.json")).send().await.unwrap().error_for_status().unwrap().bytes().await.unwrap();
        let release = read(&serde_json::from_slice(&answer).unwrap()).expect("a version");
        println!("{release:?}");
        let bytes = client().unwrap().get(&release.setup.0).send().await.unwrap().error_for_status().unwrap().bytes().await.unwrap();
        assert_eq!(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>(), release.setup.1);
    }
}
