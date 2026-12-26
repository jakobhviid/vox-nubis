//! `vox-core`'s updates against the lab server, which runs Client Push (`lab/nextcloud-server`). Ignored in a normal
//! `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test updates_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::chat::SendMessage;
use talk_api::conversations::{ConversationType, NewConversation};
use talk_api::participants::ParticipantSource;
use talk_api::{Client, Credentials};
use vox_core::store::notifications::Inbox;
use vox_core::updates::{Fetch, Source, Updates};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), &vox_core::product::user_agent("contract tests"))
        .unwrap()
        .signed_in(Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) })
}

#[tokio::test]
#[ignore]
async fn push_connects_and_a_mention_asks_for_the_notifications() {
    let (alice, bob) = (client("alice"), client("bob"));
    let conversation = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Updates {}", vox_core::now_seconds())) })
        .await
        .unwrap();
    alice.add_participant(&IntentTicket::person(), &conversation.token, &env("NC_BOB_USER"), ParticipantSource::Users).await.unwrap();

    let mut updates = Updates::new(bob.clone(), &bob.capabilities().await.unwrap());
    assert!(updates.has_push());
    let first = tokio::time::timeout(Duration::from_secs(15), updates.next()).await.expect("connected in time");
    assert_eq!(first, Fetch::BOTH, "connecting fetches both");
    assert_eq!(updates.source(), Source::Push);
    let mut inbox = Inbox::default();
    inbox.apply(bob.notifications(None).await.unwrap(), None);

    let sent = alice
        .send_message(&IntentTicket::person(), &conversation.token, &SendMessage { message: format!("Updates @{}", env("NC_BOB_USER")), ..Default::default() })
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut found = false;
    while !found {
        let Ok(fetch) = tokio::time::timeout_at(deadline, updates.next()).await else { break };
        if fetch.notifications {
            assert!(fetch.conversations, "a notification refreshes the conversation list too");
            let changes = inbox.apply(bob.notifications(inbox.etag()).await.unwrap(), None);
            found = changes.added.iter().any(|id| inbox.get(*id).and_then(|notification| notification.talk_target()).is_some_and(|target| target.message_id == Some(sent.id)));
        }
    }
    alice.delete_conversation(&IntentTicket::person(), &conversation.token).await.unwrap();
    assert!(found, "the mention asked for the notifications, and the list with the ETag brought it");
    assert_eq!(updates.source(), Source::Push, "still on Client Push, not polling");
}
