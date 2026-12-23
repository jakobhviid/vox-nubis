//! Videos and sound files played on the Mac (ROADMAP.md, M3, step 16; docs/mac-design.md, "Videos";
//! ARCHITECTURE.md, "Playing videos"): what the player opens, decided by the core's `playing` rules as on Linux, and
//! the file's bytes from any offset for AVFoundation's resource loader.
//!
//! **The bytes, never an address.** [`Conversation::open_playing`] asks the server for the file's start and answers
//! how it plays ([`Playing`]): streamed from a [`FileSource`], fetched whole into the cache first (small, from a
//! server that sends no parts), or not here, with the core's words for why. A [`FileSource`] reads ranges through the
//! core's client (`talk_api::Client::read_file_from`), so the app password and the certificates trusted by their
//! fingerprint stay in the core: Swift's `AVAssetResourceLoaderDelegate` asks it for an offset and a length and hands
//! AVFoundation the bytes.
//!
//! **A few readers kept open, and what was just read.** AVFoundation asks for the file in pieces, often several places
//! at once (an MP4's index at its end while the pictures play from the start), and often again for bytes it was just
//! handed (it cancels a request and asks from a little before where it ended). Each read is answered from the last
//! [`RECENT_BYTES`] read where it can, then continues a reader already open at that byte, so a piece after a piece
//! costs no new request, and opens a new range request where there is none, so a seek fetches from where it lands and
//! nothing between; a small read elsewhere is asked for alone ([`SMALL_READ`]). At most [`OPEN_READERS`] wait between
//! reads; what is held is their next piece and the recent bytes, never the file.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use talk_api::files::FileReader;
use talk_api::rich::FileRef;
use vox_core::playing::{self as core, Container, Way};

use crate::failure::FailureKind;
use crate::timeline::{Conversation, FileView};
use crate::{cancellable, BridgeError, Cancel};

/// The readers kept open between reads, each where its last read ended.
pub const OPEN_READERS: usize = 4;

/// A read smaller than this that neither the recent bytes nor a reader at its byte answer is asked for alone
/// ([`talk_api::Client::read_file_part`]), with no reader left open after it. AVFoundation reads the sound's pages,
/// interleaved between the pictures it read long before, one at a time as it plays them: a reader following them would
/// read the pictures between them again.
pub const SMALL_READ: u64 = 256 * 1024;

/// How far an idle reader is read on to reach a read a little ahead of it (AVFoundation skips pages it holds), its
/// bytes kept with the recent ones, rather than a new request: less than a request's round trip costs.
pub const SKIP_BYTES: u64 = 1024 * 1024;

/// The most of what was read lately that is kept, to answer AVFoundation asking again: a few seconds of a phone's
/// video.
pub const RECENT_BYTES: usize = 32 * 1024 * 1024;

/// What one run of recent bytes grows to before the next starts, so the oldest go a run at a time.
const RUN_BYTES: usize = 1024 * 1024;

/// The most one read hands over: AVFoundation asks for pieces this size or smaller, and the next read goes on from
/// where it ended.
pub const LARGEST_READ: u64 = 4 * 1024 * 1024;

/// What a file is to the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlayKind {
    Video,
    /// A sound file (not a voice message).
    Sound,
}

impl From<core::Playable> for PlayKind {
    fn from(playable: core::Playable) -> Self {
        match playable {
            core::Playable::Video => PlayKind::Video,
            core::Playable::Sound => PlayKind::Sound,
        }
    }
}

/// Why the player cannot play a file (`vox_core::playing::CannotPlay`, the Mac's cases).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PlayProblem {
    /// A kind AVFoundation does not open (WebM, Matroska, Ogg).
    UnsupportedContainer,
    /// The server sends the file only whole, and it is larger than `vox_core::playing::FETCH_LIMIT`.
    TooLargeWhole,
    /// The file could not be read from the server, for this kind of failure where it is known.
    Unreadable { kind: Option<FailureKind> },
    /// AVFoundation could not play it (its words go to the log).
    Other,
}

