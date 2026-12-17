//! Files in a conversation: attaching one, downloading one, and its preview.
//!
//! **Attaching** is two steps, as Talk has no upload of its own: the file goes into the account's files over WebDAV,
//! then it is shared into the conversation, which posts the message. Servers do it one of two ways, by capability
//! (`config => attachments => conversation-subfolders`):
//! - **Classic:** upload into the attachments folder (`/Talk`), not over an existing file, then share it to the
//!   conversation through the sharing API (share type 10).
//! - **Conversation subfolders:** ask Talk for the conversation's Draft folder, upload there under a temporary name,
//!   then post it with Talk's attachment endpoint, which moves it into the conversation's shared folder, settles
//!   the name and posts the message. Others never see a half-uploaded file.
//!
//! Either way the message carries the `referenceId` given, so its echo is recognised, and a caption, reply or
//! silence travel in `talkMetaData`.
//!
//! WebDAV paths are the account's **user id**, which may differ from the login name (an email address, say):
//! [`Client::user`] has it.

use crate::chat::BASE as CHAT_BASE;
use crate::ocs::{self, OcsRequest};
use crate::{Client, Error, Result};
use serde::{Deserialize, Serialize};

/// The most a name is varied (`photo (1).jpg`, `photo (2).jpg`) before giving up, on the classic path.
const MAX_NAME_TRIES: u32 = 50;

impl Client {
    /// The signed-in account: its user id (for WebDAV), display name and quota.
    pub async fn user(&self) -> Result<UserInfo> {
        self.require_credentials("the account")?;
        let request = self.request(reqwest::Method::GET, "ocs/v2.php/cloud/user")?;
        Ok(ocs::send(request, "the account").await?.data)
    }

    /// Attaches a file to a conversation: uploads it and posts it as a message ([module docs](self)).
    pub async fn attach_file(&self, target: &AttachTarget<'_>, name: &str, bytes: Vec<u8>, meta: &AttachmentMeta) -> Result<Attached> {
        if target.conversation_subfolders {
            self.attach_via_draft(target, name, bytes, meta).await
        } else {
            self.attach_classic(target, name, bytes, meta).await
        }
    }

    async fn attach_classic(&self, target: &AttachTarget<'_>, name: &str, bytes: Vec<u8>, meta: &AttachmentMeta) -> Result<Attached> {
        let folder = target.folder.trim_matches('/');
        self.make_folder(target.user_id, folder).await?;
        let mut tried = 0;
        let path = loop {
            let candidate_name = numbered_name(name, tried);
            let candidate = if folder.is_empty() { candidate_name.clone() } else { format!("{folder}/{candidate_name}") };
            match self.put_file(target.user_id, &candidate, bytes.clone(), false).await {
                Ok(()) => break candidate,
                Err(Error::Status { status: 412, .. }) if tried < MAX_NAME_TRIES => tried += 1,
                Err(error) => return Err(error),
            }
        };
        let share = ShareToConversation {
            share_type: 10,
            share_with: target.token,
            path: format!("/{path}"),
            reference_id: &meta.reference_id,
            talk_meta_data: meta.talk_meta_data(),
        };
        let request = self.request(reqwest::Method::POST, "ocs/v2.php/apps/files_sharing/api/v1/shares")?.json(&share);
        ocs::send::<serde_json::Value>(request, "sharing a file into the conversation").await?;
        let final_name = path.rsplit('/').next().unwrap_or(&path).to_string();
        Ok(Attached { path, name: final_name })
    }

    async fn attach_via_draft(&self, target: &AttachTarget<'_>, name: &str, bytes: Vec<u8>, meta: &AttachmentMeta) -> Result<Attached> {
        let probe = self
            .request(reqwest::Method::POST, &format!("{CHAT_BASE}/chat/{}/attachment/folder", target.token))?
            .json(&serde_json::json!({ "fileNames": [name] }));
        let draft: DraftFolder = ocs::send(probe, "the conversation's upload folder").await?.data;
        // A temporary name inside the Draft folder, as Talk asks: the reference id is random already.
        let extension = name.rsplit_once('.').map(|(_, extension)| format!(".{extension}")).unwrap_or_default();
        let folder = draft.folder.trim_matches('/');
        let temporary = format!("{folder}/{}{extension}", meta.reference_id);
        self.put_file(target.user_id, &temporary, bytes, true).await?;
        let post = self
            .request(reqwest::Method::POST, &format!("{CHAT_BASE}/chat/{}/attachment", target.token))?
            .json(&serde_json::json!({
                "filePath": temporary,
                "fileName": name,
                "referenceId": meta.reference_id,
                "talkMetaData": meta.talk_meta_data(),
            }));
        let posted: AttachmentPosted = ocs::send(post, "posting the attachment").await?.data;
        // `renames` maps the name asked for to the one given, when it had to change.
        let final_name = posted
            .renames
            .iter()
            .find_map(|rename| rename.get(name).cloned())
            .unwrap_or_else(|| name.to_string());
        Ok(Attached { path: temporary, name: final_name })
    }

