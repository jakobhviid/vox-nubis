//! Searching messages through Nextcloud's unified search (`talk-message` provider; capability `unified-search`).
//!
//! Talk has no search endpoint of its own: the server's unified search runs its provider, which finds messages in
//! every conversation the account is in, or in one (`conversation` filter), and by one author (`person`). Each hit
//! names its conversation and message in `attributes`, so the app opens it there
//! ([`Client::message_context`](crate::Client::message_context)). Paging is by a cursor the answer hands back; a page
//! shorter than asked for is the last.

use crate::ocs;
use crate::{Client, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

impl Client {
    /// Messages matching `query`, a page at a time.
    pub async fn search_messages(&self, query: &MessageSearch<'_>) -> Result<SearchPage> {
        let mut parameters = vec![("term", query.term.to_string()), ("limit", query.limit.to_string())];
        if let Some(token) = query.conversation {
            parameters.push(("conversation", token.to_string()));
        }
        if let Some(person) = query.person {
            parameters.push(("person", person.to_string()));
        }
        if let Some(cursor) = &query.cursor {
            parameters.push(("cursor", cursor.clone()));
        }
        let request = self.request(reqwest::Method::GET, "ocs/v2.php/search/providers/talk-message/search")?.query(&parameters);
        let raw: RawPage = ocs::send(request, "searching messages").await?.data;
        let has_more = raw.is_paginated && raw.entries.len() as u32 >= query.limit;
        Ok(SearchPage {
            hits: raw.entries.into_iter().map(SearchHit::from).collect(),
            cursor: raw.cursor.and_then(|cursor| match cursor {
                serde_json::Value::String(text) => Some(text),
                serde_json::Value::Number(number) => Some(number.to_string()),
                _ => None,
            }),
            has_more,
        })
    }
}

/// A search: words, and optionally one conversation (by token) and one author (by user id).
#[derive(Clone, Debug)]
pub struct MessageSearch<'a> {
    pub term: &'a str,
    pub conversation: Option<&'a str>,
    pub person: Option<&'a str>,
    pub limit: u32,
    /// The last page's [`SearchPage::cursor`], for the next.
    pub cursor: Option<String>,
}

impl<'a> MessageSearch<'a> {
    pub fn new(term: &'a str) -> Self {
        MessageSearch { term, conversation: None, person: None, limit: 20, cursor: None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub cursor: Option<String>,
    /// Whether asking again with the cursor can find more.
    pub has_more: bool,
}

/// A message found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// The conversation's token.
    pub token: String,
    pub message_id: i64,
    /// Its thread, when it is in one.
    pub thread_id: Option<i64>,
    pub actor_type: String,
    pub actor_id: String,
    pub timestamp: i64,
    /// "Alice in Probe room", or the author alone when searching one conversation.
    pub title: String,
    /// The text around the match, as plain text, cut with an ellipsis.
    pub excerpt: String,
    /// The author's avatar, on the server; empty for guests.
    pub thumbnail_url: String,
    /// Talk's web address for the message.
    pub resource_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPage {
    #[serde(default)]
    is_paginated: bool,
    #[serde(default, deserialize_with = "crate::serde_lenient::each_or_skip")]
    entries: Vec<RawEntry>,
    #[serde(default)]
    cursor: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEntry {
    #[serde(default)]
    thumbnail_url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    subline: String,
    #[serde(default)]
    resource_url: String,
    #[serde(default, deserialize_with = "crate::serde_lenient::map_or_empty")]
    attributes: BTreeMap<String, serde_json::Value>,
}

impl From<RawEntry> for SearchHit {
    fn from(entry: RawEntry) -> Self {
        // Attributes come as strings, numbers included.
        let text = |key: &str| match entry.attributes.get(key) {
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(serde_json::Value::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        let number = |key: &str| text(key).parse::<i64>().ok();
        SearchHit {
            token: text("conversation"),
            message_id: number("messageId").unwrap_or(0),
            thread_id: number("threadId"),
            actor_type: text("actorType"),
            actor_id: text("actorId"),
            timestamp: number("timestamp").unwrap_or(0),
            title: entry.title,
            excerpt: entry.subline,
            thumbnail_url: entry.thumbnail_url,
            resource_url: entry.resource_url,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hits_with_string_attributes() {
        let raw: RawPage = serde_json::from_str(
            r#"{"name":"Messages","isPaginated":true,"cursor":5,"entries":[{"thumbnailUrl":"http://x/avatar/alice/512",
            "title":"Bob","subline":"Reply in thread","resourceUrl":"http://x/call/t#message_149","icon":"icon-talk",
            "rounded":true,"attributes":{"conversation":"t","messageId":"149","threadId":"146","actorType":"users",
            "actorId":"bob","timestamp":"1797549616"}}]}"#,
        )
        .unwrap();
        assert!(matches!(raw.cursor, Some(serde_json::Value::Number(_))));
        let hit = SearchHit::from(raw.entries.into_iter().next().unwrap());
        assert_eq!((hit.token.as_str(), hit.message_id, hit.thread_id, hit.timestamp), ("t", 149, Some(146), 1_797_549_616));
    }
}
