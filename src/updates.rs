//! New versions, from the GitHub releases: looking for one, and handing over to its setup.

use std::sync::Mutex;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};

const REPO: &str = "maddreer/Nightglass";
const SETUP: &str = "Nightglass-Setup.exe";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The release's page, for a copy that can't update itself.
    pub page: String,
    /// The setup and its SHA-256, when the release has them.
    setup: Option<(String, String)>,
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
    let answer = client()?.get(format!("https://api.github.com/repos/{REPO}/releases/latest")).send().await?;
    // No release yet.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(read(&answer.error_for_status()?.json().await?).filter(|r| newer(&r.version, env!("CARGO_PKG_VERSION"))))
}

fn read(release: &Value) -> Option<Release> {
    let version = release["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let ours = format!("https://github.com/{REPO}/releases/");
    let link = |v: &Value| v.as_str().filter(|url| url.starts_with(&ours)).map(String::from);
    let setup = release["assets"].as_array().and_then(|all| all.iter().find(|a| a["name"] == SETUP)).and_then(|a| {
        let sum = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
        Some((link(&a["browser_download_url"])?, sum))
    });
    Some(Release { version, page: link(&release["html_url"])?, setup })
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
    let (Some(folder), Some((url, sum))) = (installed(), &release.setup) else { return Ok(false) };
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
    fn only_our_own_checked_setup_counts() {
        let release = |url: &str, digest: Value| {
            json!({ "tag_name": "v9.0.0", "html_url": "https://github.com/maddreer/Nightglass/releases/tag/v9.0.0",
                    "assets": [{ "name": SETUP, "browser_download_url": url, "digest": digest }] })
        };
        let good = "https://github.com/maddreer/Nightglass/releases/download/v9.0.0/Nightglass-Setup.exe";
        assert_eq!(read(&release(good, json!("sha256:AB"))).unwrap().setup, Some((good.into(), "ab".into())));
        assert_eq!(read(&release(good, Value::Null)).unwrap().setup, None);
        assert_eq!(read(&release("https://example.com/Nightglass-Setup.exe", json!("sha256:ab"))).unwrap().setup, None);
        assert_eq!(read(&json!({ "message": "Not Found" })), None);
    }

    /// Asks GitHub for real: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn the_published_release_can_be_read() {
        let answer: Value = client().unwrap().get(format!("https://api.github.com/repos/{REPO}/releases/latest")).send().await.unwrap().json().await.unwrap();
        let release = read(&answer).expect("a release");
        println!("{release:?}");
        let (url, sum) = release.setup.expect("a setup with its sum");
        let bytes = client().unwrap().get(url).send().await.unwrap().error_for_status().unwrap().bytes().await.unwrap();
        assert_eq!(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>(), sum);
    }
}