impl From<&PlayProblem> for core::CannotPlay {
    fn from(problem: &PlayProblem) -> Self {
        match problem {
            PlayProblem::UnsupportedContainer => core::CannotPlay::UnsupportedContainer,
            PlayProblem::TooLargeWhole => core::CannotPlay::TooLargeWhole,
            PlayProblem::Unreadable { kind } => core::CannotPlay::Unreadable(kind.map(Into::into)),
            PlayProblem::Other => core::CannotPlay::Other,
        }
    }
}

/// The player's title and sentence for a problem, as Linux's player says them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlayWords {
    pub title: String,
    pub text: String,
}

/// The player's words for `problem`.
#[uniffi::export]
pub fn play_words(problem: PlayProblem) -> PlayWords {
    let reason = core::CannotPlay::from(&problem);
    PlayWords { title: reason.title(), text: reason.text() }
}

/// What a file's card says under its name where the Mac's player does not open it (`FileView::plays_here`).
#[uniffi::export]
pub fn plays_elsewhere_words() -> String {
    core::plays_elsewhere()
}

/// Trims the cache's folder of files fetched to open elsewhere, Quick Look or drag out (one folder per file) to the
/// core's limits (`vox_core::playing::FETCHED_LIMIT` and `FETCHED_DAYS`): the bytes freed. It reads the disk: call it
/// off the main thread, once as the app starts.
#[uniffi::export]
pub fn trim_fetched_files(folder: String) -> u64 {
    core::trim_fetched(std::path::Path::new(&folder), core::FETCHED_LIMIT, core::FETCHED_DAYS)
}

/// Whether the Mac's player opens a file of this container: AVFoundation's kinds (the design's option 1). The one
/// place that says so, should a second media stack ever play the rest (docs/mac-design.md, "Videos").
pub(crate) fn plays_here(container: Container) -> bool {
    container.plays_on_apple()
}

/// How a file plays, from the server's first answer ([`Conversation::open_playing`]).
#[derive(uniffi::Enum)]
pub enum Playing {
    /// Streamed: AVFoundation's resource loader reads `source`; `length` and `content_type` fill its content
    /// information.
    Stream { source: Arc<FileSource>, length: u64, content_type: String },
    /// Fetched whole into the folder given, at `path`: the app empties the folder as the player closes.
    Fetched { path: String },
    /// It does not play here: the words say why and what to do.
    Cannot { problem: PlayProblem, words: PlayWords },
}

impl Playing {
    fn cannot(problem: PlayProblem) -> Self {
        let words = play_words(problem.clone());
        Playing::Cannot { problem, words }
    }
}

#[uniffi::export]
impl Conversation {
    /// Opens a file of the conversation to play: asks the server for its start and answers how it plays, by the
    /// core's rules (`vox_core::playing::way`). `folder` is the cache's playing folder, emptied first, where a small
    /// file from a server that sends no parts is fetched; `cancel` stops that fetch when the player closes.
    pub async fn open_playing(&self, file: FileView, folder: String, cancel: Arc<Cancel>) -> Result<Playing, BridgeError> {
        let client = self.inner.session.client.clone();
        let user_id = self.inner.session.account.user_id.clone();
        cancellable(Some(cancel), async move { Ok(opening(client, user_id, file_ref(&file), std::path::PathBuf::from(folder)).await) }).await
    }
}

/// The file Talk named, as the core reads it, from what Swift holds.
fn file_ref(file: &FileView) -> FileRef {
    FileRef { id: file.id.clone(), name: file.name.clone(), path: file.path.clone(), mimetype: file.mimetype.clone(), size: file.size, ..Default::default() }
}

