//! Choosing people and starting conversations with them (`vox_core::people`) against the lab server
//! (`lab/nextcloud-server`). Ignored in a normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test people_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use talk_api::conversations::{ConversationType, Listable, ParticipantType};
use talk_api::participants::ParticipantSource;
use talk_api::{Client, Credentials};
use vox_core::people::{self, Picker, Plan};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), &vox_core::product::user_agent("contract tests"))
        .unwrap()
        .signed_in(Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) })
}

const SOURCES: [ParticipantSource; 4] = [ParticipantSource::Users, ParticipantSource::Groups, ParticipantSource::Emails, ParticipantSource::Teams];

/// Searches as the picker does, and chooses the result with this source and id.
async fn choose(picker: &mut Picker, alice: &Client, term: &str, source: ParticipantSource, id: &str) {
    let search = picker.search(term);
    let found = alice.people_search(&search.term, "new", &SOURCES, 20).await.unwrap();
    assert!(picker.answer(search.number, found));
    let index = picker.results().iter().position(|person| person.source == source && person.id == id).unwrap_or_else(|| panic!("{id} is offered for {term:?}"));
    picker.pick(index).unwrap();
}

#[tokio::test]
#[ignore]
async fn one_user_chosen_is_the_existing_one_to_one() {
    let alice = client("alice");
    let mut picker = Picker::new();
    choose(&mut picker, &alice, "bo", ParticipantSource::Users, &env("NC_BOB_USER")).await;
    let plan = picker.plan().unwrap();
    assert_eq!(plan, Plan::OneToOne { user_id: env("NC_BOB_USER") });
    let started = people::start(&alice, &plan, "").await.unwrap();
    assert_eq!(started.conversation.token, env("NC_ROOM_ONE_TO_ONE"), "Talk answers the one that exists");
    assert_eq!(started.conversation.kind, ConversationType::OneToOne);
}

#[tokio::test]
#[ignore]
async fn several_chosen_make_a_group_with_them_all() {
    let alice = client("alice");
    let mut picker = Picker::new();
    choose(&mut picker, &alice, "", ParticipantSource::Users, &env("NC_BOB_USER")).await;
    choose(&mut picker, &alice, "car", ParticipantSource::Users, &env("NC_CAROL_USER")).await;
    choose(&mut picker, &alice, "picked.guest@example.org", ParticipantSource::Emails, "picked.guest@example.org").await;
    let Some(Plan::Group { members }) = picker.plan() else { panic!("three make a group") };
    let suggested = people::group_name(&members);
    assert_eq!(suggested, "Bob, Carol, picked.guest@example.org");

    let started = people::start(&alice, &Plan::Group { members }, "").await.unwrap();
    assert!(started.not_added.is_empty(), "{:?}", started.not_added);
    let conversation = started.conversation;
    assert_eq!((conversation.kind, conversation.display_name.as_str()), (ConversationType::Group, suggested.as_str()));
    let participants = alice.participants(&conversation.token, false).await.unwrap();
    let has = |actor_type: &str, id: &str| participants.iter().any(|participant| participant.actor_type == actor_type && (participant.actor_id == id || participant.invited_actor_id.as_deref() == Some(id)));
    assert!(has("users", &env("NC_BOB_USER")) && has("users", &env("NC_CAROL_USER")) && has("emails", "picked.guest@example.org"));
    assert!(client("bob").conversation(&conversation.token).await.is_ok(), "bob sees it");
    alice.delete_conversation(&IntentTicket::person(), &conversation.token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_group_without_people_and_an_open_conversation_joined() {
    let (alice, carol) = (client("alice"), client("carol"));
    let name = format!("Open to all {}", std::process::id());
    let started = people::start(&alice, &Plan::Group { members: Vec::new() }, &name).await.unwrap();
    let token = started.conversation.token.clone();
    assert_eq!(started.conversation.display_name, name);
    alice.set_listable(&IntentTicket::person(), &token, Listable::Users).await.unwrap();

    let open = carol.open_conversations(&name).await.unwrap();
    assert!(open.iter().any(|conversation| conversation.token == token), "carol may join it");
    let joined = people::join_open(&carol, &token).await.unwrap();
    assert_eq!(joined.participant_type, ParticipantType::User);
    let list = carol.conversations(None).await.unwrap();
    assert!(list.conversations.iter().any(|conversation| conversation.token == token), "joined for good, after the session is left");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}
