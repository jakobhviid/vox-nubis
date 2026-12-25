//! Breakout rooms through the core's model, in a conversation made for it: who is where, a draft applied, and the
//! moves a participant's call makes when the rooms open and close, read off the conversation list as a client on
//! the internal signaling does: a full list, then incremental ones, as the app refreshes it.

use talk_api::IntentTicket;
use super::extras::{client, group_with};
use super::env;
use talk_api::breakout::{AttendeeMap, BreakoutRoomMode};
use talk_api::Client;
use std::time::Duration;
use vox_core::breakout::{BreakoutRooms, Follower, Move, Place};
use vox_core::conversations::ConversationList;

/// The list refreshed as the app does it (incrementally after the first), then a second's pause, so what happens next
/// is newer than the next list's `modifiedSince`.
async fn refresh(client: &Client, list: &mut ConversationList) {
    let now = vox_core::now_seconds();
    let since = list.next_since(now);
    list.apply(client.conversations(since).await.unwrap(), since, now);
    tokio::time::sleep(Duration::from_millis(1100)).await;
}

async fn model(moderator: &Client, parent: &str) -> BreakoutRooms {
    let conversation = moderator.conversation(parent).await.unwrap();
    let rooms = moderator.breakout_rooms(parent).await.unwrap();
    let participants = moderator.breakout_room_participants(parent).await.unwrap();
    BreakoutRooms::new(&conversation, &rooms, &participants)
}

#[tokio::test]
#[ignore]
async fn the_model_follows_the_server_and_calls_follow_the_rooms() {
    let (alice, bob) = (client("alice"), client("bob"));
    let parent = group_with(&alice, "Session breakout", &["bob", "carol"]).await;
    alice.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Manual, 2, &AttendeeMap::new()).await.unwrap();

    let rooms = model(&alice, &parent).await;
    assert_eq!(rooms.rooms.len(), 2);
    assert_eq!(rooms.unplaced().len(), 2, "manual mode with an empty map places nobody");
    let bob_id = rooms.people.iter().find(|person| person.actor_id == env("NC_BOB_USER")).unwrap().attendee_id;
    let carol_id = rooms.people.iter().find(|person| person.actor_id == env("NC_CAROL_USER")).unwrap().attendee_id;
    let mut draft = rooms.draft();
    draft.assign(bob_id, Some(1));
    draft.assign(carol_id, Some(0));
    let changes = rooms.changes(&draft);
    alice.apply_breakout_assignments(&IntentTicket::person(), &parent, &changes.assignments).await.unwrap();
    let rooms = model(&alice, &parent).await;
    assert_eq!(rooms.draft(), draft, "the server has what the draft said");
    let bobs_room = rooms.rooms[1].token.clone();

    // Taking carol out again needs a removal, which the changes name.
    let mut fewer = rooms.draft();
    fewer.assign(carol_id, None);
    let changes = rooms.changes(&fewer);
    assert!(changes.assignments.is_empty());
    for (room, attendee_id) in &changes.removals {
        alice.remove_attendee(&IntentTicket::person(), room, *attendee_id).await.unwrap();
    }
    assert_eq!(model(&alice, &parent).await.draft(), fewer);

    // Bob's call in the parent, as his list sees the rooms open and close. The incremental lists bring his room (its
    // lobby goes and comes back) but not the parent.
    let mut follower = Follower::default();
    let mut list = ConversationList::default();
    let calls = vec![parent.clone()];
    refresh(&bob, &mut list).await;
    assert!(follower.observe(list.all(), &calls).is_empty());
    alice.start_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    refresh(&bob, &mut list).await;
    assert_eq!(follower.observe(list.all(), &calls), vec![Move { from: parent.clone(), to: bobs_room.clone() }]);
    let room = list.get(&bobs_room).unwrap().clone();
    assert_eq!(vox_core::breakout::place(&room, list.all()), Place::InRoom { parent: parent.clone(), moderator: false, asking_for_help: false });
    let main = list.get(&parent).unwrap().clone();
    assert_eq!(vox_core::breakout::place(&main, list.all()), Place::ParentOpen { own_room: Some(bobs_room.clone()), free: false });

    let in_room = vec![bobs_room.clone()];
    alice.stop_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    refresh(&bob, &mut list).await;
    assert_eq!(follower.observe(list.all(), &in_room), vec![Move { from: bobs_room, to: parent.clone() }]);

    alice.remove_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    let _ = alice.delete_conversation(&IntentTicket::person(), &parent).await;
}