/// [`Conversation::open_playing`]'s decision, apart from the conversation for its tests.
async fn opening(client: talk_api::Client, user_id: String, file: FileRef, folder: std::path::PathBuf) -> Playing {
    let container = Container::of(&file);
    if core::playable(&file).is_none() {
        return Playing::cannot(PlayProblem::Other);
    }
    if !plays_here(container) {
        return Playing::cannot(PlayProblem::UnsupportedContainer);
    }
    // A copy an earlier player left (a crash) goes now: one at a time.
    let _ = std::fs::remove_dir_all(&folder);
    let reader = match client.read_file_from(&user_id, &file.path, 0).await {
        Ok(reader) => reader,
        Err(error) => {
            vox_core::failure::log(vox_core::failure::Action::Play, &error);
            return Playing::cannot(PlayProblem::Unreadable { kind: Some(vox_core::failure::Kind::of(&error).into()) });
        }
    };
    let total = reader.total.or(file.size);
    let content_type = core::content_type(reader.content_type.as_deref(), &file);
    match (core::way(reader.ranged, total, container), total) {
        (Way::Stream, Some(length)) => {
            log::info!("playing: streamed, {length} bytes of {content_type}");
            Playing::Stream { source: Arc::new(FileSource::new(client, user_id, file.path, length, reader)), length, content_type }
        }
        // A length AVFoundation needs, and neither the server nor Talk said.
        (Way::Stream, None) => Playing::cannot(PlayProblem::Other),
        (Way::FetchFirst, _) => {
            drop(reader);
            log::info!("playing: the server sends no parts; fetched whole first");
            match fetch_whole(&client, &user_id, &file, &folder).await {
                Ok(path) => Playing::Fetched { path: path.to_string_lossy().into_owned() },
                Err(error) => {
                    vox_core::failure::log(vox_core::failure::Action::Play, &error);
                    let _ = std::fs::remove_dir_all(&folder);
                    Playing::cannot(PlayProblem::Unreadable { kind: Some(vox_core::failure::Kind::of(&error).into()) })
                }
            }
        }
        (Way::TooLarge, _) => Playing::cannot(PlayProblem::TooLargeWhole),
    }
}

/// A file fetched whole into `folder`, under its name.
async fn fetch_whole(client: &talk_api::Client, user_id: &str, file: &FileRef, folder: &std::path::Path) -> talk_api::Result<std::path::PathBuf> {
    let local = |source: std::io::Error| talk_api::Error::Local { what: "keeping a file to play", source };
    std::fs::create_dir_all(folder).map_err(local)?;
    let target = folder.join(crate::timeline::sanitized(&file.name));
    let mut writer = tokio::fs::File::create(&target).await.map_err(local)?;
    client.download_to(user_id, &file.path, &mut writer, |_| {}).await?;
    Ok(target)
}

/// What a [`FileSource`] has read so far, for the log and the checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct SourceStats {
    /// The bytes the server sent, all requests together.
    pub bytes_read: u64,
    /// The range requests made, the first answer's included.
    pub requests: u64,
    /// Reads under way now.
    pub reads_running: u32,
}

/// A reader open at a byte, with what its last chunk held past the read that took it.
struct OpenReader {
    reader: FileReader,
    /// The byte `left` starts at, or the next chunk when `left` is empty.
    at: u64,
    left: Vec<u8>,
}

/// The bytes read lately, in runs that never overlap, by the byte each starts at; the least recently used run goes
/// first once they hold more than [`RECENT_BYTES`].
#[derive(Default)]
struct Recent {
    runs: BTreeMap<u64, (Vec<u8>, u64)>,
    bytes: usize,
    clock: u64,
}

impl Recent {
    /// The run holding byte `at`: its start.
    fn holding(&self, at: u64) -> Option<u64> {
        self.runs.range(..=at).next_back().filter(|(start, (bytes, _))| **start + bytes.len() as u64 > at).map(|(start, _)| *start)
    }

    /// Keeps `chunk`, read from byte `at`: what no run holds yet, the run ending where it starts grown first.
    fn put(&mut self, at: u64, chunk: &[u8]) {
        let end = at + chunk.len() as u64;
        let mut position = at;
        while position < end {
            if let Some(start) = self.holding(position) {
                position = end.min(start + self.runs[&start].0.len() as u64);
                continue;
            }
            let next = self.runs.range(position + 1..).next().map_or(end, |(start, _)| (*start).min(end));
            let ending_here = self.runs.range(..position).next_back().filter(|(start, (bytes, _))| **start + bytes.len() as u64 == position && bytes.len() < RUN_BYTES).map(|(start, _)| *start);
            let from = (position - at) as usize;
            let room = ending_here.map_or(RUN_BYTES, |start| RUN_BYTES - self.runs[&start].0.len());
            let taken = room.min((next - position) as usize);
            let piece = &chunk[from..from + taken];
            self.clock += 1;
            match ending_here {
                Some(start) => {
                    let run = self.runs.get_mut(&start).expect("the run found");
                    run.0.extend_from_slice(piece);
                    run.1 = self.clock;
                }
                None => {
                    self.runs.insert(position, (piece.to_vec(), self.clock));
                }
            }
            self.bytes += taken;
            position += taken as u64;
        }
        while self.bytes > RECENT_BYTES {
            let Some(oldest) = self.runs.iter().min_by_key(|(_, (_, used))| *used).map(|(start, _)| *start) else { break };
            if let Some((bytes, _)) = self.runs.remove(&oldest) {
                self.bytes -= bytes.len();
            }
        }
    }

