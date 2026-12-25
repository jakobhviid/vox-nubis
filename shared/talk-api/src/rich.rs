//! Rich object strings: a message's text has `{placeholders}`, and its parameters say what each one is (a user
//! mentioned, a file shared, a poll, a place). Here they become segments an app can lay out natively, without
//! parsing text of its own.
//!
//! Nextcloud's definitions: `OCP\RichObjectStrings\Definitions` in the server. Unknown kinds keep their name, so an
//! app shows something sensible for what it does not know yet.

use crate::serde_lenient::string_or_number;
use serde::Deserialize;
use std::collections::BTreeMap;

/// One parameter of a message: its kind, its id, the name to show, and the rest of its fields.
#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq)]
pub struct RichParameter {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub fields: BTreeMap<String, serde_json::Value>,
}

impl RichParameter {
    fn field_str(&self, key: &str) -> Option<&str> {
        self.fields.get(key)?.as_str()
    }

    fn field_u64(&self, key: &str) -> Option<u64> {
        let value = self.fields.get(key)?;
        value.as_u64().or_else(|| value.as_str()?.parse().ok())
    }

    /// The file this parameter is, when it is one.
    pub fn as_file(&self) -> Option<FileRef> {
        (self.kind == "file").then(|| FileRef {
            id: self.id.clone(),
            name: self.name.clone(),
            path: self.field_str("path").unwrap_or_default().to_string(),
            link: self.field_str("link").map(str::to_string),
            mimetype: self.field_str("mimetype").unwrap_or("application/octet-stream").to_string(),
            size: self.field_u64("size"),
            preview_available: self.field_str("preview-available") == Some("yes"),
            width: self.field_u64("width").map(|value| value as u32),
            height: self.field_u64("height").map(|value| value as u32),
            blurhash: self.field_str("blurhash").map(str::to_string),
            etag: self.field_str("etag").map(str::to_string),
            permissions: self.field_u64("permissions").map(|value| value as u32),
        })
    }

    /// Who this parameter mentions, when it is a mention.
    pub fn as_mention(&self) -> Option<Mention> {
        let kind = match self.kind.as_str() {
            "user" => MentionKind::User,
            "guest" | "email" => MentionKind::Guest,
            "user-group" | "group" => MentionKind::Group,
            "call" => MentionKind::Everyone,
            "federated_user" => MentionKind::FederatedUser,
            "circle" | "team" => MentionKind::Team,
            _ => return None,
        };
        Some(Mention { kind, id: self.id.clone(), name: self.name.clone(), server: self.field_str("server").map(str::to_string) })
    }
}

/// A file shared into a conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileRef {
    /// The file's id on the server, for its preview ([`crate::files`]).
    pub id: String,
    pub name: String,
    /// Where it is in the account's own files, for downloading it over WebDAV.
    pub path: String,
    /// Its page in Nextcloud's web interface.
    pub link: Option<String>,
    pub mimetype: String,
    pub size: Option<u64>,
    pub preview_available: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// A BlurHash to show while the preview loads.
    pub blurhash: Option<String>,
    pub etag: Option<String>,
    /// What the account may do with the file, as Nextcloud's permission bits (read 1, update 2, create 4, delete 8,
    /// share 16), as Talk gives them; none when it gave none.
    pub permissions: Option<u32>,
}

/// Nextcloud's permission bit for sharing a file on.
pub const PERMISSION_SHARE: u32 = 16;

impl FileRef {
    /// Whether the account may share the file on, into another conversation: not when its owner shared it without
    /// letting it be shared again (a voice message sent through Talk's attachments comes to the others read only).
    /// A file whose permissions Talk did not give may be: the server decides.
    pub fn can_share(&self) -> bool {
        self.permissions.is_none_or(|permissions| permissions & PERMISSION_SHARE != 0)
    }

    pub fn is_image(&self) -> bool {
        self.mimetype.starts_with("image/")
    }

    pub fn is_video(&self) -> bool {
        self.mimetype.starts_with("video/")
    }