    /// Makes a folder (and its parents) in the account's files; one that exists is fine.
    pub async fn make_folder(&self, user_id: &str, path: &str) -> Result<()> {
        let mut built = String::new();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            if !built.is_empty() {
                built.push('/');
            }
            built.push_str(part);
            let url = self.dav_url(user_id, &built)?;
            let response = self.request_url(reqwest::Method::from_bytes(b"MKCOL").expect("a method"), url).send().await?;
            match response.status().as_u16() {
                201 | 405 => {}
                401 => return Err(Error::Unauthorized { what: "making a folder" }),
                status => return Err(Error::Status { what: "making a folder", status, message: None }),
            }
        }
        Ok(())
    }

    /// Uploads a file into the account's files. Without `overwrite`, an existing file answers `412`.
    pub async fn put_file(&self, user_id: &str, path: &str, bytes: Vec<u8>, overwrite: bool) -> Result<()> {
        let url = self.dav_url(user_id, path)?;
        let mut request = self.request_url(reqwest::Method::PUT, url).body(bytes).timeout(UPLOAD_TIMEOUT);
        if !overwrite {
            request = request.header(reqwest::header::IF_NONE_MATCH, "*");
        }
        let response = request.send().await?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            401 => Err(Error::Unauthorized { what: "uploading" }),
            status => Err(Error::Status { what: "uploading", status, message: None }),
        }
    }

    /// Downloads a file from the account's files, by its path ([`crate::rich::FileRef::path`]).
    pub async fn download_file(&self, user_id: &str, path: &str) -> Result<Vec<u8>> {
        let url = self.dav_url(user_id, path)?;
        let response = self.request_url(reqwest::Method::GET, url).timeout(UPLOAD_TIMEOUT).send().await?;
        match response.status().as_u16() {
            200..=299 => Ok(response.bytes().await?.to_vec()),
            401 => Err(Error::Unauthorized { what: "downloading" }),
            status => Err(Error::Status { what: "downloading", status, message: None }),
        }
    }

    /// A file's preview, by its id, fitted inside `width` by `height` with its aspect kept: a PNG or JPEG.
    pub async fn file_preview(&self, file_id: &str, width: u32, height: u32) -> Result<Vec<u8>> {
        let request = self
            .request(reqwest::Method::GET, "index.php/core/preview")?
            .query(&[("fileId", file_id), ("x", &width.to_string()), ("y", &height.to_string()), ("a", "1")])
            .ocs();
        let response = request.send().await?;
        match response.status().as_u16() {
            200..=299 => Ok(response.bytes().await?.to_vec()),
            401 => Err(Error::Unauthorized { what: "a preview" }),
            status => Err(Error::Status { what: "a preview", status, message: None }),
        }
    }

    /// A user's avatar, `size` pixels square (64, 128, 256, 512), as image bytes.
    pub async fn user_avatar(&self, user_id: &str, size: u32, dark: bool) -> Result<Vec<u8>> {
        let user = encode_segment(user_id);
        let path = if dark { format!("index.php/avatar/{user}/{size}/dark") } else { format!("index.php/avatar/{user}/{size}") };
        let response = self.request(reqwest::Method::GET, &path)?.send().await?;
        match response.status().as_u16() {
            200..=299 => Ok(response.bytes().await?.to_vec()),
            status => Err(Error::Status { what: "an avatar", status, message: None }),
        }
    }

    fn dav_url(&self, user_id: &str, path: &str) -> Result<url::Url> {
        let encoded: Vec<String> = path.split('/').filter(|part| !part.is_empty()).map(encode_segment).collect();
        self.endpoint(&format!("remote.php/dav/files/{}/{}", encode_segment(user_id), encoded.join("/")))
    }
}