    /// Up to `wanted` bytes from byte `at`, as far as the runs hold them without a gap.
    fn get(&mut self, at: u64, wanted: usize) -> Vec<u8> {
        let mut found = Vec::new();
        let mut position = at;
        while found.len() < wanted {
            let Some(start) = self.holding(position) else { break };
            self.clock += 1;
            let clock = self.clock;
            let run = self.runs.get_mut(&start).expect("the run found");
            run.1 = clock;
            let from = (position - start) as usize;
            let taken = (run.0.len() - from).min(wanted - found.len());
            found.extend_from_slice(&run.0[from..from + taken]);
            position += taken as u64;
        }
        found
    }
}

/// A streamed file's bytes from any offset, for AVFoundation's resource loader. Made by
/// [`Conversation::open_playing`]; [`FileSource::close`] (or dropping it) stops every read.
#[derive(uniffi::Object)]
pub struct FileSource {
    client: talk_api::Client,
    user_id: String,
    path: String,
    length: u64,
    /// The readers waiting between reads, the most recently used last.
    idle: Mutex<VecDeque<OpenReader>>,
    recent: Mutex<Recent>,
    closed: tokio::sync::watch::Sender<bool>,
    bytes_read: AtomicU64,
    requests: AtomicU64,
    running: Arc<AtomicUsize>,
}

