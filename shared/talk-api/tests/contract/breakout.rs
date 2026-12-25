//! Breakout rooms, each test with a group conversation of its own: configured, started, used and stopped, and
//! picked freely.

use talk_api::IntentTicket;
use super::management::group_with;
use super::{client, env};
use talk_api::breakout::{AttendeeMap, BreakoutRoomMode, BreakoutRoomStatus};
use talk_api::conversations::Conversation;
use talk_api::participants::Participant;
use talk_api::Client;

fn attendee(list: &[Participant], user: &str, room: &str) -> Option<i64> {
    list.iter().find(|participant| participant.actor_id == env(&format!("NC_{}_USER", user.to_uppercase())) && participant.room_token == room).map(|participant| participant.attendee_id)
}

fn rooms_of(answer: &[Conversation], parent: &str) -> Vec<Conversation> {
    let mut rooms: Vec<Conversation> = answer.iter().filter(|conversation| conversation.breakout_parent() == Some(parent)).cloned().collect();
    rooms.sort_by_key(|room| room.id);
    rooms
}

async fn status_of(client: &Client, token: &str) -> BreakoutRoomStatus {
    client.conversation(token).await.unwrap().breakout_room_status
}

#[tokio::test]
#[ignore]
async fn breakout_rooms_are_configured_started_used_and_stopped() {
    let (alice, bob, carol) = (client("alice"), client("bob"), client("carol"));
    assert!(alice.capabilities().await.unwrap().talk.unwrap().breakout_rooms(), "the lab has breakout rooms on");
    let parent = group_with(&alice, "Breakout", &["bob", "carol"]).await;
    let everyone = alice.participants(&parent, false).await.unwrap();
    let (bob_id, carol_id) = (attendee(&everyone, "bob", &parent).unwrap(), attendee(&everyone, "carol", &parent).unwrap());

    // Bob to the second room, carol to the first: the map counts rooms in the order they were made.
    let map: AttendeeMap = [(bob_id, 1), (carol_id, 0)].into_iter().collect();
    let answer = alice.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Manual, 2, &map).await.unwrap();
    let rooms = rooms_of(&answer, &parent);
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[0].display_name, "Room 1");
    assert!(rooms.iter().all(|room| room.lobby_on() && room.breakout_room_mode == BreakoutRoomMode::NotConfigured));
    let configured = answer.iter().find(|conversation| conversation.token == parent).expect("the parent comes along");
    assert_eq!((configured.breakout_room_mode, configured.breakout_room_status), (BreakoutRoomMode::Manual, BreakoutRoomStatus::Stopped));
    // Configuring twice is refused.
    let again = alice.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Automatic, 2, &AttendeeMap::new()).await.unwrap_err();
    assert_eq!(again.status(), Some(400));

    let placed = alice.breakout_room_participants(&parent).await.unwrap();
    assert!(attendee(&placed, "bob", &rooms[1].token).is_some() && attendee(&placed, "carol", &rooms[0].token).is_some());
    assert!(attendee(&placed, "alice", &rooms[0].token).is_some() && attendee(&placed, "alice", &rooms[1].token).is_some(), "moderators are in every room");
    assert_eq!(alice.breakout_rooms(&parent).await.unwrap().len(), 2);
    // Participants see nothing until they start, but bob's room is in his list already.
    assert_eq!(bob.breakout_rooms(&parent).await.unwrap_err().status(), Some(400));
    let bobs_list = bob.conversations(None).await.unwrap().conversations;
    let bobs_rooms: Vec<&Conversation> = bobs_list.iter().filter(|conversation| conversation.breakout_parent() == Some(parent.as_str())).collect();
    assert_eq!(bobs_rooms.len(), 1);
    assert_eq!(bobs_rooms[0].token, rooms[1].token);
    assert_eq!(bob.start_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap_err().status(), Some(403), "only moderators start");

    let started = alice.start_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    assert!(started.iter().find(|conversation| conversation.token == parent).unwrap().breakout_rooms_started());
    assert!(rooms_of(&started, &parent).iter().all(|room| !room.lobby_on()), "open rooms have no lobby");
    let visible = bob.breakout_rooms(&parent).await.unwrap();
    assert_eq!(visible.iter().map(|room| room.token.clone()).collect::<Vec<_>>(), vec![rooms[1].token.clone()], "a participant sees their own room");
    assert_eq!(bob.switch_breakout_room(&IntentTicket::person(), &parent, &rooms[0].token).await.unwrap_err().status(), Some(400), "manual mode allows no picking");

    // Asking for help, seen by the moderator, who dismisses it.
    assert_eq!(bob.request_assistance(&IntentTicket::person(), &parent).await.unwrap_err().status(), Some(400), "only in a breakout room");
    let asked = bob.request_assistance(&IntentTicket::person(), &rooms[1].token).await.unwrap();
    assert!(asked.assistance_requested());
    assert_eq!(asked.breakout_parent(), Some(parent.as_str()));
    assert_eq!(status_of(&alice, &rooms[1].token).await, BreakoutRoomStatus::AssistanceRequested);
    assert!(!alice.reset_assistance(&IntentTicket::person(), &rooms[1].token).await.unwrap().assistance_requested());

    // A broadcast reaches every room, in the moderator's name.
    let text = format!("Five minutes left {}", super::reference());
    alice.broadcast_to_breakout_rooms(&IntentTicket::person(), &parent, &text).await.unwrap();
    for (reader, room) in [(&bob, &rooms[1].token), (&carol, &rooms[0].token)] {
        let history = reader.history(room, None, 10).await.unwrap().messages;
        assert!(history.iter().any(|message| message.message == text && message.actor_id == env("NC_ALICE_USER")), "the broadcast is in {room}");
    }
    assert_eq!(bob.broadcast_to_breakout_rooms(&IntentTicket::person(), &parent, "no").await.unwrap_err().status(), Some(403));

    // Moving while started: bob to the first room, carol out of hers (a map cannot do that, removing her can).
    alice.apply_breakout_assignments(&IntentTicket::person(), &parent, &[(bob_id, 0)].into_iter().collect()).await.unwrap();
    let carol_in_room = attendee(&alice.breakout_room_participants(&parent).await.unwrap(), "carol", &rooms[0].token).unwrap();
    alice.remove_attendee(&IntentTicket::person(), &rooms[0].token, carol_in_room).await.unwrap();
    let placed = alice.breakout_room_participants(&parent).await.unwrap();
    assert!(attendee(&placed, "bob", &rooms[0].token).is_some() && attendee(&placed, "bob", &rooms[1].token).is_none());
    assert!(attendee(&placed, "carol", &rooms[0].token).is_none() && attendee(&placed, "carol", &parent).is_some(), "out of the room, still in the parent");
    let alice_id = attendee(&everyone, "alice", &parent).unwrap();
    let refused = alice.apply_breakout_assignments(&IntentTicket::person(), &parent, &[(alice_id, 1)].into_iter().collect()).await.unwrap_err();
    assert_eq!(refused.status(), Some(400), "moderators cannot be placed");
    let refused = alice.apply_breakout_assignments(&IntentTicket::person(), &parent, &[(bob_id, 2)].into_iter().collect()).await.unwrap_err();
    assert_eq!(refused.status(), Some(400), "there is no third room");

    let stopped = alice.stop_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    assert_eq!(stopped.iter().find(|conversation| conversation.token == parent).unwrap().breakout_room_status, BreakoutRoomStatus::Stopped);
    assert!(rooms_of(&stopped, &parent).iter().all(|room| room.lobby_on()), "closed rooms have their lobby back");

    let removed = alice.remove_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    assert!(!removed.has_breakout_rooms());
    assert_eq!(alice.conversation(&rooms[0].token).await.unwrap_err().status(), Some(404), "the rooms are deleted");
    let _ = alice.delete_conversation(&IntentTicket::person(), &parent).await;
}

