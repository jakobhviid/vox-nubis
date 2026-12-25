//! Files in a conversation: attaching one, downloading one, and its preview.
//!
//! **Streams.** [`Client::attach_stream`], [`Client::upload_file`] and [`Client::download_to`] read from and write to
//! the app's own streams (`tokio::io::AsyncRead`, `AsyncWrite`), a chunk at a time, and report progress
//! ([`Transfer`]); [`Client::attach_file`] and [`Client::download_file`] are the same for bytes held in memory. A file
//! larger than one chunk ([`DEFAULT_CHUNK_SIZE`]) goes up with Nextcloud's chunked upload v2: the chunks into an upload
//! folder (`remote.php/dav/uploads/<user>/<id>`), then one `MOVE` of its `.file` onto the destination, so a large
//! upload never sits in memory whole, and a taken name costs another `MOVE`, not another upload. A download that
//! stalls for [`STALL_TIMEOUT`] fails, however long the whole takes.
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

use crate::IntentTicket;
use crate::chat::BASE as CHAT_BASE;
use crate::ocs::{self, OcsRequest};
use crate::{Client, Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// How big a chunk of a chunked upload is, and the size above which an upload is chunked: under the 100 MiB
/// Nextcloud allows by default (`files => chunked_upload => max_size`), and over the 5 MiB it needs of every chunk
/// but the last.
pub const DEFAULT_CHUNK_SIZE: u64 = 10 * 1024 * 1024;
/// The smallest chunk Nextcloud's chunked upload v2 takes (every chunk but the last).
pub const MIN_CHUNK_SIZE: u64 = 5 * 1024 * 1024;
/// The most chunks one upload may have.
const MAX_CHUNKS: u64 = 10_000;
/// How long a download may wait for its next bytes before it counts as dead.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The deadline of a streamed request as a whole: none to speak of, as [`STALL_TIMEOUT`] notices a dead one.
const STREAM_DEADLINE: Duration = Duration::from_secs(24 * 3600);

/// Where a transfer is: bytes done, of how many when known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub done: u64,
    pub total: Option<u64>,
}

/// How an upload goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadOptions {
    /// Replace a file at the path; otherwise a taken path is refused (412).
    pub overwrite: bool,
    /// Chunk size, at least [`MIN_CHUNK_SIZE`]; a file no larger goes in one request.
    pub chunk_size: u64,
}

impl Default for UploadOptions {
    fn default() -> Self {
        UploadOptions { overwrite: false, chunk_size: DEFAULT_CHUNK_SIZE }
    }
}