impl FileSource {
    fn new(client: talk_api::Client, user_id: String, path: String, length: u64, first: FileReader) -> Self {
        let idle = VecDeque::from([OpenReader { at: first.start, reader: first, left: Vec::new() }]);
        FileSource {
            client,
            user_id,
            path,
            length,
            idle: Mutex::new(idle),
            recent: Mutex::new(Recent::default()),
            closed: tokio::sync::watch::channel(false).0,
            bytes_read: AtomicU64::new(0),
            requests: AtomicU64::new(1),
            running: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// An idle reader at `offset` (or whose last chunk's rest reaches it, as the recent bytes answered that rest), or
    /// one at most `skip` bytes before it, read on to it.
    async fn waiting_at(&self, offset: u64, skip: u64) -> Option<OpenReader> {
        let waiting = {
            let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
            let reaches = |open: &OpenReader| open.at <= offset && offset <= open.at + open.left.len() as u64 + skip;
            let nearest = idle.iter().enumerate().filter(|(_, open)| reaches(open)).max_by_key(|(_, open)| open.at).map(|(index, _)| index);
            nearest.and_then(|index| idle.remove(index))
        };
        let mut open = waiting?;
        let skipped = (offset - open.at) as usize;
        if skipped <= open.left.len() {
            open.left.drain(..skipped);
            open.at = offset;
            return Some(open);
        }
        // Read on: what lies between goes to the recent bytes. A reader that ends or fails first is let go.
        match self.take(&mut open, skipped).await {
            Ok(between) if between.len() == skipped => Some(open),
            _ => None,
        }
    }

    /// A new range request from `offset`: to the end, or `part` bytes alone.
    async fn open_at(&self, offset: u64, part: Option<u64>) -> Result<OpenReader, BridgeError> {
        let requests = self.requests.fetch_add(1, Ordering::Relaxed) + 1;
        let read = self.bytes_read.load(Ordering::Relaxed);
        let reader = match part {
            Some(length) => {
                log::info!("playing: range request {requests}, {length} bytes from byte {offset} of {} ({read} bytes read so far)", self.length);
                self.client.read_file_part(&self.user_id, &self.path, offset, length).await?
            }
            None => {
                log::info!("playing: range request {requests} from byte {offset} of {} ({read} bytes read so far)", self.length);
                self.client.read_file_from(&self.user_id, &self.path, offset).await?
            }
        };
        if reader.start != offset {
            // The server answered the whole file, not the range asked: reading up to the offset would fetch what the
            // seek skipped.
            log::warn!("playing: asked from byte {offset}, the server answered from {}", reader.start);
            return Err(BridgeError::Failed { reason: String::new(), kind: FailureKind::Unreadable });
        }
        Ok(OpenReader { at: offset, reader, left: Vec::new() })
    }

    /// Up to `wanted` bytes from `open`, what is left of its last chunk first. Each chunk is kept with the recent
    /// bytes as it comes, so a read stopped halfway has not fetched it for nothing.
    async fn take(&self, open: &mut OpenReader, wanted: usize) -> Result<Vec<u8>, BridgeError> {
        let mut bytes = std::mem::take(&mut open.left);
        while bytes.len() < wanted {
            let Some(chunk) = open.reader.chunk().await? else { break };
            self.bytes_read.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            self.recent.lock().unwrap_or_else(PoisonError::into_inner).put(open.at + bytes.len() as u64, &chunk);
            bytes.extend_from_slice(&chunk);
        }
        if bytes.len() > wanted {
            open.left = bytes.split_off(wanted);
        }
        open.at += bytes.len() as u64;
        Ok(bytes)
    }

    async fn read_now(&self, offset: u64, length: u64) -> Result<Vec<u8>, BridgeError> {
        let wanted = length.min(LARGEST_READ).min(self.length.saturating_sub(offset)) as usize;
        if wanted == 0 {
            return Ok(Vec::new());
        }
        let mut bytes = self.recent.lock().unwrap_or_else(PoisonError::into_inner).get(offset, wanted);
        if bytes.len() == wanted {
            return Ok(bytes);
        }
        let from = offset + bytes.len() as u64;
        let rest = wanted - bytes.len();
        // A small piece elsewhere is asked for alone: no reader is left to follow it.
        let small = (rest as u64) < SMALL_READ;
        let part = small.then_some(rest as u64);
        let (mut open, waited) = match self.waiting_at(from, if small { 0 } else { SKIP_BYTES }).await {
            Some(open) => (open, true),
            None => (self.open_at(from, part).await?, false),
        };
        let taken = match self.take(&mut open, rest).await {
            Ok(taken) => taken,
            // A reader that waited may have been closed by the server through a long pause: once more, from there.
            Err(error) if waited => {
                log::info!("playing: a read from byte {from} failed ({error}); trying again");
                open = self.open_at(from, part).await?;
                self.take(&mut open, rest).await?
            }
            Err(error) => return Err(error),
        };
        bytes.extend_from_slice(&taken);
        if open.at < self.length && !(small && !waited) {
            let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
            idle.push_back(open);
            while idle.len() > OPEN_READERS {
                idle.pop_front();
            }
        }
        Ok(bytes)
    }
}

/// Counts a read while it runs, until its future ends or is dropped (cancelled).
struct Running(Arc<AtomicUsize>);

impl Running {
    fn start(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Running(count.clone())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[uniffi::export]
impl FileSource {
    /// The file's bytes from `offset`: `length` of them, fewer at the end of the file and at most [`LARGEST_READ`]
    /// (read on from where it ended). `cancel` stops the read when AVFoundation cancels its request; a closed source
    /// reads nothing ([`BridgeError::Cancelled`]).
    pub async fn read(self: Arc<Self>, offset: u64, length: u64, cancel: Arc<Cancel>) -> Result<Vec<u8>, BridgeError> {
        let mut closed = self.closed.subscribe();
        if *closed.borrow() {
            return Err(BridgeError::Cancelled);
        }
        let source = self.clone();
        cancellable(Some(cancel), async move {
            let _running = Running::start(&source.running);
            tokio::select! {
                result = source.read_now(offset, length) => result,
                _ = closed.wait_for(|closed| *closed) => Err(BridgeError::Cancelled),
            }
        })
        .await
    }

    /// The file's length in bytes.
    pub fn length(&self) -> u64 {
        self.length
    }

    /// What it has read so far.
    pub fn stats(&self) -> SourceStats {
        SourceStats {
            bytes_read: self.bytes_read.load(Ordering::Relaxed),
            requests: self.requests.load(Ordering::Relaxed),
            reads_running: self.running.load(Ordering::SeqCst) as u32,
        }
    }

    /// Stops every read and lets the open readers go, as the player closes.
    pub fn close(&self) {
        if self.closed.send_replace(true) {
            return;
        }
        self.idle.lock().unwrap_or_else(PoisonError::into_inner).clear();
        *self.recent.lock().unwrap_or_else(PoisonError::into_inner) = Recent::default();
        let stats = self.stats();
        log::info!("playing: closed after {} bytes of {} in {} range requests", stats.bytes_read, self.length, stats.requests);
    }
}

impl Drop for FileSource {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A file of `size` bytes, each byte its offset's low byte, so any piece says where it came from.
    fn byte_at(offset: u64) -> u8 {
        (offset % 251) as u8
    }

    /// A WebDAV server on loopback serving one file of `size` bytes: with ranges (206 from the byte asked), or
    /// ignoring them (200, the whole file). Answers every request; the ranges asked are handed back.
    async fn file_server(size: u64, ranges: bool, content_type: &'static str) -> (String, Arc<Mutex<Vec<u64>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let seen = seen.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 4096];
                    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                        let Ok(read) = stream.read(&mut buffer).await else { return };
                        if read == 0 {
                            return;
                        }
                        request.extend_from_slice(&buffer[..read]);
                    }
                    let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
                    let range = text.lines().find_map(|line| line.strip_prefix("range: bytes=")).map(str::trim).unwrap_or("0-");
                    let (from, last) = range.split_once('-').unwrap_or(("0", ""));
                    let from = from.parse::<u64>().unwrap_or(0);
                    seen.lock().unwrap().push(from);
                    let (start, stop) = if ranges { (from, last.parse::<u64>().map_or(size, |last| (last + 1).min(size))) } else { (0, size) };
                    let head = if ranges {
                        format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{size}\r\nContent-Length: {}\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n", stop - 1, stop - start)
                    } else {
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n")
                    };
                    if stream.write_all(head.as_bytes()).await.is_err() {
                        return;
                    }
                    let mut offset = start;
                    while offset < stop {
                        let end = (offset + 64 * 1024).min(stop);
                        let piece: Vec<u8> = (offset..end).map(byte_at).collect();
                        // The reader went away (a seek, a close): stop sending.
                        if stream.write_all(&piece).await.is_err() {
                            return;
                        }
                        offset = end;
                    }
                });
            }
        });
        (address, asked)
    }

    fn client(address: &str) -> talk_api::Client {
        talk_api::Client::new(address, "test").unwrap()
    }

    fn video(name: &str, mimetype: &str, size: u64) -> FileRef {
        FileRef { id: "7".into(), name: name.into(), path: format!("/Talk/{name}"), mimetype: mimetype.into(), size: Some(size), ..Default::default() }
    }

    fn folder(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("vox-bridge-playing-{name}-{}", std::process::id()))
    }

    fn expect(piece: &[u8], from: u64) {
        assert!(piece.iter().enumerate().all(|(index, byte)| *byte == byte_at(from + index as u64)), "the bytes from {from}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_large_file_streams_and_a_seek_reads_from_where_it_lands_not_what_lies_between() {
        let size = 64 * 1024 * 1024;
        let (address, asked) = file_server(size, true, "video/mp4").await;
        let file = video("Big.mp4", "video/mp4", size);
        let Playing::Stream { source, length, content_type } = opening(client(&address), "alice".into(), file, folder("stream")).await else {
            panic!("a server that sends parts streams")
        };
        assert_eq!((length, content_type.as_str()), (size, "video/mp4"));
        let cancel = || Cancel::new();
        // The first pieces come from the first answer, then from the same reader: one request so far.
        let first = source.clone().read(0, 300_000, cancel()).await.unwrap();
        assert_eq!(first.len(), 300_000);
        expect(&first, 0);
        let next = source.clone().read(300_000, 300_000, cancel()).await.unwrap();
        expect(&next, 300_000);
        assert_eq!(source.stats().requests, 1, "a piece after a piece is no new request");
        // A seek near the end: one request from there, to the end.
        let far = size - 1_000_000;
        let end = source.clone().read(far, 500_000, cancel()).await.unwrap();
        assert_eq!(end.len(), 500_000);
        expect(&end, far);
        assert_eq!(source.stats().requests, 2);
        // Back where the first reader waits: no request.
        let more = source.clone().read(600_000, 100_000, cancel()).await.unwrap();
        expect(&more, 600_000);
        assert_eq!(source.stats().requests, 2);
        // A little ahead of where a reader waits: read on to it, no request.
        let ahead = source.clone().read(900_000, 300_000, cancel()).await.unwrap();
        expect(&ahead, 900_000);
        assert_eq!(source.stats().requests, 2, "a small gap is read through");
        // Asked again for bytes it was handed, from a little before where a read ended: no request, no bytes read.
        let read_so_far = source.stats().bytes_read;
        let again = source.clone().read(200_000, 400_000, cancel()).await.unwrap();
        expect(&again, 200_000);
        assert_eq!((source.stats().requests, source.stats().bytes_read), (2, read_so_far), "answered from what was read");
        assert_eq!(asked.lock().unwrap()[..2], [0, far]);
        let stats = source.stats();
        assert!(stats.bytes_read < 16 * 1024 * 1024, "nothing like the whole file was read: {}", stats.bytes_read);
        // A small piece elsewhere: asked for alone, and no reader left to follow it.
        let page = 20_000_000;
        let read_before = source.stats().bytes_read;
        let alone = source.clone().read(page, 65_536, cancel()).await.unwrap();
        expect(&alone, page);
        assert_eq!(source.stats().requests, 3);
        assert_eq!(source.stats().bytes_read - read_before, 65_536, "only the piece was read");
        let next_page = source.clone().read(page + 200_000, 65_536, cancel()).await.unwrap();
        expect(&next_page, page + 200_000);
        assert_eq!((source.stats().requests, source.stats().bytes_read - read_before), (4, 2 * 65_536), "nothing read between the pages");
        // The end of the file: fewer bytes, then none.
        let last = source.clone().read(size - 10, 100, cancel()).await.unwrap();
        assert_eq!(last.len(), 10);
        assert!(source.clone().read(size, 100, cancel()).await.unwrap().is_empty());
        // A read larger than the largest is cut to it.
        assert_eq!(source.clone().read(1_000_000, 64 * 1024 * 1024, cancel()).await.unwrap().len() as u64, LARGEST_READ);
        source.close();
        assert!(matches!(source.clone().read(0, 10, cancel()).await, Err(BridgeError::Cancelled)), "a closed source reads nothing");
        assert_eq!(source.stats().reads_running, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_or_closed_read_stops_and_leaves_none_running() {
        // A server that answers the head and then sends nothing: a read waits on it.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    let _ = stream.read(&mut buffer).await;
                    let _ = stream.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-999999/1000000\r\nContent-Length: 1000000\r\n\r\n").await;
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                });
            }
        });
        let file = video("Stall.mov", "video/quicktime", 1_000_000);
        let Playing::Stream { source, .. } = opening(client(&address), "alice".into(), file, folder("stall")).await else { panic!("streams") };
        let cancel = Cancel::new();
        let reading = tokio::spawn(source.clone().read(0, 1000, cancel.clone()));
        while source.stats().reads_running == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        cancel.cancel();
        assert!(matches!(reading.await.unwrap(), Err(BridgeError::Cancelled)));
        // Another, stopped by closing the source.
        let reading = tokio::spawn(source.clone().read(0, 1000, Cancel::new()));
        while source.stats().reads_running == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        source.close();
        assert!(matches!(reading.await.unwrap(), Err(BridgeError::Cancelled)));
        for _ in 0..100 {
            if source.stats().reads_running == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(source.stats().reads_running, 0, "no read runs after the player closed");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_without_parts_has_small_files_fetched_first_and_large_ones_refused() {
        let (address, _) = file_server(300_000, false, "application/octet-stream").await;
        let place = folder("fetched");
        let Playing::Fetched { path } = opening(client(&address), "alice".into(), video("Small.mov", "video/quicktime", 300_000), place.clone()).await else {
            panic!("a small file is fetched first")
        };
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 300_000);
        expect(&bytes, 0);
        assert!(std::path::Path::new(&path).starts_with(&place));
        let _ = std::fs::remove_dir_all(&place);

        let large = core::FETCH_LIMIT + 1;
        let (address, _) = file_server(large, false, "video/mp4").await;
        let opened = opening(client(&address), "alice".into(), video("Large.mp4", "video/mp4", large), folder("large")).await;
        assert!(matches!(opened, Playing::Cannot { problem: PlayProblem::TooLargeWhole, .. }));
    }

    #[tokio::test]
    async fn webm_matroska_and_ogg_are_said_before_any_request() {
        // Nothing listens: a request would fail as unreachable, not as a kind that does not play.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        for (name, mimetype) in [("a.webm", "video/webm"), ("a.mkv", "video/x-matroska"), ("a.ogg", "audio/ogg")] {
            let Playing::Cannot { problem, words } = opening(client(&address), "alice".into(), video(name, mimetype, 10), folder("webm")).await else {
                panic!("{name} does not play on the Mac")
            };
            assert_eq!(problem, PlayProblem::UnsupportedContainer);
            assert_eq!(words.title, "Cannot Play");
            assert!(words.text.contains("another app"), "{}", words.text);
        }
        let unreachable = opening(client(&address), "alice".into(), video("a.mp4", "video/mp4", 10), folder("unreachable")).await;
        assert!(matches!(unreachable, Playing::Cannot { problem: PlayProblem::Unreadable { kind: Some(FailureKind::Unreachable) }, .. }));
    }

    #[test]
    fn recent_bytes_answer_what_they_hold_without_gaps_and_the_oldest_go_first() {
        let bytes = |from: u64, count: usize| (from..from + count as u64).map(byte_at).collect::<Vec<u8>>();
        let mut recent = Recent::default();
        recent.put(100, &bytes(100, 50));
        recent.put(120, &bytes(120, 60)); // overlaps: only 150..180 is new
        recent.put(300, &bytes(300, 10));
        assert_eq!(recent.bytes, 90);
        assert_eq!(recent.get(110, 1000), bytes(110, 70), "up to the gap at 180");
        assert_eq!(recent.get(305, 3), bytes(305, 3));
        assert!(recent.get(200, 10).is_empty() && recent.get(99, 10).is_empty());
        // A run grows to its size, then the next starts; past the limit the least recently used go.
        let mut recent = Recent::default();
        recent.put(0, &bytes(0, RUN_BYTES + 10));
        assert_eq!(recent.runs.len(), 2);
        let far = 1 << 40;
        recent.put(far, &bytes(far, 10));
        assert_eq!(recent.get(5, 10), bytes(5, 10), "the first run used last");
        for run in 0..(RECENT_BYTES / RUN_BYTES) as u64 {
            let at = (1 << 30) + run * RUN_BYTES as u64;
            recent.put(at, &bytes(at, RUN_BYTES));
        }
        assert!(recent.bytes <= RECENT_BYTES);
        assert!(recent.get(far, 10).is_empty(), "the least recently used went first");
    }

    #[test]
    fn the_words_are_the_cores() {
        assert_eq!(play_words(PlayProblem::Unreadable { kind: Some(FailureKind::NotFound) }).text, "The file is no longer on the server.");
        assert_eq!(play_words(PlayProblem::Other).text, "This file cannot be played here. Open it in another app.");
        assert_eq!(plays_elsewhere_words(), "Opens in another app");
        assert!(plays_here(Container::Mp4) && plays_here(Container::QuickTime) && plays_here(Container::Sound));
        assert!(!plays_here(Container::WebM) && !plays_here(Container::Matroska) && !plays_here(Container::Ogg));
    }
}
