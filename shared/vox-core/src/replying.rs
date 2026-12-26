//! A reply typed in a notification (the Mac's Reply; docs/mac-design.md, "Notifications"), sent without opening the
//! conversation. It goes through the conversation's outbox, the one its timeline restores as it opens, so it is never
//! lost (PRINCIPLES.md, 1): kept there before it leaves, sent after what already waits there, in order, and taken out
//! once the server has it. What cannot go now stays there, and goes when the conversation next opens.
//!
//! A conversation open in a window has its own outbox, held by its driver ([`crate::conversation`]); a reply to it
//! goes there instead (the bridge's `Account::reply`), as two writers of one outbox file would lose one's message.

use crate::driver::Session;
use crate::files::AccountFiles;
use crate::session::{ChatSession, SendOutcome};

/// What became of a reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replied {
    /// The server has it.
    Sent { message_id: i64 },
    /// It could not go now (the connection, or a message before it that is unconfirmed or a file): it waits in the
    /// outbox, and goes when the conversation next opens.
    Waiting,
    /// The server refused it (`failure::why`'s words, shown after "Not sent:"); it stays in the outbox, marked failed,
    /// as a refusal in the timeline does.
    Failed { reason: String },
}

/// Sends `text` to the conversation `token` through its outbox, after what waits there already.
pub async fn reply(session: &Session, files: &AccountFiles, token: &str, text: &str) -> Replied {
    let account = session.account.key();
    let mut chat = ChatSession::new(session.client.clone(), session.talk(), session.capabilities.reference_api, &session.account.user_id, token);
    chat.timeline_mut().restore_outbox(files.outbox(&account, token));
    let reference = chat.queue_text(text, None, false);
    let keep = |chat: &ChatSession| {
        let _ = files.save_outbox(&account, token, chat.timeline().outbox());
    };
    keep(&chat);
    loop {
        let outcome = chat.send_next().await;
        keep(&chat);
        match outcome {
            Ok(SendOutcome::Sent { reference_id, message_id }) if reference_id == reference => return Replied::Sent { message_id },
            Ok(SendOutcome::Failed { reference_id, reason }) if reference_id == reference => return Replied::Failed { reason },
            // One before it went, or was refused and stays marked: the next.
            Ok(SendOutcome::Sent { .. } | SendOutcome::Failed { .. }) => continue,
            Ok(SendOutcome::Idle | SendOutcome::Unconfirmed { .. } | SendOutcome::Waiting { .. } | SendOutcome::NeedsFile { .. }) => return Replied::Waiting,
            Err(_) => return Replied::Waiting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Paths;
    use talk_api::capabilities::{Capabilities, ServerVersion, TalkCapabilities};
    use talk_api::Client;

    fn session(server: &str) -> Session {
        let client = Client::new(server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "alice".into(), app_password: "none".into() });
        let talk = TalkCapabilities {
            version: "25.0.10".into(),
            features: Default::default(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::Value::Null,
        };
        let capabilities = Capabilities { server: ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() }, talk: Some(talk), reference_api: false, push: None, user_status: None, notifications: false };
        let account = crate::account::Account { server: server.into(), login_name: "alice".into(), user_id: "alice".into(), ..Default::default() };
        Session { account, client, capabilities, network: Default::default() }
    }

    fn files(name: &str) -> (std::path::PathBuf, AccountFiles) {
        let root = std::env::temp_dir().join(format!("vox-replying-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        (root.clone(), AccountFiles::new(Paths::under(&root)))
    }

    /// A server that answers every request with `status` and `body`, an OCS answer, a message's `referenceId` the
    /// request's, as Talk echoes it.
    async fn server(status: u16, body: serde_json::Value) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let reference: String = request.split_once("referenceId").map_or("", |(_, rest)| rest).chars().skip_while(|letter| !letter.is_ascii_alphanumeric()).take_while(char::is_ascii_alphanumeric).collect();
                let mut data = body.clone();
                if let Some(message) = data.as_object_mut().filter(|message| message.contains_key("referenceId")) {
                    message.insert("referenceId".into(), reference.into());
                }
                let body = serde_json::json!({"ocs": {"meta": {"status": "ok", "statuscode": status, "message": "OK"}, "data": data}}).to_string();
                let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        address
    }

    #[tokio::test]
    async fn a_reply_the_server_takes_leaves_the_outbox_empty() {
        let message = serde_json::json!({
            "id": 42, "token": "room", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice", "timestamp": 1,
            "messageType": "comment", "message": "On my way", "systemMessage": "", "referenceId": ""
        });
        let session = session(&server(201, message).await);
        let (root, files) = files("sent");
        assert_eq!(reply(&session, &files, "room", "On my way").await, Replied::Sent { message_id: 42 });
        assert!(files.outbox(&session.account.key(), "room").is_empty(), "taken out once the server has it");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_reply_that_cannot_go_waits_in_the_outbox_after_what_was_there() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let refused = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let session = session(&refused);
        let (root, files) = files("waiting");
        let account = session.account.key();
        assert_eq!(reply(&session, &files, "room", "first").await, Replied::Waiting);
        assert_eq!(reply(&session, &files, "room", "second").await, Replied::Waiting);
        let kept: Vec<_> = files.outbox(&account, "room").into_iter().map(|outgoing| outgoing.content).collect();
        use crate::timeline::OutgoingContent::Text;
        assert_eq!(kept, [Text("first".into()), Text("second".into())], "kept in order, for the timeline to send");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn an_intent_is_on_disk_before_it_is_sent() {
        use crate::store::disk::{Disk, Table};
        use std::sync::{Arc, Mutex};
        let root = std::env::temp_dir().join(format!("vox-replying-disk-{}", crate::new_reference_id()));
        let disk = Arc::new(crate::store::MemoryDisk::default());
        let files = AccountFiles::with_disk(Paths::under(&root), disk.clone());
        // The server notes, as each message arrives, whether the account's database held it already.
        let held_first: Arc<Mutex<Vec<bool>>> = Arc::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let key = format!("alice@{}", listener.local_addr().unwrap());
        let (noting, kept, looked_under) = (held_first.clone(), disk.clone(), key.clone());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).to_string();
                let reference: String = request.split_once("referenceId").map_or("", |(_, rest)| rest).chars().skip_while(|letter| !letter.is_ascii_alphanumeric()).take_while(char::is_ascii_alphanumeric).collect();
                let account = crate::store::AccountKey::from_kept(looked_under.clone());
                let rows = kept.rows_of(&account, Table::Intents, "room").unwrap_or_default();
                noting.lock().unwrap().push(!reference.is_empty() && rows.iter().any(|row| row.row.contains(&reference)));
                let message = serde_json::json!({
                    "id": 42, "token": "room", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice", "timestamp": 1,
                    "messageType": "comment", "message": "On my way", "systemMessage": "", "referenceId": reference
                });
                let body = serde_json::json!({"ocs": {"meta": {"status": "ok", "statuscode": 201, "message": "OK"}, "data": message}}).to_string();
                let answer = format!("HTTP/1.1 201 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        let session = session(&address);
        let mut account = session.account.clone();
        account.server = address.clone();
        files.save_account(&account).unwrap();
        assert_eq!(account.key(), key, "the key the server looks under");
        assert_eq!(reply(&session, &files, "room", "On my way").await, Replied::Sent { message_id: 42 });
        assert!(files.uses_database(&account.key()));
        assert_eq!(*held_first.lock().unwrap(), [true], "in the database before the request left");
        assert!(files.outbox(&account.key(), "room").is_empty(), "and out of it once the server has it");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_refused_reply_says_why_and_stays_marked() {
        let session = session(&server(403, serde_json::json!([])).await);
        let (root, files) = files("refused");
        let Replied::Failed { reason } = reply(&session, &files, "room", "hello").await else { panic!("refused") };
        assert!(!reason.is_empty());
        let kept = files.outbox(&session.account.key(), "room");
        assert!(matches!(kept[0].state, crate::timeline::OutgoingState::Failed { .. }));
        let _ = std::fs::remove_dir_all(root);
    }
}
