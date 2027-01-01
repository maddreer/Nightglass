//! Playlists of other services that stand in the sidebar beside TIDAL's: a link, and its name.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::follow::Other;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub title: String,
    pub of: Other,
    /// YouTube's id of the playlist, or for Spotify its kind and id, as in `playlist/37i9`.
    pub id: String,
    /// The first video in it, which has to be named for it to play right away.
    #[serde(default)]
    pub first: Option<String>,
}

/// An id as these services make them: nothing else may get into an address.
fn clean(id: &str) -> Option<&str> {
    let end = id.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(id.len());
    Some(&id[..end]).filter(|id| (2..=128).contains(&id.len()))
}

impl Link {
    /// From what was copied in YouTube Music, YouTube or Spotify.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
        let link = |of: Other, id: String, title: &str| Some(Self { title: title.into(), of, id, first: None });
        if let Some(path) = rest.strip_prefix("open.spotify.com/") {
            // There may be a language first, as in `intl-de/playlist/...`.
            let (kind, id) = ["playlist", "album"].iter().find_map(|k| path.split_once(&format!("{k}/")).map(|(_, id)| (*k, id)))?;
            return link(Other::Spotify, format!("{kind}/{}", clean(id)?), if kind == "album" { "Spotify album" } else { "Spotify playlist" });
        }
        let host = rest.split('/').next()?;
        if !["music.youtube.com", "www.youtube.com", "m.youtube.com", "youtube.com", "youtu.be"].contains(&host) {
            return None;
        }
        let id = rest.split(['?', '&']).find_map(|part| part.strip_prefix("list=")).or_else(|| rest.split_once("/browse/VL").map(|(_, id)| id))?;
        let id = clean(id)?;
        link(Other::YouTube, id.into(), if id == "LM" { "Liked Music" } else { "YouTube Music playlist" })
    }

    /// What plays it.
    pub fn address(&self) -> String {
        match (self.of, &self.first) {
            (Other::YouTube, Some(first)) => format!("https://music.youtube.com/watch?v={first}&list={}", self.id),
            (Other::YouTube, None) => format!("https://music.youtube.com/watch?list={}", self.id),
            (Other::Spotify, _) => format!("https://open.spotify.com/{}", self.id),
        }
    }

    /// The same for a page inside this window, which starts it (see `web/page.js`).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn inside(&self) -> String {
        self.address() + if self.of == Other::Spotify { "#play" } else { "" }
    }

    /// Asks the service for its name, in the way it offers to everyone. Private ones have none.
    pub async fn named(mut self) -> Result<Self> {
        let (at, of) = match self.of {
            Other::YouTube => ("https://www.youtube.com/oembed", format!("https://www.youtube.com/playlist?list={}", self.id)),
            Other::Spotify => ("https://open.spotify.com/oembed", self.address()),
        };
        let url = reqwest::Url::parse_with_params(at, [("format", "json"), ("url", of.as_str())])?;
        self.take(&serde_json::from_slice(&crate::tidal::fetch(url).await?)?).context("it has no name")?;
        Ok(self)
    }

    fn take(&mut self, about: &Value) -> Option<()> {
        self.title = about["title"].as_str().filter(|t| !t.trim().is_empty())?.trim().into();
        self.first = about["thumbnail_url"].as_str().filter(|_| self.of == Other::YouTube).and_then(|url| clean(url.split_once("/vi/")?.1)).map(Into::into);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_read_as_they_are_copied() {
        let read = |text| Link::read(text).map(|l| (l.of, l.id));
        let yt = |id: &str| Some((Other::YouTube, id.to_string()));
        assert_eq!(read(" https://music.youtube.com/playlist?list=PLabc_-12&si=xyz\n"), yt("PLabc_-12"));
        assert_eq!(read("https://music.youtube.com/watch?v=abc&list=RDAMVM99"), yt("RDAMVM99"));
        assert_eq!(read("https://music.youtube.com/browse/VLPL77"), yt("PL77"));
        assert_eq!(read("youtube.com/playlist?list=PL77"), yt("PL77"));
        assert_eq!(read("https://open.spotify.com/intl-de/playlist/37i9?si=1"), Some((Other::Spotify, "playlist/37i9".into())));
        for bad in [
            "",
            "hello",
            "https://example.com/playlist?list=PL77",
            "https://music.youtube.com/",
            "https://music.youtube.com/watch?v=abc",
            "https://open.spotify.com/track/12",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_named_playlist_plays_from_its_first_video() {
        let mut link = Link::read("https://music.youtube.com/playlist?list=PL77").unwrap();
        assert_eq!(link.address(), "https://music.youtube.com/watch?list=PL77");
        link.take(&serde_json::json!({ "title": "Night drive", "thumbnail_url": "https://i.ytimg.com/vi/ab-C_1/hqdefault.jpg" })).unwrap();
        assert_eq!((link.title.as_str(), link.address().as_str()), ("Night drive", "https://music.youtube.com/watch?v=ab-C_1&list=PL77"));
        assert!(link.take(&serde_json::json!({ "title": "" })).is_none());
    }
}