impl UploadOptions {
    /// The chunk size within the server's limit (`files => chunked_upload => max_size`), when it has one.
    pub fn within(mut self, server_max: Option<u64>) -> Self {
        if let Some(max) = server_max.filter(|max| *max > 0) {
            self.chunk_size = self.chunk_size.min(max);
        }
        self.chunk_size = self.chunk_size.max(MIN_CHUNK_SIZE);
        self
    }
}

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
    pub async fn attach_file(&self, ticket: &IntentTicket, target: &AttachTarget<'_>, name: &str, bytes: Vec<u8>, meta: &AttachmentMeta) -> Result<Attached> {
        let size = bytes.len() as u64;
        self.attach_stream(ticket, target, name, std::io::Cursor::new(bytes), size, meta, |_| {}).await
    }

    /// Attaches a file read from a stream of `size` bytes, chunked when it is larger than [`DEFAULT_CHUNK_SIZE`],
    /// reporting progress as chunks go.
    // The write's ticket is the eighth: a write takes one where it is called (`ticket`).
    #[allow(clippy::too_many_arguments)]
    pub async fn attach_stream<R, P>(
        &self,
        ticket: &IntentTicket,
        target: &AttachTarget<'_>,
        name: &str,
        reader: R,
        size: u64,
        meta: &AttachmentMeta,
        progress: P,
    ) -> Result<Attached>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        self.attach_stream_staged(ticket, target, name, reader, size, meta, progress).await.map_err(|failure| failure.error)
    }

    /// [`Client::attach_stream`], saying on failure whether the file was up and its message being posted
    /// ([`AttachFailure::posting`]): before that, nothing of it is in the conversation, and it can go again.
    // The write's ticket is the eighth: a write takes one where it is called (`ticket`).
    #[allow(clippy::too_many_arguments)]
    pub async fn attach_stream_staged<R, P>(
        &self,
        ticket: &IntentTicket,
        target: &AttachTarget<'_>,
        name: &str,
        reader: R,
        size: u64,
        meta: &AttachmentMeta,
        progress: P,
    ) -> std::result::Result<Attached, AttachFailure>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        self.ticketed(ticket);
        if target.conversation_subfolders {
            self.attach_via_draft(target, name, reader, size, meta, progress).await
        } else {
            self.attach_classic(target, name, reader, size, meta, progress).await
        }
    }

    async fn attach_classic<R, P>(
        &self,
        target: &AttachTarget<'_>,
        name: &str,
        reader: R,
        size: u64,
        meta: &AttachmentMeta,
        progress: P,
    ) -> std::result::Result<Attached, AttachFailure>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        let folder = target.folder.trim_matches('/');
        self.make_folders(target.user_id, folder).await.map_err(AttachFailure::uploading)?;
        let candidates: Vec<String> = (0..=MAX_NAME_TRIES)
            .map(|number| {
                let candidate_name = numbered_name(name, number);
                if folder.is_empty() { candidate_name } else { format!("{folder}/{candidate_name}") }
            })
            .collect();
        let path = self.upload_to_first_free(target.user_id, &candidates, reader, size, UploadOptions::default(), progress).await.map_err(AttachFailure::uploading)?;
        let share = ShareToConversation {
            share_type: 10,
            share_with: target.token,
            path: format!("/{path}"),
            reference_id: &meta.reference_id,
            talk_meta_data: meta.talk_meta_data(),
        };
        let request = self.request(reqwest::Method::POST, "ocs/v2.php/apps/files_sharing/api/v1/shares").map_err(AttachFailure::uploading)?.json(&share);
        ocs::send::<serde_json::Value>(request, "sharing a file into the conversation").await.map_err(AttachFailure::posting)?;
        self.wrote(crate::Writing::Posted { token: target.token });
        let final_name = path.rsplit('/').next().unwrap_or(&path).to_string();
        Ok(Attached { path, name: final_name })
    }

    /// Shares a file already in the account's files (`path`, as a message's file names it) into a conversation: how a
    /// file is passed on from one conversation to another, as Talk has no forwarding of its own.
    pub async fn share_existing_file(&self, ticket: &IntentTicket, token: &str, path: &str, meta: &AttachmentMeta) -> Result<()> {
        self.ticketed(ticket);
        self.require_credentials("sharing a file into the conversation")?;
        let share = ShareToConversation {
            share_type: 10,
            share_with: token,
            path: format!("/{}", path.trim_start_matches('/')),
            reference_id: &meta.reference_id,
            talk_meta_data: meta.talk_meta_data(),
        };
        let request = self.request(reqwest::Method::POST, "ocs/v2.php/apps/files_sharing/api/v1/shares")?.json(&share);
        ocs::send::<serde_json::Value>(request, "sharing a file into the conversation").await?;
        self.wrote(crate::Writing::Posted { token });
        Ok(())
    }

    async fn attach_via_draft<R, P>(
        &self,
        target: &AttachTarget<'_>,
        name: &str,
        reader: R,
        size: u64,
        meta: &AttachmentMeta,
        progress: P,
    ) -> std::result::Result<Attached, AttachFailure>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        let probe = self
            .request(reqwest::Method::POST, &format!("{CHAT_BASE}/chat/{}/attachment/folder", target.token))
            .map_err(AttachFailure::uploading)?
            .json(&serde_json::json!({ "fileNames": [name] }));
        let draft: DraftFolder = ocs::send(probe, "the conversation's upload folder").await.map_err(AttachFailure::uploading)?.data;
        // A temporary name inside the Draft folder, as Talk asks: the reference id is random already.
        let extension = name.rsplit_once('.').map(|(_, extension)| format!(".{extension}")).unwrap_or_default();
        let folder = draft.folder.trim_matches('/');
        let temporary = format!("{folder}/{}{extension}", meta.reference_id);
        let options = UploadOptions { overwrite: true, ..UploadOptions::default() };
        self.upload_to_first_free(target.user_id, std::slice::from_ref(&temporary), reader, size, options, progress).await.map_err(AttachFailure::uploading)?;
        let post = self
            .request(reqwest::Method::POST, &format!("{CHAT_BASE}/chat/{}/attachment", target.token))
            .map_err(AttachFailure::uploading)?
            .json(&serde_json::json!({
                "filePath": temporary,
                "fileName": name,
                "referenceId": meta.reference_id,
                "talkMetaData": meta.talk_meta_data(),
            }));
        let posted: AttachmentPosted = ocs::send(post, "posting the attachment").await.map_err(AttachFailure::posting)?.data;
        self.wrote(crate::Writing::Posted { token: target.token });
        // `renames` maps the name asked for to the one given, when it had to change.
        let final_name = posted
            .renames
            .iter()
            .find_map(|rename| rename.get(name).cloned())
            .unwrap_or_else(|| name.to_string());
        Ok(Attached { path: temporary, name: final_name })
    }

    /// Uploads a file from a stream of `size` bytes into the account's files, chunked when it is larger than
    /// `options.chunk_size`. Without `options.overwrite`, a taken path is refused (412).
    // The write's ticket is the eighth: a write takes one where it is called (`ticket`).
    #[allow(clippy::too_many_arguments)]
    pub async fn upload_file<R, P>(&self, ticket: &IntentTicket, user_id: &str, path: &str, reader: R, size: u64, options: UploadOptions, progress: P) -> Result<()>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        self.ticketed(ticket);
        self.upload_to_first_free(user_id, &[path.to_string()], reader, size, options, progress).await.map(|_| ())
    }

    /// Uploads to the first of `candidates` that is free (or to the first, overwriting), and answers which. The
    /// stream is read once: a small file is held while names are tried, a large one waits in its upload folder.
    async fn upload_to_first_free<R, P>(
        &self,
        user_id: &str,
        candidates: &[String],
        mut reader: R,
        size: u64,
        options: UploadOptions,
        mut progress: P,
    ) -> Result<String>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        let options = options.within(None);
        let total = Some(size);
        progress(Transfer { done: 0, total });
        if size <= options.chunk_size {
            let mut bytes = Vec::with_capacity(size as usize);
            (&mut reader).take(size).read_to_end(&mut bytes).await.map_err(|source| Error::Local { what: "reading the file", source })?;
            check_length(bytes.len() as u64, size)?;
            check_drained(&mut reader, size).await?;
            for candidate in candidates {
                match self.put(user_id, candidate, bytes.clone(), options.overwrite).await {
                    Ok(()) => {
                        progress(Transfer { done: size, total });
                        return Ok(candidate.clone());
                    }
                    Err(Error::Status { status: 412, .. }) if !options.overwrite => continue,
                    Err(error) => return Err(error),
                }
            }
            return Err(Error::Status { what: "uploading", status: 412, message: Some("every name is taken".into()) });
        }
        let chunks = size.div_ceil(options.chunk_size);
        if chunks > MAX_CHUNKS {
            return Err(Error::Local {
                what: "uploading",
                source: std::io::Error::other(format!("{size} bytes need more than {MAX_CHUNKS} chunks")),
            });
        }
        let first = candidates.first().ok_or(Error::Address("no path to upload to".into()))?;
        let upload = self.upload_folder_url(user_id)?;
        let destination = self.dav_url(user_id, first)?;
        let outcome = self.upload_chunks(&upload, &destination, &mut reader, size, options.chunk_size, &mut progress).await;
        if let Err(error) = outcome {
            self.abort_upload(&upload).await;
            return Err(error);
        }
        for candidate in candidates {
            let destination = self.dav_url(user_id, candidate)?;
            let mut chunk_file = upload.clone();
            chunk_file.path_segments_mut().map_err(|_| Error::Address(upload.to_string()))?.push(".file");
            let mut request = self
                .request_url(reqwest::Method::from_bytes(b"MOVE").expect("a method"), chunk_file)
                .timeout(UPLOAD_TIMEOUT)
                .header("Destination", destination.as_str())
                .header("OC-Total-Length", size.to_string());
            if !options.overwrite {
                request = request.header("Overwrite", "F");
            }
            let status = request.send().await?.status().as_u16();
            match status {
                200..=299 => return Ok(candidate.clone()),
                412 if !options.overwrite => continue,
                401 => {
                    self.abort_upload(&upload).await;
                    return Err(Error::Unauthorized { what: "uploading" });
                }
                status => {
                    self.abort_upload(&upload).await;
                    return Err(Error::Status { what: "assembling the upload", status, message: None });
                }
            }
        }
        self.abort_upload(&upload).await;
        Err(Error::Status { what: "uploading", status: 412, message: Some("every name is taken".into()) })
    }

    /// Makes the upload folder and sends the chunks into it, numbered from 1.
    async fn upload_chunks<R, P>(
        &self,
        upload: &url::Url,
        destination: &url::Url,
        reader: &mut R,
        size: u64,
        chunk_size: u64,
        progress: &mut P,
    ) -> Result<()>
    where
        R: AsyncRead + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        let response = self
            .request_url(reqwest::Method::from_bytes(b"MKCOL").expect("a method"), upload.clone())
            .header("Destination", destination.as_str())
            .send()
            .await?;
        match response.status().as_u16() {
            200..=299 => {}
            401 => return Err(Error::Unauthorized { what: "uploading" }),
            status => return Err(Error::Status { what: "starting a chunked upload", status, message: None }),
        }
        let mut sent = 0u64;
        let mut number = 0u32;
        while sent < size {
            number += 1;
            let length = chunk_size.min(size - sent);
            let mut chunk = Vec::with_capacity(length as usize);
            (&mut *reader).take(length).read_to_end(&mut chunk).await.map_err(|source| Error::Local { what: "reading the file", source })?;
            if chunk.len() as u64 != length {
                return check_length(sent + chunk.len() as u64, size);
            }
            let mut chunk_url = upload.clone();
            chunk_url.path_segments_mut().map_err(|_| Error::Address(upload.to_string()))?.push(&format!("{number:05}"));
            let response = self
                .request_url(reqwest::Method::PUT, chunk_url)
                .timeout(UPLOAD_TIMEOUT)
                .header("Destination", destination.as_str())
                .header("OC-Total-Length", size.to_string())
                .body(chunk)
                .send()
                .await?;
            match response.status().as_u16() {
                200..=299 => {}
                401 => return Err(Error::Unauthorized { what: "uploading" }),
                status => return Err(Error::Status { what: "uploading a chunk", status, message: None }),
            }
            sent += length;
            progress(Transfer { done: sent, total: Some(size) });
        }
        check_drained(reader, size).await
    }

    /// Drops an unfinished upload's folder, so its chunks do not wait on the server for the clean-up job.
    async fn abort_upload(&self, upload: &url::Url) {
        let _ = self.request_url(reqwest::Method::DELETE, upload.clone()).send().await;
    }

    fn upload_folder_url(&self, user_id: &str) -> Result<url::Url> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_nanos()).unwrap_or(0);
        let id = format!("vox-nubis-{nanos:x}-{:x}-{:x}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        self.endpoint(&format!("remote.php/dav/uploads/{}/{id}", encode_segment(user_id)))
    }

    /// Makes a folder (and its parents) in the account's files; one that exists is fine.
    pub async fn make_folder(&self, ticket: &IntentTicket, user_id: &str, path: &str) -> Result<()> {
        self.ticketed(ticket);
        self.make_folders(user_id, path).await
    }

    /// [`Client::make_folder`], as a step of a write already ticketed.
    async fn make_folders(&self, user_id: &str, path: &str) -> Result<()> {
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
    pub async fn put_file(&self, ticket: &IntentTicket, user_id: &str, path: &str, bytes: Vec<u8>, overwrite: bool) -> Result<()> {
        self.ticketed(ticket);
        self.put(user_id, path, bytes, overwrite).await
    }

    /// [`Client::put_file`], as a step of a write already ticketed.
    async fn put(&self, user_id: &str, path: &str, bytes: Vec<u8>, overwrite: bool) -> Result<()> {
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

    /// Downloads a file into a stream, a chunk at a time, reporting progress (the total when the server says it).
    /// Answers the bytes written. Fails if the server sends nothing for [`STALL_TIMEOUT`].
    pub async fn download_to<W, P>(&self, user_id: &str, path: &str, writer: &mut W, mut progress: P) -> Result<u64>
    where
        W: AsyncWrite + Unpin + Send,
        P: FnMut(Transfer) + Send,
    {
        let url = self.dav_url(user_id, path)?;
        let mut response = self.request_url(reqwest::Method::GET, url).timeout(STREAM_DEADLINE).send().await?;
        match response.status().as_u16() {
            200..=299 => {}
            401 => return Err(Error::Unauthorized { what: "downloading" }),
            status => return Err(Error::Status { what: "downloading", status, message: None }),
        }
        let total = response.content_length();
        let mut done = 0u64;
        progress(Transfer { done, total });
        loop {
            let next = tokio::time::timeout(STALL_TIMEOUT, response.chunk()).await.map_err(|_| Error::Local {
                what: "downloading",
                source: std::io::Error::new(std::io::ErrorKind::TimedOut, "the server stopped sending"),
            })?;
            let Some(chunk) = next? else { break };
            writer.write_all(&chunk).await.map_err(|source| Error::Local { what: "writing the download", source })?;
            done += chunk.len() as u64;
            progress(Transfer { done, total });
        }
        writer.flush().await.map_err(|source| Error::Local { what: "writing the download", source })?;
        Ok(done)
    }

    /// Reads a file from the account's files from byte `offset` on, as a video plays: a range request
    /// (`Range: bytes=offset-`), so a seek fetches only what it needs, whatever the file's size. A server that ignores
    /// the range answers the whole file, from byte 0 ([`FileReader::ranged`] says which). An offset at or past the
    /// end reads nothing. The bytes come a chunk at a time ([`FileReader::chunk`]), each within [`STALL_TIMEOUT`].
    pub async fn read_file_from(&self, user_id: &str, path: &str, offset: u64) -> Result<FileReader> {
        self.read_range(user_id, path, offset, None).await
    }

    /// Reads `length` bytes of a file from byte `offset` (`Range: bytes=offset-last`): a piece a player asks for alone,
    /// without the rest of the file coming after it. Otherwise as [`Client::read_file_from`]: a server that ignores the
    /// range answers the whole file from byte 0.
    pub async fn read_file_part(&self, user_id: &str, path: &str, offset: u64, length: u64) -> Result<FileReader> {
        self.read_range(user_id, path, offset, Some(offset + length.max(1) - 1)).await
    }

    async fn read_range(&self, user_id: &str, path: &str, offset: u64, last: Option<u64>) -> Result<FileReader> {
        let url = self.dav_url(user_id, path)?;
        let range = match last {
            Some(last) => format!("bytes={offset}-{last}"),
            None => format!("bytes={offset}-"),
        };
        let response = self
            .request_url(reqwest::Method::GET, url)
            .header(reqwest::header::RANGE, range)
            .timeout(STREAM_DEADLINE)
            .send()
            .await?;
        let content_range = || response.headers().get(reqwest::header::CONTENT_RANGE).and_then(|value| value.to_str().ok()).and_then(content_range);
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        match response.status().as_u16() {
            206 => {
                let (start, total) = content_range().ok_or(Error::Status { what: "reading a file", status: 206, message: Some("no Content-Range".into()) })?;
                Ok(FileReader { response: Some(response), start, total, ranged: true, content_type })
            }
            200..=299 => {
                let total = response.content_length();
                Ok(FileReader { response: Some(response), start: 0, total, ranged: false, content_type })
            }
            // Asked from the end on: nothing to read.
            416 => Ok(FileReader { total: content_range().and_then(|(_, total)| total), response: None, start: offset, ranged: true, content_type }),
            401 => Err(Error::Unauthorized { what: "reading a file" }),
            status => Err(Error::Status { what: "reading a file", status, message: None }),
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

/// A file read from a byte on ([`Client::read_file_from`]).
pub struct FileReader {
    response: Option<reqwest::Response>,
    /// The byte the first chunk is at: the offset asked, or 0 where the server ignored the range.
    pub start: u64,
    /// The file's length, where the server says it.
    pub total: Option<u64>,
    /// Whether the server answered the range asked; where it did not, the bytes start at 0.
    pub ranged: bool,
    /// The file's type as the server sends it (`video/mp4`), without its parameters; none where it sends none.
    pub content_type: Option<String>,
}

impl FileReader {
    /// The next bytes, or `None` at the end. Fails if the server sends nothing for [`STALL_TIMEOUT`].
    pub async fn chunk(&mut self) -> Result<Option<bytes::Bytes>> {
        let Some(response) = self.response.as_mut() else { return Ok(None) };
        let next = tokio::time::timeout(STALL_TIMEOUT, response.chunk()).await.map_err(|_| Error::Local {
            what: "reading a file",
            source: std::io::Error::new(std::io::ErrorKind::TimedOut, "the server stopped sending"),
        })?;
        Ok(next?)
    }
}

/// A `Content-Range` answer's first byte and the whole length (`bytes 100-199/1000`, `bytes 100-199/*`, and
/// `bytes */1000` for a range past the end).
fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let total = if total.trim() == "*" { None } else { Some(total.trim().parse().ok()?) };
    if range.trim() == "*" {
        return Some((total?, total));
    }
    let (first, _) = range.split_once('-')?;
    Some((first.trim().parse().ok()?, total))
}

/// How long one upload request (a whole small file, or one chunk) or a download into memory may take.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// A stream that holds more than it was said to is a mistake too: the file would be cut short.
async fn check_drained<R: AsyncRead + Unpin + Send>(reader: &mut R, size: u64) -> Result<()> {
    let mut extra = [0u8; 1];
    let more = reader.read(&mut extra).await.map_err(|source| Error::Local { what: "reading the file", source })?;
    if more > 0 {
        return check_length(size + 1, size);
    }
    Ok(())
}

/// A stream that held fewer or more bytes than it was said to.
fn check_length(read: u64, expected: u64) -> Result<()> {
    if read == expected {
        return Ok(());
    }
    Err(Error::Local {
        what: "reading the file",
        source: std::io::Error::new(std::io::ErrorKind::UnexpectedEof, format!("it holds {read} bytes or more, not the {expected} said")),
    })
}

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
    /// With `reply_to`, a private reply's group conversation (capability `private-reply`; [`crate::chat::SendMessage::reply_to_token`]).
    pub reply_to_token: Option<String>,
    pub silent: bool,
    /// `voice-message` for a voice message ([`AttachmentMeta::voice_message`]); `None` for an ordinary file.
    pub message_type: Option<String>,
    /// Posts it into a thread (capability `threads`).
    pub thread_id: Option<i64>,
    /// Starts a thread with it, under this title (capability `threads`).
    pub thread_title: Option<String>,
}

/// The message type of a voice message (capability `voice-message-sharing`): Talk shows it as a player, and lists
/// it under the `voice` shared items.
pub const VOICE_MESSAGE: &str = "voice-message";

/// The only types Talk takes as a voice message (by the file's type, which Nextcloud reads from its name: `.mp3`,
/// `.wav`). Anything else is posted as an ordinary file, without a word.
pub const VOICE_MESSAGE_TYPES: [&str; 2] = ["audio/mpeg", "audio/wav"];

impl AttachmentMeta {
    /// A voice message: a recording in one of [`VOICE_MESSAGE_TYPES`], shown as a player rather than a file.
    pub fn voice_message(reference_id: &str) -> Self {
        AttachmentMeta { reference_id: reference_id.to_string(), message_type: Some(VOICE_MESSAGE.into()), ..Default::default() }
    }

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
            #[serde(skip_serializing_if = "Option::is_none")]
            reply_to_token: Option<&'a str>,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            silent: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            thread_id: Option<i64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            thread_title: Option<&'a str>,
        }
        serde_json::to_string(&TalkMetaData {
            message_type: self.message_type.as_deref(),
            caption: self.caption.as_deref().filter(|caption| !caption.is_empty()),
            reply_to: self.reply_to,
            reply_to_token: self.reply_to.and(self.reply_to_token.as_deref()),
            silent: self.silent,
            thread_id: self.thread_id,
            thread_title: self.thread_title.as_deref().filter(|title| !title.is_empty()),
        })
        .expect("serialisable")
    }
}

