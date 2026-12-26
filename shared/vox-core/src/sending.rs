//! A message's requests, for the account's driver as it runs a conversation's messages lane, the outbox
//! (`store::intents`, docs/store.md 3.6): a text posted, a file uploaded and posted, and what each failure means for
//! the message (PRINCIPLES.md, 1 and 2). Nothing here keeps state: the queue is the store's.
//!
//! - **Refused** by the server (a 4xx answer, the credential) or before anything was asked (longer than the server
//!   takes, attachments not allowed): failed, with the words shown after "Not sent:", for Retry, Discard or Take Back.
//! - **Refused at the connection** (nothing reached the server): it waits for the server, and goes once it answers.
//! - **Anything else** (the connection lost after the request went, a timeout, a server error, an answer that could
//!   not be read) may have reached the server: unconfirmed, and its echo is looked for among the server's recent
//!   messages ([`recent`]) before it goes again.
//! - **A file** is confirmed by its echo alone (the share's answer is not a chat message): posted, it is unconfirmed;
//!   one whose echo has not come in [`UNCONFIRMED_FILE_SECONDS`] is shown failed, so the lane moves and the person
//!   decides. An upload that broke off on the way (not at its start) goes again by itself up to [`UPLOAD_RETRIES`]
//!   times.

use crate::failure::Kind;
use crate::i18n::{fill, tr, tr_n};
use crate::store::intents::NewMessage;
use crate::timeline::OutgoingContent;
use talk_api::capabilities::TalkCapabilities;
use talk_api::chat::{Message, SendMessage};
use talk_api::files::{AttachFailure, AttachTarget, AttachmentMeta};
use talk_api::{Client, IntentTicket};

/// How many recent messages are checked for unconfirmed messages' echoes before they are sent again.
pub const ECHO_CHECK_LIMIT: u32 = 100;
/// How long a posted file may wait for its echo before it is shown failed.
pub const UNCONFIRMED_FILE_SECONDS: i64 = 120;
/// How many times a file whose upload broke off on the way (the connection lost mid-file, not refused at the start)
/// goes again by itself before it is shown failed, so a file a link always drops is not sent round for good.
pub const UPLOAD_RETRIES: u32 = 3;

/// What a message's request came to.
#[derive(Debug)]
pub enum Posted {
    /// The server's answer: the message as posted.
    Answered(Box<Message>),
    /// A file posted: its message comes as its echo, so it waits for that.
    FilePosted,
    /// Nothing of it reached the server: it waits for the server (D5), and goes once it answers.
    NotSent(talk_api::Error),
    /// It may have reached the server: unconfirmed until its echo is looked for.
    Unknown,
    /// A file's upload broke off on the way: it goes again by itself, up to [`UPLOAD_RETRIES`] times.
    BrokeOff(talk_api::Error),
    /// Refused: the words shown after "Not sent:", and why, with the server's answer where there was one.
    Refused { words: String, kind: Kind, error: Option<talk_api::Error> },
}

/// Posts a text message (a reply, a private reply, into a thread) with `ticket`, its reference id the echo's.
pub async fn send_text(client: &Client, talk: &TalkCapabilities, ticket: &IntentTicket, token: &str, message: &NewMessage) -> Posted {
    let OutgoingContent::Text(text) = &message.content else { unreachable!("a text") };
    if text.chars().count() > talk.chat.max_length {
        // Translators: why a message was not sent, after "Not sent:". {count} is the server's limit.
        let words = fill(
            tr_n("longer than the server's limit of {count} character", "longer than the server's limit of {count} characters", talk.chat.max_length as u64),
            &[("count", &talk.chat.max_length)],
        );
        return Posted::Refused { words, kind: Kind::Refused, error: None };
    }
    let request = SendMessage {
        message: text.clone(),
        reply_to: message.reply_to,
        reply_to_token: message.reply_from.clone().filter(|_| message.reply_to.is_some()),
        reference_id: Some(message.reference_id.clone()),
        silent: message.silent && talk.has("silent-send"),
        // A reply to a message in a thread goes into that thread: the thread is only said without one.
        thread_id: message.thread.filter(|_| message.reply_to.is_none()),
        ..Default::default()
    };
    match client.send_message(ticket, token, &request).await {
        Ok(sent) => Posted::Answered(Box::new(sent)),
        Err(error) => after_failure(crate::failure::Action::Send, error),
    }
}