    pub fn is_audio(&self) -> bool {
        self.mimetype.starts_with("audio/")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionKind {
    User,
    Guest,
    Group,
    Team,
    FederatedUser,
    /// `@all`: everyone in the conversation.
    Everyone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub kind: MentionKind,
    pub id: String,
    pub name: String,
    pub server: Option<String>,
}

/// A piece of a message's text.
#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    Text(String),
    Mention(Mention),
    File(FileRef),
    /// Any other object (a poll, a place, a deck card, the actor of a system message): shown by its name.
    Object(RichParameter),
}

/// The text made into segments. A `{placeholder}` without a parameter stays text, as written.
pub fn segments(text: &str, parameters: &BTreeMap<String, RichParameter>) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut literal = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else { break };
        let key = &after_open[..close];
        match parameters.get(key) {
            Some(parameter) => {
                literal.push_str(&rest[..open]);
                if !literal.is_empty() {
                    segments.push(Segment::Text(std::mem::take(&mut literal)));
                }
                segments.push(if let Some(mention) = parameter.as_mention() {
                    Segment::Mention(mention)
                } else if let Some(file) = parameter.as_file() {
                    Segment::File(file)
                } else {
                    Segment::Object(parameter.clone())
                });
                rest = &after_open[close + 1..];
            }
            None => {
                literal.push_str(&rest[..open + 1]);
                rest = after_open;
            }
        }
    }
    literal.push_str(rest);
    if !literal.is_empty() {
        segments.push(Segment::Text(literal));
    }
    segments
}

/// The text with each placeholder replaced by its name: for notifications, the conversation list's last message,
/// and anywhere plain text is wanted. Mentions keep their `@`.
pub fn plain_text(text: &str, parameters: &BTreeMap<String, RichParameter>) -> String {
    segments(text, parameters)
        .into_iter()
        .map(|segment| match segment {
            Segment::Text(text) => text,
            Segment::Mention(mention) => format!("@{}", mention.name),
            Segment::File(file) => file.name,
            Segment::Object(object) => object.name,
        })
        .collect()
}

/// The text as plain text, people by name alone (no `@`): for system messages, which name people rather than
/// mention them.
pub fn names_text(text: &str, parameters: &BTreeMap<String, RichParameter>) -> String {
    segments(text, parameters)
        .into_iter()
        .map(|segment| match segment {
            Segment::Text(text) => text,
            Segment::Mention(mention) => mention.name,
            Segment::File(file) => file.name,
            Segment::Object(object) => object.name,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameters(json: &str) -> BTreeMap<String, RichParameter> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn splits_text_mentions_and_files() {
        let parameters = parameters(
            r#"{"mention-user1":{"type":"user","id":"bob","name":"Bob"},
                "file":{"type":"file","id":"42","name":"photo.jpg","size":1234,"path":"Talk/photo.jpg",
                  "link":"https://cloud.example.com/f/42","mimetype":"image/jpeg","preview-available":"yes",
                  "width":"800","height":600,"blurhash":"LEHV6nWB2yk8"}}"#,
        );
        let segments = segments("Hi {mention-user1}, see {file} {not-a-key} {", &parameters);
        assert_eq!(segments[0], Segment::Text("Hi ".into()));
        assert!(matches!(&segments[1], Segment::Mention(Mention { kind: MentionKind::User, id, .. }) if id == "bob"));
        assert_eq!(segments[2], Segment::Text(", see ".into()));
        let Segment::File(file) = &segments[3] else { panic!("not a file") };
        assert!(file.is_image() && file.preview_available);
        assert_eq!((file.width, file.height, file.size), (Some(800), Some(600), Some(1234)));
        assert_eq!(segments[4], Segment::Text(" {not-a-key} {".into()));
    }

    #[test]
    fn a_file_says_whether_it_may_be_shared_on() {
        // As Talk 25 gives them: one's own file (all but create on a file), and a voice message another sent through
        // the attachments, which comes read only.
        let parameters = parameters(
            r#"{"own":{"type":"file","id":"1","name":"notes.pdf","path":"Talk/notes.pdf","permissions":"27"},
                "voice":{"type":"file","id":"2","name":"Talk recording.mp3","path":"Talk/Talk recording.mp3","permissions":"1"},
                "older":{"type":"file","id":"3","name":"old.txt","path":"Talk/old.txt"}}"#,
        );
        let own = parameters["own"].as_file().unwrap();
        let voice = parameters["voice"].as_file().unwrap();
        let older = parameters["older"].as_file().unwrap();
        assert_eq!((own.permissions, voice.permissions, older.permissions), (Some(27), Some(1), None));
        assert!(own.can_share());
        assert!(!voice.can_share());
        assert!(older.can_share(), "with no permissions given, the server decides");
    }

    #[test]
    fn plain_text_names_everything() {
        let parameters = parameters(r#"{"actor":{"type":"user","id":"alice","name":"Alice"},"poll":{"type":"talk-poll","id":7,"name":"Lunch?"}}"#);
        assert_eq!(plain_text("{actor} closed the poll {poll}", &parameters), "@Alice closed the poll Lunch?");
        assert_eq!(parameters["poll"].id, "7");
    }

    #[test]
    fn everyone_is_a_mention() {
        let parameters = parameters(r#"{"mention-call1":{"type":"call","id":"abc","name":"Lab group"}}"#);
        assert!(matches!(&segments("{mention-call1}", &parameters)[0], Segment::Mention(Mention { kind: MentionKind::Everyone, .. })));
    }
}
