//! Client Push (`notify_push`) against the lab server, which runs it (`lab/nextcloud-server`, its skill has the
//! loop). Ignored in a normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p talk-api --test push_contract -- --ignored --test-threads=1
//! ```
//!
//! Each test makes a conversation of its own and deletes it. Others' tests on the same server may notify the same
//! users, so an event alone proves little: a test waits for the event and then finds its own notification in the list.

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::chat::SendMessage;
use talk_api::conversations::{ConversationType, NewConversation};
use talk_api::notifications::NotificationsPage;
use talk_api::participants::ParticipantSource;
use talk_api::push::{self, ListenerEvent, PushEndpoints, PushEvent, PushListener};
use talk_api::{Client, Credentials};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (push tests)")
        .unwrap()
        .signed_in(Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) })
}

async fn endpoints(client: &Client) -> PushEndpoints {
    client.capabilities().await.unwrap().push.expect("the lab server has Client Push")
}

/// A group of alice's with bob in it, named for the test.
async fn group_with_bob(alice: &Client, name: &str) -> String {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let conversation = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("{name} {stamp}")) })
        .await
        .unwrap();
    alice.add_participant(&IntentTicket::person(), &conversation.token, &env("NC_BOB_USER"), ParticipantSource::Users).await.unwrap();
    conversation.token
}

/// Whether bob has a notification about this message.
async fn bob_is_notified_of(bob: &Client, message_id: i64) -> bool {
    let NotificationsPage::Changed { notifications, .. } = bob.notifications(None).await.unwrap() else { return false };
    notifications.iter().any(|notification| notification.talk_target().is_some_and(|target| target.message_id == Some(message_id)))
}

#[tokio::test]
#[ignore]
async fn the_capabilities_name_the_push_server() {
    let push = endpoints(&client("alice")).await;
    // The lab names the push server by its own host (the instance's name), and this host reaches it through the
    // tunnel's address (`NC_PUSH_WS_URL`): the scheme, port and path are the same, the host is the server's to choose.
    let tunnel = url::Url::parse(&env("NC_PUSH_WS_URL")).unwrap();
    assert_eq!((push.websocket.scheme(), push.websocket.port_or_known_default(), push.websocket.path()), (tunnel.scheme(), tunnel.port_or_known_default(), tunnel.path()));
    let pre_auth = push.pre_auth.expect("a signed-in account gets the pre-auth endpoint");
    assert!(client("alice").is_own_url(&pre_auth), "{pre_auth} is on the server");
    // Without credentials the capability has the WebSocket and no pre-auth endpoint.
    let anonymous = Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (push tests)").unwrap().capabilities().await.unwrap();
    assert!(anonymous.push.expect("public").pre_auth.is_none());
}

// No test sends a wrong password: Nextcloud's brute-force protection would count it against the tunnel's address,
// which every client on this host shares, and slow every request after it (the lab skill, "Traps").
#[tokio::test]
#[ignore]
async fn a_pre_auth_token_or_the_credentials_authenticate() {
    let bob = client("bob");
    let push = endpoints(&bob).await;
    push::connect(&bob, &push).await.expect("with a pre-authentication token").close().await;
    // The credentials go only to a push server on the server's own host: the lab's tunnel address is that, whatever
    // host the capabilities name.
    let on_the_servers_host = PushEndpoints { websocket: url::Url::parse(&env("NC_PUSH_WS_URL")).unwrap(), pre_auth: None };
    push::connect(&bob, &on_the_servers_host).await.expect("with the login name and app password, on the server's host").close().await;
    if push.websocket.host_str() != on_the_servers_host.websocket.host_str() {
        let elsewhere = PushEndpoints { pre_auth: None, ..push };
        assert!(push::connect(&bob, &elsewhere).await.is_err(), "no credentials to a push server on another host");
    }
}

#[tokio::test]
#[ignore]
async fn a_mention_arrives_as_a_notification_event() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with_bob(&alice, "Push").await;
    let mut listener = PushListener::new(bob.clone(), &bob.capabilities().await.unwrap()).expect("Client Push");
    let first = tokio::time::timeout(Duration::from_secs(15), listener.next()).await.expect("an answer in time");
    assert!(matches!(first, ListenerEvent::Connected), "connected: {first:?}");
    assert!(listener.is_connected());

    let sent = alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: format!("Push @{}", env("NC_BOB_USER")), ..Default::default() }).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut events = Vec::new();
    let mut notified = false;
    while !notified && tokio::time::Instant::now() < deadline {
        let Ok(event) = tokio::time::timeout_at(deadline, listener.next()).await else { break };
        match event {
            ListenerEvent::Event(PushEvent::Notification) => notified = bob_is_notified_of(&bob, sent.id).await,
            ListenerEvent::Lost { error, .. } => panic!("the connection dropped: {error}"),
            other => events.push(format!("{other:?}")),
        }
    }
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
    assert!(notified, "a notification event, and bob's notification of the mention in the list; also heard: {events:?}");
}
