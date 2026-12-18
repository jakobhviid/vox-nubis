//! Link previews, resolved by the server (Nextcloud's reference API, capability `core => reference-api`).
//!
//! The server fetches the page, not the app: the person's address is not handed to every site a message links to,
//! and links to Nextcloud's own apps (a file, a Deck card, a Talk conversation) resolve with what the account may
//! see. A preview's picture is usually a URL on the server ([`crate::Client::fetch_own`]).

use crate::ocs;
use crate::serde_lenient::object_or_empty;
use crate::{Client, Error, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

const BASE: &str = "ocs/v2.php/references";

impl Client {
    /// A preview of one link. `None` when the server could not resolve it.
    pub async fn resolve_link(&self, url: &str) -> Result<Option<LinkPreview>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/resolve"))?.query(&[("reference", url)]);
        let answer = ocs::send::<ReferencesData>(request, "a link preview").await?;
        Ok(answer.data.references.into_iter().find_map(|(link, reference)| reference.map(|reference| LinkPreview::from_reference(link, reference))))
    }

    /// Previews of several links (up to `limit`). Links the server could not resolve are left out.
    pub async fn resolve_links(&self, urls: &[String], limit: u32) -> Result<Vec<LinkPreview>> {
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/resolve"))?
            .json(&serde_json::json!({ "references": urls, "limit": limit }));
        let answer = ocs::send::<ReferencesData>(request, "link previews").await?;
        Ok(answer
            .data
            .references
            .into_iter()
            .filter_map(|(link, reference)| reference.map(|reference| LinkPreview::from_reference(link, reference)))
            .collect())
    }

    /// A preview's picture, which the server serves from its own preview proxy (`core/references/preview/...`). The
    /// server names it with its own idea of its address, which may not be the one the account signed in with (an
    /// address typed by IP, a proxy's name): a picture on that path is fetched from the account's own server, with
    /// its credentials. A picture anywhere else is not fetched, so the app never visits other sites.
    pub async fn preview_picture(&self, image: &str) -> Result<Vec<u8>> {
        let url = self.preview_picture_url(image).ok_or_else(|| Error::Address(format!("{image} is not on {}", self.base)))?;
        self.fetch_own(&url).await
    }

    /// Where to fetch a preview's picture from: its own address when that is on the server, the server's preview
    /// proxy on the account's address when the server named itself otherwise, or nowhere.
    pub fn preview_picture_url(&self, image: &str) -> Option<url::Url> {
        let url = url::Url::parse(image).ok()?;
        if self.is_own_url(&url) {
            return Some(url);
        }
        const PROXY: &str = "core/references/preview/";
        let at = url.path().find(PROXY)?;
        let mut own = self.base.join(&url.path()[at..]).ok()?;
        own.set_query(url.query());
        Some(own)
    }

    /// The links the server finds in a text, resolved (up to `limit`, 1 by default on the server).
    pub async fn extract_links(&self, text: &str, limit: u32) -> Result<Vec<LinkPreview>> {
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/extract"))?
            .json(&serde_json::json!({ "text": text, "resolve": true, "limit": limit }));
        let answer = ocs::send::<ReferencesData>(request, "links in a text").await?;
        Ok(answer
            .data
            .references
            .into_iter()
            .filter_map(|(link, reference)| reference.map(|reference| LinkPreview::from_reference(link, reference)))
            .collect())
    }
}

#[derive(Deserialize)]
struct ReferencesData {
    #[serde(deserialize_with = "crate::serde_lenient::map_or_empty")]
    references: BTreeMap<String, Option<Reference>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reference {
    #[serde(default)]
    rich_object_type: String,
    #[serde(default, deserialize_with = "object_or_empty")]
    rich_object: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "object_or_empty")]
    open_graph_object: Option<OpenGraph>,
    #[serde(default)]
    accessible: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenGraph {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    thumb: Option<String>,
    #[serde(default)]
    link: String,
}

/// A link's preview: what a card under the message shows.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkPreview {
    /// The link as written in the message.
    pub url: String,
    pub title: String,
    pub description: Option<String>,
    /// The picture's address, often on the server.
    pub image_url: Option<String>,
    /// `open-graph` for an ordinary page; a Nextcloud app's kind (`file`, `deck-card`, `spreed`) for its own links,
    /// whose `rich_object` an app may show in its own way.
    pub kind: String,
    pub rich_object: Option<serde_json::Value>,
    /// Whether the account may open what it links to (a Nextcloud link the account has no access to says no).
    pub accessible: bool,
}

impl LinkPreview {
    fn from_reference(url: String, reference: Reference) -> Self {
        let open_graph = reference.open_graph_object;
        LinkPreview {
            title: open_graph.as_ref().map(|graph| graph.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| url.clone()),
            description: open_graph.as_ref().and_then(|graph| graph.description.clone()).filter(|text| !text.is_empty()),
            image_url: open_graph.as_ref().and_then(|graph| graph.thumb.clone()).filter(|thumb| !thumb.is_empty()),
            kind: reference.rich_object_type,
            rich_object: reference.rich_object,
            accessible: reference.accessible,
            url: open_graph.map(|graph| graph.link).filter(|link| !link.is_empty()).unwrap_or(url),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_picture_comes_from_the_accounts_own_server() {
        let client = Client::new("https://cloud.example.com/nextcloud", "test").unwrap();
        let own = client.preview_picture_url("https://cloud.example.com/nextcloud/core/references/preview/abc").unwrap();
        assert_eq!(own.as_str(), "https://cloud.example.com/nextcloud/core/references/preview/abc");
        // The server named itself by another address: its preview proxy, on the account's address.
        let renamed = client.preview_picture_url("http://10.0.0.5/nextcloud/core/references/preview/abc?v=2").unwrap();
        assert_eq!(renamed.as_str(), "https://cloud.example.com/nextcloud/core/references/preview/abc?v=2");
        // A picture on another site is never fetched.
        assert_eq!(client.preview_picture_url("https://elsewhere.example.net/picture.png"), None);
    }

    #[test]
    fn reads_an_open_graph_preview_and_skips_unresolved() {
        let body = r#"{"references":{
            "https://example.org/page":{"richObjectType":"open-graph","richObject":[],
              "openGraphObject":{"id":"https://example.org/page","name":"A page","description":"About it",
                "thumb":"https://cloud.example.com/core/references/preview/abc","link":"https://example.org/page"},
              "accessible":true},
            "https://example.org/broken":null}}"#;
        let data: ReferencesData = serde_json::from_str(body).unwrap();
        let previews: Vec<LinkPreview> = data
            .references
            .into_iter()
            .filter_map(|(link, reference)| reference.map(|reference| LinkPreview::from_reference(link, reference)))
            .collect();
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].title, "A page");
        assert_eq!(previews[0].kind, "open-graph");
        assert!(previews[0].rich_object.is_none() && previews[0].accessible);
        assert!(previews[0].image_url.as_deref().unwrap().contains("/core/references/preview/"));
    }

    #[test]
    fn no_references_reads_as_empty() {
        let data: ReferencesData = serde_json::from_str(r#"{"references":[]}"#).unwrap();
        assert!(data.references.is_empty());
    }
}