/// What a text's failed request means for it (the module's rules).
pub fn after_failure(action: crate::failure::Action, error: talk_api::Error) -> Posted {
    let refused = match &error {
        talk_api::Error::Status { status, .. } => (400..500).contains(status) && !matches!(status, 408 | 425 | 429),
        // A refused certificate stopped the connection before anything was sent.
        talk_api::Error::Unauthorized { .. } | talk_api::Error::SignedOut { .. } | talk_api::Error::Address(_) | talk_api::Error::UntrustedCertificate(_) => true,
        _ => false,
    };
    if refused {
        Posted::Refused { words: crate::failure::why(action, &error), kind: Kind::of(&error), error: Some(error) }
    } else if error.nothing_sent() {
        Posted::NotSent(error)
    } else {
        Posted::Unknown
    }
}

/// A queued file on its way ([`upload`]): everything its upload needs, owned, so it runs beside the lane's other
/// work.
pub struct Upload {
    client: Client,
    ticket: IntentTicket,
    token: String,
    user_id: String,
    folder: String,
    conversation_subfolders: bool,
    name: String,
    meta: AttachmentMeta,
}

impl Upload {
    /// Uploads the file from a stream of `size` bytes, chunked when large, calling `progress` as it goes, and posts it.
    /// A failure says whether it was posting the message ([`AttachFailure::posting`]).
    pub async fn run<R, P>(self, reader: R, size: u64, progress: P) -> Result<(), AttachFailure>
    where
        R: tokio::io::AsyncRead + Unpin + Send,
        P: FnMut(talk_api::files::Transfer) + Send,
    {
        let target = AttachTarget { token: &self.token, user_id: &self.user_id, folder: &self.folder, conversation_subfolders: self.conversation_subfolders };
        self.client.attach_stream_staged(&self.ticket, &target, &self.name, reader, size, &self.meta, progress).await.map(|_| ())
    }
}

/// Starts sending a queued file (a voice message too) with `ticket`: what uploads and posts it, or why not (the
/// server allows no attachments for the account).
pub fn upload(client: &Client, talk: &TalkCapabilities, user_id: &str, ticket: IntentTicket, token: &str, message: &NewMessage) -> Result<Upload, Posted> {
    let OutgoingContent::File { name, caption, voice, .. } = &message.content else { unreachable!("a file") };
    if !talk.attachments.allowed {
        // Translators: why a file was not sent, after "Not sent:".
        let words = tr("the server does not allow attachments for this account").to_string();
        return Err(Posted::Refused { words, kind: Kind::Forbidden, error: None });
    }
    Ok(Upload {
        client: client.clone(),
        ticket,
        token: token.to_string(),
        user_id: user_id.to_string(),
        folder: talk.attachments.folder.clone(),
        conversation_subfolders: talk.attachments.conversation_subfolders,
        name: name.clone(),
        meta: AttachmentMeta {
            reference_id: message.reference_id.clone(),
            caption: caption.clone().filter(|_| talk.has("media-caption")),
            reply_to: message.reply_to,
            reply_to_token: message.reply_from.clone().filter(|_| message.reply_to.is_some()),
            silent: message.silent,
            message_type: voice.then(|| talk_api::files::VOICE_MESSAGE.to_string()),
            ..Default::default()
        },
    })
}

/// What an upload's result means for its file (the module's rules); a break on the way is the caller's to count.
pub fn after_upload(result: Result<(), AttachFailure>) -> Posted {
    let failure = match result {
        Ok(()) => return Posted::FilePosted,
        Err(failure) => failure,
    };
    let network = matches!(failure.error, talk_api::Error::Network(_));
    if network && failure.error.nothing_sent() {
        return Posted::NotSent(failure.error);
    }
    if network && failure.posting {
        // It may be posted: it waits for its echo.
        return Posted::FilePosted;
    }
    if network {
        return Posted::BrokeOff(failure.error);
    }
    Posted::Refused { words: crate::failure::why(crate::failure::Action::SendFile, &failure.error), kind: Kind::of(&failure.error), error: Some(failure.error) }
}

/// The words for a file that cannot be read on this computer, shown after "Not sent:".
pub fn unreadable() -> String {
    // Translators: why a file was not sent, after "Not sent:".
    tr("the file cannot be read on this computer").to_string()
}

/// The words for a posted file whose echo never came, shown after "Not sent:".
pub fn never_confirmed() -> String {
    // Translators: why a file was not sent, after "Not sent:": the server never said it arrived.
    tr("the server has not confirmed the file").to_string()
}

/// The conversation's recent messages, newest last, to look for unconfirmed messages' echoes in.
pub async fn recent(client: &Client, token: &str) -> talk_api::Result<Vec<Message>> {
    let page = client.history(token, None, ECHO_CHECK_LIMIT).await?;
    Ok(page.messages.into_iter().rev().collect())
}