#[tokio::test]
#[ignore]
async fn participants_pick_a_room_freely() {
    let (alice, bob) = (client("alice"), client("bob"));
    let parent = group_with(&alice, "Breakout free", &["bob"]).await;
    let rooms = rooms_of(&alice.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Free, 2, &AttendeeMap::new()).await.unwrap(), &parent);
    assert!(attendee(&alice.breakout_room_participants(&parent).await.unwrap(), "bob", &rooms[0].token).is_none(), "nobody is placed");
    assert_eq!(bob.switch_breakout_room(&IntentTicket::person(), &parent, &rooms[0].token).await.unwrap_err().status(), Some(400), "not before they start");

    alice.start_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    assert_eq!(bob.breakout_rooms(&parent).await.unwrap().len(), 2, "picking freely, a participant sees every room");

    let joined = bob.switch_breakout_room(&IntentTicket::person(), &parent, &rooms[0].token).await.unwrap();
    assert_eq!(joined.token, rooms[0].token);
    assert!(!joined.participant_type.is_moderator());
    bob.switch_breakout_room(&IntentTicket::person(), &parent, &rooms[1].token).await.unwrap();
    let placed = alice.breakout_room_participants(&parent).await.unwrap();
    assert!(attendee(&placed, "bob", &rooms[1].token).is_some() && attendee(&placed, "bob", &rooms[0].token).is_none(), "one room at a time");
    assert_eq!(alice.switch_breakout_room(&IntentTicket::person(), &parent, &rooms[1].token).await.unwrap_err().status(), Some(400), "moderators are everywhere already");
    assert_eq!(bob.switch_breakout_room(&IntentTicket::person(), &parent, &parent).await.unwrap_err().status(), Some(400), "the parent is not a breakout room");

    alice.remove_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    let _ = alice.delete_conversation(&IntentTicket::person(), &parent).await;
}

#[tokio::test]
#[ignore]
async fn breakout_rooms_are_refused_where_they_do_not_belong() {
    let (alice, bob) = (client("alice"), client("bob"));
    let one_to_one = alice.configure_breakout_rooms(&IntentTicket::person(), &env("NC_ROOM_ONE_TO_ONE"), BreakoutRoomMode::Automatic, 2, &AttendeeMap::new()).await.unwrap_err();
    assert_eq!(one_to_one.status(), Some(400));
    let parent = group_with(&alice, "Breakout refused", &["bob"]).await;
    assert_eq!(bob.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Automatic, 2, &AttendeeMap::new()).await.unwrap_err().status(), Some(403));
    assert_eq!(alice.start_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap_err().status(), Some(400), "nothing configured to start");
    let rooms = rooms_of(&alice.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Automatic, 1, &AttendeeMap::new()).await.unwrap(), &parent);
    let nested = alice.configure_breakout_rooms(&IntentTicket::person(), &rooms[0].token, BreakoutRoomMode::Automatic, 1, &AttendeeMap::new()).await.unwrap_err();
    assert_eq!(nested.status(), Some(400), "a breakout room has no breakout rooms");
    assert!(attendee(&alice.breakout_room_participants(&parent).await.unwrap(), "bob", &rooms[0].token).is_some(), "automatic places everyone");
    alice.remove_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    let _ = alice.delete_conversation(&IntentTicket::person(), &parent).await;
}