/// Why an attachment failed, and at which step.
#[derive(Debug)]
pub struct AttachFailure {
    pub error: Error,
    /// It failed posting the message, the file being up: the message may be in the conversation, as the request
    /// may have arrived (unless [`Error::nothing_sent`]). Before this step nothing of it is there to see.
    pub posting: bool,
}

impl AttachFailure {
    fn uploading(error: Error) -> Self {
        AttachFailure { error, posting: false }
    }

    fn posting(error: Error) -> Self {
        AttachFailure { error, posting: true }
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

    /// A server on this machine that answers one request with `answer`, handing back the request it got.
    fn one_answer(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        (address, served)
    }

    #[tokio::test]
    async fn a_file_is_read_from_an_offset_with_the_credentials_in_a_header_never_the_address() {
        let (address, served) = one_answer("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 100-104/1000\r\nContent-Type: Video/MP4; charset=binary\r\nContent-Length: 5\r\n\r\nhello");
        let client = Client::new(&address, "test").unwrap().signed_in(crate::Credentials { login_name: "alice".into(), app_password: "secret-app-password".into() });
        let mut reader = client.read_file_from("alice", "/Talk/Video.mp4", 100).await.unwrap();
        assert_eq!((reader.start, reader.total, reader.ranged), (100, Some(1000), true));
        assert_eq!(reader.content_type.as_deref(), Some("video/mp4"), "the type without its parameters");
        assert_eq!(reader.chunk().await.unwrap().as_deref(), Some(&b"hello"[..]));
        let request = served.join().unwrap();
        let first = request.lines().next().unwrap();
        assert_eq!(first, "GET /remote.php/dav/files/alice/Talk/Video.mp4 HTTP/1.1");
        assert!(request.to_ascii_lowercase().contains("range: bytes=100-"), "{request}");
        assert!(request.to_ascii_lowercase().contains("authorization: basic "), "the credentials go in a header");
        assert!(!first.contains("secret") && !first.contains('@'), "never in the address");
    }

    #[tokio::test]
    async fn a_piece_is_asked_for_alone() {
        let (address, served) = one_answer("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 100-104/1000\r\nContent-Length: 5\r\n\r\nhello");
        let client = Client::new(&address, "test").unwrap();
        let mut reader = client.read_file_part("alice", "/Talk/Video.mp4", 100, 5).await.unwrap();
        assert_eq!((reader.start, reader.total, reader.ranged), (100, Some(1000), true));
        assert_eq!(reader.chunk().await.unwrap().as_deref(), Some(&b"hello"[..]));
        assert!(served.join().unwrap().to_ascii_lowercase().contains("range: bytes=100-104\r\n"));
    }

    #[tokio::test]
    async fn a_server_that_ignores_the_range_is_read_from_the_start() {
        let (address, served) = one_answer("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nwhole");
        let client = Client::new(&address, "test").unwrap();
        let reader = client.read_file_from("alice", "/Talk/Video.mp4", 100).await.unwrap();
        assert_eq!((reader.start, reader.total, reader.ranged), (0, Some(5), false));
        assert_eq!(reader.content_type, None);
        served.join().unwrap();
    }

    #[test]
    fn a_range_answer_says_where_it_starts_and_the_whole_length() {
        assert_eq!(content_range("bytes 100-199/1000"), Some((100, Some(1000))));
        assert_eq!(content_range("bytes 0-0/*"), Some((0, None)));
        assert_eq!(content_range("bytes */1000"), Some((1000, Some(1000))));
        assert_eq!(content_range(" bytes 5-9/10 "), Some((5, Some(10))));
        assert_eq!(content_range("items 0-1/2"), None);
        assert_eq!(content_range("bytes x-1/2"), None);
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
    fn voice_messages_and_threads_travel_in_the_meta_data() {
        let voice = AttachmentMeta { thread_id: Some(146), ..AttachmentMeta::voice_message("r") };
        assert_eq!(voice.talk_meta_data(), r#"{"messageType":"voice-message","threadId":146}"#);
        let private = AttachmentMeta { reply_to: Some(7143), reply_to_token: Some("group".into()), ..AttachmentMeta::default() };
        assert_eq!(private.talk_meta_data(), r#"{"replyTo":7143,"replyToToken":"group"}"#);
    }

    #[test]
    fn chunk_sizes_stay_within_the_server_and_nextcloud() {
        assert_eq!(UploadOptions::default().within(Some(100 * 1024 * 1024)).chunk_size, DEFAULT_CHUNK_SIZE);
        assert_eq!(UploadOptions::default().within(Some(6 * 1024 * 1024)).chunk_size, 6 * 1024 * 1024);
        assert_eq!(UploadOptions::default().within(Some(1024)).chunk_size, MIN_CHUNK_SIZE);
        assert_eq!(UploadOptions::default().within(None).chunk_size, DEFAULT_CHUNK_SIZE);
    }

    #[test]
    fn upload_folders_are_unique() {
        let client = Client::new("https://example.com/nc", "test").unwrap();
        let first = client.upload_folder_url("alice@example.com").unwrap();
        assert!(first.as_str().starts_with("https://example.com/nc/remote.php/dav/uploads/alice%40example.com/vox-nubis-"));
        assert_ne!(first, client.upload_folder_url("alice@example.com").unwrap());
    }

    #[test]
    fn user_info_reads_the_display_name() {
        let user: UserInfo =
            serde_json::from_str(r#"{"id":"alice","display-name":"Alice A","displayname":"Alice A","email":null}"#).unwrap();
        assert_eq!(user.display_name, "Alice A");
    }
}