/// How long an upload or a download may take. Large files need chunked uploads, to come (ROADMAP.md, M1).
const UPLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// A path segment, percent-encoded for a URL.
fn encode_segment(segment: &str) -> String {
    url::form_urlencoded::byte_serialize(segment.as_bytes()).collect::<String>().replace('+', "%20")
}

/// `photo.jpg`, then `photo (1).jpg`, `photo (2).jpg`: as Nextcloud names copies.
pub fn numbered_name(name: &str, number: u32) -> String {
    if number == 0 {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} ({number}).{extension}"),
        _ => format!("{name} ({number})"),
    }
}

/// Where an attachment goes: the conversation, the account's user id, and the server's attachment settings
/// ([`crate::capabilities::AttachmentsConfig`]).
#[derive(Clone, Copy, Debug)]
pub struct AttachTarget<'a> {
    pub token: &'a str,
    pub user_id: &'a str,
    pub folder: &'a str,
    pub conversation_subfolders: bool,
}

/// What travels with an attachment's message.
#[derive(Clone, Debug, Default)]
pub struct AttachmentMeta {
    /// Required: the message's reference id, to recognise its echo; also the Draft folder's temporary name.
    pub reference_id: String,
    pub caption: Option<String>,
    pub reply_to: Option<i64>,
    pub silent: bool,
    /// `voice-message` for a voice message; `None` for an ordinary file.
    pub message_type: Option<String>,
}

impl AttachmentMeta {
    fn talk_meta_data(&self) -> String {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct TalkMetaData<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            message_type: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            caption: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            reply_to: Option<i64>,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            silent: bool,
        }
        serde_json::to_string(&TalkMetaData {
            message_type: self.message_type.as_deref(),
            caption: self.caption.as_deref().filter(|caption| !caption.is_empty()),
            reply_to: self.reply_to,
            silent: self.silent,
        })
        .expect("serialisable")
    }
}

/// Where an attachment landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    /// Its path in the account's files, as uploaded.
    pub path: String,
    /// Its name as the conversation shows it.
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareToConversation<'a> {
    share_type: u8,
    share_with: &'a str,
    path: String,
    reference_id: &'a str,
    talk_meta_data: String,
}

#[derive(Deserialize)]
struct DraftFolder {
    folder: String,
}

#[derive(Deserialize)]
struct AttachmentPosted {
    #[serde(default)]
    renames: Vec<std::collections::BTreeMap<String, String>>,
}

/// The signed-in account.
///
/// Nextcloud sends the display name twice, as `displayname` and `display-name`; the first is read.
#[derive(Clone, Debug, Deserialize)]
pub struct UserInfo {
    pub id: String,
    #[serde(rename = "displayname", default)]
    pub display_name: String,
    #[serde(default)]
    pub email: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_numbered_as_nextcloud_does() {
        assert_eq!(numbered_name("photo.jpg", 0), "photo.jpg");
        assert_eq!(numbered_name("photo.jpg", 2), "photo (2).jpg");
        assert_eq!(numbered_name("archive.tar.gz", 1), "archive.tar (1).gz");
        assert_eq!(numbered_name("README", 1), "README (1)");
        assert_eq!(numbered_name(".hidden", 1), ".hidden (1)");
    }

    #[test]
    fn dav_paths_are_encoded_per_segment() {
        let client = Client::new("https://example.com/nc", "test").unwrap();
        let url = client.dav_url("alice@example.com", "/Talk/My photo #1.jpg").unwrap();
        assert_eq!(url.as_str(), "https://example.com/nc/remote.php/dav/files/alice%40example.com/Talk/My%20photo%20%231.jpg");
    }

    #[test]
    fn meta_data_carries_only_what_is_set() {
        let meta = AttachmentMeta { reference_id: "r".into(), caption: Some("Look".into()), reply_to: Some(5), ..Default::default() };
        assert_eq!(meta.talk_meta_data(), r#"{"caption":"Look","replyTo":5}"#);
        assert_eq!(AttachmentMeta::default().talk_meta_data(), "{}");
    }

    #[test]
    fn user_info_reads_the_display_name() {
        let user: UserInfo =
            serde_json::from_str(r#"{"id":"alice","display-name":"Alice A","displayname":"Alice A","email":null}"#).unwrap();
        assert_eq!(user.display_name, "Alice A");
    }
}