/// Each emoji's count, and those among them that are `user_id`'s own, from who reacted with what.
pub fn reaction_counts(reactions: &talk_api::reactions::Reactions, user_id: &str) -> (std::collections::BTreeMap<String, u32>, Vec<String>) {
    let counts = reactions.0.iter().map(|(emoji, reactors)| (emoji.clone(), reactors.len() as u32)).filter(|(_, count)| *count > 0).collect();
    let own = reactions
        .0
        .iter()
        .filter(|(_, reactors)| reactors.iter().any(|reactor| reactor.actor_type == "users" && reactor.actor_id == user_id))
        .map(|(emoji, _)| emoji.clone())
        .collect();
    (counts, own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::reactions::{Reactions, Reactor};

    fn reactor(actor_type: &str, actor_id: &str) -> Reactor {
        Reactor { actor_type: actor_type.into(), actor_id: actor_id.into(), actor_display_name: String::new(), timestamp: 0 }
    }

    #[test]
    fn reaction_counts_find_ones_own() {
        let answer = Reactions(std::collections::BTreeMap::from([
            ("👍".to_string(), vec![reactor("users", "alice"), reactor("users", "bob")]),
            ("🎉".to_string(), vec![reactor("guests", "bob")]),
            ("😮".to_string(), vec![]),
        ]));
        let (counts, own) = reaction_counts(&answer, "bob");
        assert_eq!(counts, std::collections::BTreeMap::from([("👍".to_string(), 2), ("🎉".to_string(), 1)]));
        assert_eq!(own, vec!["👍".to_string()], "a guest with the same id is someone else");
    }

    fn talk() -> TalkCapabilities {
        TalkCapabilities {
            version: "21.0.0".into(),
            features: Default::default(),
            chat: talk_api::capabilities::ChatConfig { max_length: 5, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: false, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::json!({}),
        }
    }

    /// A server address where nothing listens: every connection is refused.
    fn refused_server() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        address
    }

    /// A server that reads each request and hangs up without answering: the request reached it, the answer is lost.
    async fn hanging_up_server() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
            }
        });
        address
    }

    fn client(server: &str) -> Client {
        Client::new(server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "alice".into(), app_password: "none".into() })
    }

    fn text(words: &str) -> NewMessage {
        NewMessage::new(OutgoingContent::Text(words.into()), None, None, None)
    }

    #[tokio::test]
    async fn a_refused_connection_waits_a_lost_answer_is_unknown_and_too_long_is_refused() {
        let ticket = IntentTicket::person();
        let offline = send_text(&client(&refused_server()), &talk(), &ticket, "room", &text("hello")).await;
        assert!(matches!(offline, Posted::NotSent(_)), "nothing reached the server: it waits for it");
        let lost = send_text(&client(&hanging_up_server().await), &talk(), &ticket, "room", &text("hello")).await;
        assert!(matches!(lost, Posted::Unknown), "it may be posted: its echo is looked for first");
        let Posted::Refused { words, .. } = send_text(&client(&refused_server()), &talk(), &ticket, "room", &text("too long")).await else { panic!("refused") };
        assert!(words.contains('5'), "{words}");
        let status = |status| talk_api::Error::Status { what: "sending", status, message: None };
        assert!(matches!(after_failure(crate::failure::Action::Send, status(403)), Posted::Refused { kind: Kind::Forbidden, .. }));
        assert!(matches!(after_failure(crate::failure::Action::Send, status(500)), Posted::Unknown), "a server error may have posted it");
        assert!(matches!(after_failure(crate::failure::Action::Send, status(429)), Posted::Unknown));
    }

    #[tokio::test]
    async fn a_file_lost_on_the_way_goes_again_and_one_lost_posting_waits_for_its_echo() {
        let server = hanging_up_server().await;
        let lost = || async { Client::new(&server, "test").unwrap().fetch_own(&Client::new(&server, "test").unwrap().base().join("status.php").unwrap()).await.unwrap_err() };
        assert!(matches!(after_upload(Err(AttachFailure { error: lost().await, posting: false })), Posted::BrokeOff(_)));
        assert!(matches!(after_upload(Err(AttachFailure { error: lost().await, posting: true })), Posted::FilePosted), "it may be posted");
        let too_large = talk_api::Error::Status { what: "uploading", status: 413, message: None };
        assert!(matches!(after_upload(Err(AttachFailure { error: too_large, posting: false })), Posted::Refused { kind: Kind::TooLarge, .. }));
        assert!(matches!(after_upload(Ok(())), Posted::FilePosted));
        let file = NewMessage::new(OutgoingContent::File { name: "a.txt".into(), source: "/a.txt".into(), size: Some(1), caption: None, voice: false }, None, None, None);
        assert!(matches!(upload(&client(&server), &talk(), "alice", IntentTicket::person(), "room", &file), Err(Posted::Refused { .. })), "no attachments allowed");
    }
}
