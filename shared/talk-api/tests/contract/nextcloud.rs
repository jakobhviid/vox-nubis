//! Nextcloud beside Talk: notifications, statuses, chunked and streamed files, and a file's conversation.

use talk_api::IntentTicket;
use super::management::group_with;
use super::{client, env, reference};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use talk_api::chat::SendMessage;
use talk_api::files::{AttachTarget, AttachmentMeta, Transfer, UploadOptions, DEFAULT_CHUNK_SIZE};
use talk_api::notifications::NotificationsPage;
use talk_api::user_status::StatusType;

/// Bytes that are not all alike, so a chunk out of place shows.
fn patterned(size: usize) -> Vec<u8> {
    (0..size).map(|index| (index % 251) as u8 ^ (index / 65_536) as u8).collect()
}

#[tokio::test]
#[ignore]
async fn a_mention_notifies_and_is_dismissed() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Notifications", &["bob"]).await;
    let sent = alice
        .send_message(&IntentTicket::person(), &token, &SendMessage { message: format!("Look @{}", env("NC_BOB_USER")), ..Default::default() })
        .await
        .unwrap();
    let mut found = None;
    let mut etag = None;
    for _ in 0..10 {
        if let NotificationsPage::Changed { notifications, etag: tag } = bob.notifications(None).await.unwrap() {
            etag = tag;
            found = notifications.into_iter().find(|notification| notification.talk_target().is_some_and(|target| target.message_id == Some(sent.id)));
        }
        if found.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let notification = found.expect("bob is notified of the mention");
    assert_eq!((notification.app.as_str(), notification.object_type.as_str()), ("spreed", "chat"));
    assert_eq!(notification.talk_target().unwrap().token, token);
    assert!(notification.timestamp().is_some());
    assert_eq!(bob.notification(notification.notification_id).await.unwrap().notification_id, notification.notification_id);

    assert!(etag.is_some(), "the list has an ETag");
    // Others' notifications may still be arriving (bob was just added): a list is unchanged once it settles.
    let mut unchanged = false;
    let mut etag = String::new();
    for _ in 0..10 {
        if let NotificationsPage::Changed { etag: Some(tag), .. } = bob.notifications(None).await.unwrap() {
            etag = tag;
        }
        if matches!(bob.notifications(Some(&etag)).await.unwrap(), NotificationsPage::Unchanged) {
            unchanged = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(unchanged, "unchanged with its ETag");
    assert_eq!(bob.existing_notifications(&[notification.notification_id]).await.unwrap(), vec![notification.notification_id]);
    bob.delete_notification(&IntentTicket::person(), notification.notification_id).await.unwrap();
    assert!(bob.existing_notifications(&[notification.notification_id]).await.unwrap().is_empty());
    bob.delete_notification(&IntentTicket::person(), notification.notification_id).await.unwrap();
    assert!(matches!(bob.notifications(Some(&etag)).await.unwrap(), NotificationsPage::Changed { .. }));
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn all_notifications_are_dismissed() {
    let (alice, carol) = (client("alice"), client("carol"));
    let token = group_with(&alice, "Dismiss all", &["carol"]).await;
    alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: format!("Hey @{}", env("NC_CAROL_USER")), ..Default::default() }).await.unwrap();
    carol.delete_all_notifications(&IntentTicket::person()).await.unwrap();
    let NotificationsPage::Changed { notifications, .. } = carol.notifications(None).await.unwrap() else { panic!("a list") };
    assert!(notifications.is_empty(), "{notifications:?}");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn statuses_are_set_and_seen() {
    let (bob, carol) = (client("bob"), client("carol"));
    let dnd = carol.set_status(&IntentTicket::person(), StatusType::Dnd).await.unwrap();
    assert!(dnd.status == StatusType::Dnd && dnd.status_is_user_defined);
    let clear_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 3600;
    let custom = carol.set_custom_status_message(&IntentTicket::person(), Some("🧪"), "Contract testing", Some(clear_at)).await.unwrap();
    assert_eq!((custom.message.as_deref(), custom.clear_at), (Some("Contract testing"), Some(clear_at)));
    let seen = bob.user_status(&env("NC_CAROL_USER")).await.unwrap().expect("carol shows a status");
    assert_eq!((seen.status, seen.message.as_deref()), (StatusType::Dnd, Some("Contract testing")));
    assert!(bob.user_statuses(100, 0).await.unwrap().iter().any(|status| status.user_id == env("NC_CAROL_USER")));

    // Do not disturb set by hand wins over the heartbeat, which answers nothing.
    assert!(carol.status_heartbeat(&IntentTicket::person(), false).await.unwrap().is_none());
    assert_eq!(carol.own_status().await.unwrap().unwrap().status, StatusType::Dnd);

    let predefined = carol.predefined_statuses().await.unwrap();
    let meeting = predefined.iter().find(|status| status.id == "meeting").expect("the meeting status");
    let set = carol.set_predefined_status_message(&IntentTicket::person(), &meeting.id, None).await.unwrap();
    assert!(set.message_is_predefined && set.message_id.as_deref() == Some("meeting"));
    assert!(set.message.is_none(), "setting answers without the text: {set:?}");
    let own = carol.own_status().await.unwrap().expect("carol has a status");
    assert_eq!(own.message.as_deref(), Some(meeting.message.as_str()), "reading fills it in");

    carol.clear_status_message(&IntentTicket::person()).await.unwrap();
    assert!(carol.own_status().await.unwrap().unwrap().message.is_none());
    let online = carol.set_status(&IntentTicket::person(), StatusType::Online).await.unwrap();
    assert_eq!(online.status, StatusType::Online);
    assert!(carol.status_heartbeat(&IntentTicket::person(), true).await.unwrap().is_some(), "online answers the status");
    carol.set_status(&IntentTicket::person(), StatusType::Online).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_large_file_goes_up_in_chunks_and_comes_down_streamed() {
    let alice = client("alice");
    let alice_id = alice.user().await.unwrap().id;
    let contents = patterned(DEFAULT_CHUNK_SIZE as usize * 2 + 12_345);
    let path = format!("Talk/contract chunked {}.bin", reference());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&sent);
    alice
        .upload_file(&IntentTicket::person(), &alice_id, &path, std::io::Cursor::new(contents.clone()), contents.len() as u64, UploadOptions::default(), move |transfer: Transfer| {
            record.lock().unwrap().push(transfer.done)
        })
        .await
        .unwrap();
    let steps = sent.lock().unwrap().clone();
    assert_eq!(steps, vec![0, DEFAULT_CHUNK_SIZE, DEFAULT_CHUNK_SIZE * 2, contents.len() as u64], "one step a chunk");

    // Not over an existing file, unless asked.
    let again = alice.upload_file(&IntentTicket::person(), &alice_id, &path, std::io::Cursor::new(contents.clone()), contents.len() as u64, UploadOptions::default(), |_| {}).await;
    assert_eq!(again.unwrap_err().status(), Some(412));
    // A stream shorter than said fails on this side.
    let short = alice.upload_file(&IntentTicket::person(), &alice_id, &format!("{path}.short"), std::io::Cursor::new(vec![1u8; 10]), 20, UploadOptions::default(), |_| {}).await;
    assert!(matches!(short, Err(talk_api::Error::Local { .. })));

    let mut downloaded = Vec::new();
    let mut last = None;
    let written = alice.download_to(&alice_id, &path, &mut downloaded, |transfer| last = Some(transfer)).await.unwrap();
    assert_eq!(written, contents.len() as u64);
    assert!(downloaded == contents, "the same bytes come back");
    assert_eq!(last, Some(Transfer { done: written, total: Some(written) }));
}

#[tokio::test]
#[ignore]
async fn a_large_attachment_takes_both_paths() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Large files", &["bob"]).await;
    let talk = alice.capabilities().await.unwrap().talk.unwrap();
    let alice_id = alice.user().await.unwrap().id;
    let bob_id = bob.user().await.unwrap().id;
    let contents = patterned(DEFAULT_CHUNK_SIZE as usize + 4_321);
    let name = format!("contract large {}.bin", std::process::id());
    let mut names = Vec::new();
    for subfolders in [true, false, false] {
        let target = AttachTarget { token: &token, user_id: &alice_id, folder: &talk.attachments.folder, conversation_subfolders: subfolders };
        let meta = AttachmentMeta { reference_id: reference(), ..Default::default() };
        let attached = alice
            .attach_stream(&IntentTicket::person(), &target, &name, std::io::Cursor::new(contents.clone()), contents.len() as u64, &meta, |_| {})
            .await
            .unwrap();
        names.push(attached.name);
    }
    assert_ne!(names[1], names[2], "the classic path numbers a taken name, chunked too: {names:?}");
    let mut files = Vec::new();
    for _ in 0..10 {
        files = bob.history(&token, None, 10).await.unwrap().messages.iter().flat_map(|message| message.files()).collect();
        if files.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(files.len(), 3);
    for file in files {
        let mut downloaded = Vec::new();
        bob.download_to(&bob_id, &file.path, &mut downloaded, |_| {}).await.unwrap();
        assert!(downloaded == contents, "{} comes back whole", file.name);
    }
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_shared_file_has_a_conversation() {
    let (alice, bob) = (client("alice"), client("bob"));
    let alice_id = alice.user().await.unwrap().id;
    let path = format!("contract shared {}.txt", reference());
    alice.put_file(&IntentTicket::person(), &alice_id, &path, b"talk about me\n".to_vec(), false).await.unwrap();
    // Share it with bob through the sharing API (share type 0, a user).
    let http = reqwest::Client::new();
    let answer: serde_json::Value = http
        .post(format!("{}/ocs/v2.php/apps/files_sharing/api/v1/shares", env("NEXTCLOUD_URL")))
        .basic_auth(env("NC_ALICE_USER"), Some(env("NC_ALICE_APP_PASSWORD")))
        .header("OCS-APIRequest", "true")
        .header("Accept", "application/json")
        .json(&serde_json::json!({ "path": format!("/{path}"), "shareType": 0, "shareWith": env("NC_BOB_USER") }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let file_id = answer["ocs"]["data"]["file_source"].to_string();
    let token = alice.conversation_for_file(&file_id).await.unwrap();
    assert_eq!(bob.conversation_for_file(&file_id).await.unwrap(), token, "one conversation per file");
    // Before joining it, bob sees it as a public conversation he is a guest of, without its name or object.
    let conversation = bob.conversation(&token).await.unwrap();
    assert_eq!(conversation.participant_type, talk_api::conversations::ParticipantType::Guest);
    assert_eq!(client("carol").conversation_for_file(&file_id).await.unwrap_err().status(), Some(404), "carol cannot see the file");
}

#[tokio::test]
#[ignore]
async fn a_login_flow_polls_not_yet_until_the_person_signs_in() {
    let anonymous = talk_api::Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (contract tests)").unwrap();
    let flow = anonymous.login_flow_start().await.unwrap();
    assert!(flow.login.contains("/login/v2/flow/"), "{}", flow.login);
    assert!(anonymous.login_flow_poll(&flow.poll).await.unwrap().is_none());
}

#[tokio::test]
#[ignore]
async fn a_file_received_is_passed_on_to_another_conversation() {
    let (alice, bob) = (client("alice"), client("bob"));
    let from = group_with(&alice, "Passed from", &["bob"]).await;
    let to = group_with(&alice, "Passed to", &["carol"]).await;
    // Bob shares a file with the first conversation; it arrives in Alice's files.
    let name = format!("passed-{}.txt", reference());
    let target = AttachTarget { user_id: &env("NC_BOB_USER"), token: &from, folder: "Talk", conversation_subfolders: false };
    bob.attach_file(&IntentTicket::person(), &target, &name, b"passed on".to_vec(), &AttachmentMeta { reference_id: reference(), ..Default::default() }).await.unwrap();
    let mut path = None;
    for _ in 0..10 {
        let page = alice.history(&from, None, 20).await.unwrap();
        path = page.messages.iter().flat_map(|message| message.files()).find(|file| file.name == name).map(|file| file.path);
        if path.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let path = path.expect("the file arrived");
    alice.share_existing_file(&IntentTicket::person(), &to, &path, &AttachmentMeta { reference_id: reference(), ..Default::default() }).await.unwrap();
    let page = alice.history(&to, None, 20).await.unwrap();
    assert!(page.messages.iter().flat_map(|message| message.files()).any(|file| file.name == name), "shared into the other conversation");
    alice.delete_conversation(&IntentTicket::person(), &from).await.unwrap();
    alice.delete_conversation(&IntentTicket::person(), &to).await.unwrap();
}
