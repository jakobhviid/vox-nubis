//! Emoji reactions on a message (Talk's reaction API, v1; capability `reactions`).

use crate::IntentTicket;
use crate::chat::BASE;
use crate::ocs;
use crate::serde_lenient::map_or_empty;
use crate::{Client, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

impl Client {
    /// Adds a reaction. Answers every reaction on the message, by emoji, with who reacted.
    pub async fn react(&self, ticket: &IntentTicket, token: &str, message_id: i64, emoji: &str) -> Result<Reactions> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/reaction/{token}/{message_id}"))?
            .json(&serde_json::json!({ "reaction": emoji }));
        Ok(Reactions(ocs::send::<ReactionsData>(request, "reacting").await?.data.0))
    }

    /// Takes one's reaction back.
    pub async fn unreact(&self, ticket: &IntentTicket, token: &str, message_id: i64, emoji: &str) -> Result<Reactions> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::DELETE, &format!("{BASE}/reaction/{token}/{message_id}"))?
            .query(&[("reaction", emoji)]);
        Ok(Reactions(ocs::send::<ReactionsData>(request, "taking a reaction back").await?.data.0))
    }

    /// Who reacted with what, or with one emoji.
    pub async fn reactions(&self, token: &str, message_id: i64, emoji: Option<&str>) -> Result<Reactions> {
        let mut request = self.request(reqwest::Method::GET, &format!("{BASE}/reaction/{token}/{message_id}"))?;
        if let Some(emoji) = emoji {
            request = request.query(&[("reaction", emoji)]);
        }
        Ok(Reactions(ocs::send::<ReactionsData>(request, "reactions").await?.data.0))
    }
}

#[derive(Deserialize)]
struct ReactionsData(#[serde(deserialize_with = "map_or_empty")] BTreeMap<String, Vec<Reactor>>);

/// Reactions by emoji.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reactions(pub BTreeMap<String, Vec<Reactor>>);

/// Someone who reacted.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Reactor {
    pub actor_type: String,
    pub actor_id: String,
    #[serde(default)]
    pub actor_display_name: String,
    pub timestamp: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_reactions_and_none() {
        let data: ReactionsData = serde_json::from_str(
            r#"{"👍":[{"actorType":"users","actorId":"bob","actorDisplayName":"Bob","timestamp":1}]}"#,
        )
        .unwrap();
        assert_eq!(data.0["👍"][0].actor_id, "bob");
        let none: ReactionsData = serde_json::from_str("[]").unwrap();
        assert!(none.0.is_empty());
    }
}
