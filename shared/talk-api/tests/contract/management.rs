//! Conversations managed and participants moderated, each test in a conversation of its own.

use talk_api::IntentTicket;
use super::{client, env, reference};
use talk_api::conversations::{permissions, ConversationType, Listable, NewConversation, NotificationLevel, ParticipantType};
use talk_api::participants::{ParticipantSource, PermissionMethod};
use talk_api::settings::TalkSetting;
use talk_api::Client;

/// A group conversation `owner` makes for one test, with these users in it.
pub(super) async fn group_with(owner: &Client, name: &str, members: &[&str]) -> String {
    let conversation = owner
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("{name} {}", reference())) })
        .await
        .unwrap();
    for member in members {
        owner.add_participant(&IntentTicket::person(), &conversation.token, &env(&format!("NC_{}_USER", member.to_uppercase())), ParticipantSource::Users).await.unwrap();
    }
    conversation.token
}

/// A square PNG, 16 by 16, one colour: small enough to write out, big enough for an avatar.
fn square_png() -> Vec<u8> {
    png(16, 16)
}

/// A PNG of one colour, `width` by `height`.
fn png(width: u32, height: u32) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for byte in bytes {
            crc ^= *byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    // Raw scanlines (filter 0, then RGB), stored uncompressed in one deflate block.
    let scanline: Vec<u8> = std::iter::once(0u8).chain([0x00, 0x82, 0xC9].repeat(width as usize)).collect();
    let raw = scanline.repeat(height as usize);
    let (mut adler_low, mut adler_high) = (1u32, 0u32);
    for byte in &raw {
        adler_low = (adler_low + *byte as u32) % 65521;
        adler_high = (adler_high + adler_low) % 65521;
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend((raw.len() as u16).to_le_bytes());
    zlib.extend((!(raw.len() as u16)).to_le_bytes());
    zlib.extend(&raw);
    zlib.extend(((adler_high << 16) | adler_low).to_be_bytes());
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[tokio::test]
#[ignore]
async fn participants_are_listed_added_moderated_and_removed() {
    let (alice, bob, carol) = (client("alice"), client("bob"), client("carol"));
    let token = group_with(&alice, "Participants", &["bob", "carol"]).await;
    assert_eq!(alice.add_participant(&IntentTicket::person(), &token, "guest@example.com", ParticipantSource::Emails).await.unwrap(), None);

    let list = alice.participants(&token, true).await.unwrap();
    let find = |list: &[talk_api::participants::Participant], id: &str| list.iter().find(|participant| participant.actor_id == id).cloned();
    let bob_entry = find(&list, &env("NC_BOB_USER")).expect("bob is in");
    assert!(bob_entry.status.is_some(), "statuses come with includeStatus");
    let guest = list.iter().find(|participant| participant.actor_type == "emails").expect("the email guest");
    assert_eq!(guest.invited_actor_id.as_deref(), Some("guest@example.com"));
    assert_ne!(guest.actor_id, "guest@example.com", "an email guest's actor id is a hash");

    alice.promote_moderator(&IntentTicket::person(), &token, bob_entry.attendee_id).await.unwrap();
    assert_eq!(bob.conversation(&token).await.unwrap().participant_type, ParticipantType::Moderator);
    alice.demote_moderator(&IntentTicket::person(), &token, bob_entry.attendee_id).await.unwrap();
    assert_eq!(bob.conversation(&token).await.unwrap().participant_type, ParticipantType::User);

    let carol_entry = find(&list, &env("NC_CAROL_USER")).unwrap();
    alice.set_attendee_permissions(&IntentTicket::person(), &token, carol_entry.attendee_id, PermissionMethod::Set, permissions::JOIN_CALL).await.unwrap();
    let carol_view = carol.conversation(&token).await.unwrap();
    assert!(!carol_view.can_chat(), "carol may no longer chat: {}", carol_view.permissions);
    assert_eq!(carol_view.attendee_permissions, permissions::CUSTOM | permissions::JOIN_CALL);

    // Moderation is the moderators': bob is refused.
    assert_eq!(bob.remove_attendee(&IntentTicket::person(), &token, carol_entry.attendee_id).await.unwrap_err().status(), Some(403));

    alice.remove_attendee(&IntentTicket::person(), &token, guest.attendee_id).await.unwrap();
    let ban = alice.ban(&IntentTicket::person(), &token, "users", &env("NC_CAROL_USER"), "contract test").await.unwrap();
    assert_eq!(ban.banned_actor_id, env("NC_CAROL_USER"));
    assert!(find(&alice.participants(&token, false).await.unwrap(), &env("NC_CAROL_USER")).is_none(), "a ban removes");
    assert_eq!(alice.bans(&token).await.unwrap().len(), 1);
    alice.unban(&IntentTicket::person(), &token, ban.id).await.unwrap();
    assert!(alice.bans(&token).await.unwrap().is_empty());

    bob.remove_self(&IntentTicket::person(), &token).await.unwrap();
    assert_eq!(bob.conversation(&token).await.unwrap_err().status(), Some(404));
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
    assert_eq!(alice.conversation(&token).await.unwrap_err().status(), Some(404));
}

#[tokio::test]
#[ignore]
async fn a_conversations_settings_round_trip() {
    let (alice, bob, carol) = (client("alice"), client("bob"), client("carol"));
    let token = group_with(&alice, "Settings", &["bob"]).await;

    let renamed = alice.rename_conversation(&IntentTicket::person(), &token, "Renamed by the contract").await.unwrap();
    assert_eq!(renamed.name, "Renamed by the contract");
    assert_eq!(alice.set_description(&IntentTicket::person(), &token, "About this").await.unwrap().description, "About this");
    assert_eq!(bob.rename_conversation(&IntentTicket::person(), &token, "No").await.unwrap_err().status(), Some(403));

    // A password the policy refuses keeps the conversation closed, and the error is the policy's own words.
    let refused = alice.set_public(&IntentTicket::person(), &token, true, Some("short")).await.unwrap_err();
    assert_eq!(refused.status(), Some(400));
    assert!(refused.server_message().is_some_and(|words| words.starts_with("Password")), "{refused}");
    assert_eq!(alice.conversation(&token).await.unwrap().kind, ConversationType::Group);
    let public = alice.set_public(&IntentTicket::person(), &token, true, Some("Contract-Test-Passw0rd!")).await.unwrap();
    assert!(public.kind == ConversationType::Public && public.has_password);
    assert!(!alice.set_password(&IntentTicket::person(), &token, "").await.unwrap().has_password);
    assert!(alice.set_password(&IntentTicket::person(), &token, "Contract-Test-Passw0rd!").await.unwrap().has_password);
    // The link opens Talk's page for a guest while it is public; closed, it asks for a login.
    let link = alice.conversation_link(&token);
    let anonymous = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    assert_eq!(anonymous.get(&link).send().await.unwrap().status(), 200, "{link}");
    assert_eq!(alice.set_public(&IntentTicket::person(), &token, false, None).await.unwrap().kind, ConversationType::Group);
    assert!(anonymous.get(&link).send().await.unwrap().status().is_redirection(), "a closed conversation sends a guest to log in");

    assert_eq!(alice.set_listable(&IntentTicket::person(), &token, Listable::Users).await.unwrap().listable, Listable::Users);
    let open = carol.open_conversations("Renamed by the contract").await.unwrap();
    assert!(open.iter().any(|conversation| conversation.token == token), "carol finds it to join");

    assert_eq!(alice.set_read_only(&IntentTicket::person(), &token, true).await.unwrap().read_only, 1);
    assert!(!bob.conversation(&token).await.unwrap().can_chat());
    assert_eq!(alice.set_read_only(&IntentTicket::person(), &token, false).await.unwrap().read_only, 0);

    let opens_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 3600;
    let lobby = alice.set_lobby(&IntentTicket::person(), &token, true, Some(opens_at)).await.unwrap();
    assert!(lobby.lobby_on() && lobby.lobby_timer == opens_at);
    assert_eq!(bob.participants(&token, false).await.unwrap_err().status(), Some(412), "the lobby keeps bob out");
    let untimed = alice.set_lobby(&IntentTicket::person(), &token, true, None).await.unwrap();
    assert!(untimed.lobby_on() && untimed.lobby_opens_at().is_none(), "no time clears the timer and keeps the lobby on");
    assert!(!alice.set_lobby(&IntentTicket::person(), &token, false, None).await.unwrap().lobby_on());

    let defaults = permissions::CUSTOM | permissions::JOIN_CALL | permissions::CHAT;
    assert_eq!(alice.set_default_permissions(&IntentTicket::person(), &token, defaults).await.unwrap().default_permissions, defaults);
    assert!(!bob.conversation(&token).await.unwrap().can(permissions::START_CALL));
    alice.set_default_permissions(&IntentTicket::person(), &token, permissions::DEFAULT).await.unwrap();

    assert_eq!(bob.set_notification_level(&IntentTicket::person(), &token, NotificationLevel::Never).await.unwrap().notifications(), NotificationLevel::Never);
    assert_eq!(bob.set_call_notifications(&IntentTicket::person(), &token, false).await.unwrap().notification_calls, 0);
    assert_eq!(alice.set_message_expiration(&IntentTicket::person(), &token, 3600).await.unwrap().message_expiration, 3600);
    assert_eq!(alice.set_message_expiration(&IntentTicket::person(), &token, 0).await.unwrap().message_expiration, 0);
    assert_eq!(alice.set_mention_permissions(&IntentTicket::person(), &token, true).await.unwrap().mention_permissions, 1);

    assert!(bob.set_archived(&IntentTicket::person(), &token, true).await.unwrap().is_archived);
    assert!(!bob.set_archived(&IntentTicket::person(), &token, false).await.unwrap().is_archived);
    assert!(bob.set_important(&IntentTicket::person(), &token, true).await.unwrap().is_important);
    assert!(bob.set_sensitive(&IntentTicket::person(), &token, true).await.unwrap().is_sensitive);
    assert!(!alice.conversation(&token).await.unwrap().is_important, "important is bob's own");

    assert!(alice.set_emoji_avatar(&IntentTicket::person(), &token, "🎉", None).await.unwrap().is_custom_avatar, "the default colour");
    let with_emoji = alice.set_emoji_avatar(&IntentTicket::person(), &token, "🦉", Some("0082c9")).await.unwrap();
    assert!(with_emoji.is_custom_avatar);
    let words = alice.set_emoji_avatar(&IntentTicket::person(), &token, "ab", None).await.unwrap_err();
    assert_eq!(words.server_message(), Some("Invalid emoji character"));
    let wide = alice.set_conversation_avatar(&IntentTicket::person(), &token, png(32, 16), "image/png").await.unwrap_err();
    assert_eq!(wide.server_message(), Some("Avatar image is not square"), "the app crops it first");
    let with_picture = alice.set_conversation_avatar(&IntentTicket::person(), &token, square_png(), "image/png").await.unwrap();
    assert!(with_picture.is_custom_avatar && with_picture.avatar_version != with_emoji.avatar_version);
    assert!(!bob.conversation_avatar(&token, false).await.unwrap().is_empty());
    assert!(!alice.delete_conversation_avatar(&IntentTicket::person(), &token).await.unwrap().is_custom_avatar);

    let capabilities = bob.conversation_capabilities(&token).await.unwrap().expect("Talk's capabilities");
    assert!(capabilities.has("chat-v2"));

    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn tags_sort_conversations() {
    let alice = client("alice");
    let token = group_with(&alice, "Tags", &[]).await;
    let tag = alice.create_tag(&IntentTicket::person(), &format!("Contract {}", std::process::id())).await.unwrap();
    assert_eq!(tag.kind, "custom");
    let tagged = alice.assign_tags(&IntentTicket::person(), &token, std::slice::from_ref(&tag.id)).await.unwrap();
    assert_eq!(tagged.tag_ids, vec![tag.id.clone()]);
    assert_eq!(alice.rename_tag(&IntentTicket::person(), &tag.id, "Renamed tag").await.unwrap().name, "Renamed tag");
    assert!(alice.set_tag_collapsed(&IntentTicket::person(), &tag.id, true).await.unwrap().collapsed);
    let all = alice.conversation_tags().await.unwrap();
    assert!(all.iter().any(|known| known.kind == "favorites"), "the built-in tags are listed: {all:?}");
    let mut order: Vec<String> = all.iter().map(|known| known.id.clone()).collect();
    order.retain(|id| *id != tag.id);
    order.insert(0, tag.id.clone());
    let reordered = alice.reorder_tags(&IntentTicket::person(), &order).await.unwrap();
    assert_eq!(reordered.iter().min_by_key(|known| known.sort_order).map(|known| known.id.clone()), Some(tag.id.clone()));
    alice.delete_tag(&IntentTicket::person(), &tag.id).await.unwrap();
    assert!(alice.conversation(&token).await.unwrap().tag_ids.is_empty(), "deleting a tag untags");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn talk_settings_are_set() {
    let carol = client("carol");
    carol.set_talk_setting(&IntentTicket::person(), TalkSetting::TypingPrivacyPrivate(true)).await.unwrap();
    assert!(carol.capabilities().await.unwrap().talk.unwrap().chat.typing_privacy_private);
    carol.set_talk_setting(&IntentTicket::person(), TalkSetting::TypingPrivacyPrivate(false)).await.unwrap();
    assert!(!carol.capabilities().await.unwrap().talk.unwrap().chat.typing_privacy_private);
}

#[tokio::test]
#[ignore]
async fn a_session_says_whether_the_person_is_looking() {
    use talk_api::chat::SendMessage;
    use talk_api::notifications::NotificationsPage;
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Session state", &["bob"]).await;
    alice.set_notification_level(&IntentTicket::person(), &token, NotificationLevel::Always).await.unwrap();
    // Its own cookies, as the window's signaling session has: the state belongs to the session joined with them.
    let signaling = alice.fresh_session();
    signaling.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    let notified = |marker: String| {
        let alice = alice.clone();
        let token = token.clone();
        async move {
            for _ in 0..10 {
                if let NotificationsPage::Changed { notifications, .. } = alice.notifications(None).await.unwrap() {
                    if notifications.iter().any(|notification| notification.object_id.starts_with(&token) && notification.message.contains(&marker)) {
                        return true;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
            false
        }
    };
    // Looking: Talk does not notify the account of the message.
    let seen = format!("seen {}", reference());
    bob.send_message(&IntentTicket::person(), &token, &SendMessage { message: seen.clone(), ..Default::default() }).await.unwrap();
    assert!(!notified(seen).await, "notified while looking");
    // Looking away: it does.
    signaling.set_session_state(&IntentTicket::person(), &token, false).await.unwrap();
    let missed = format!("missed {}", reference());
    bob.send_message(&IntentTicket::person(), &token, &SendMessage { message: missed.clone(), ..Default::default() }).await.unwrap();
    assert!(notified(missed).await, "not notified while looking away");
    signaling.set_session_state(&IntentTicket::person(), &token, true).await.unwrap();
    signaling.leave_conversation(&IntentTicket::person(), &token).await.unwrap();
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_call_rings_until_it_is_answered_elsewhere_or_ends() {
    use talk_api::ringing::Ringing;
    use talk_api::signaling::flags;
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Ringing", &["bob"]).await;
    // No call on: Talk counts it as missed.
    assert_eq!(alice.ringing(&token).await.unwrap(), Ringing::Missed);
    let caller = bob.fresh_session();
    caller.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    caller.join_call(&IntentTicket::person(), &token, flags::IN_CALL | flags::WITH_AUDIO, false, false).await.unwrap();
    assert_eq!(alice.ringing(&token).await.unwrap(), Ringing::Ring);
    // Answered on another of Alice's devices.
    let answering = alice.fresh_session();
    answering.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    answering.join_call(&IntentTicket::person(), &token, flags::IN_CALL | flags::WITH_AUDIO, false, false).await.unwrap();
    assert_eq!(alice.ringing(&token).await.unwrap(), Ringing::Stop);
    answering.leave_call(&IntentTicket::person(), &token, false).await.unwrap();
    caller.leave_call(&IntentTicket::person(), &token, true).await.unwrap();
    // A conversation one is not in: nothing to ring for.
    let carol = client("carol");
    assert_eq!(carol.ringing(&token).await.unwrap(), Ringing::Stop);
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn people_are_found_to_add() {
    let alice = client("alice");
    let sources = [ParticipantSource::Users, ParticipantSource::Groups, ParticipantSource::Emails, ParticipantSource::Teams];
    let everyone = alice.people_search("", "new", &sources, 20).await.unwrap();
    let users: Vec<&str> = everyone.iter().filter(|found| found.source == "users").map(|found| found.id.as_str()).collect();
    for seeded in ["bob", "carol"] {
        assert!(users.contains(&env(&format!("NC_{}_USER", seeded.to_uppercase())).as_str()), "{seeded} is offered: {users:?}");
    }
    assert!(!users.contains(&env("NC_ALICE_USER").as_str()), "the account itself is not offered");
    assert!(everyone.iter().any(|found| found.participant_source() == Some(ParticipantSource::Groups)), "groups come too");

    let carol = alice.people_search("car", "new", &[ParticipantSource::Users], 20).await.unwrap();
    assert_eq!(carol.iter().map(|found| found.id.as_str()).collect::<Vec<_>>(), [env("NC_CAROL_USER")]);
    assert_eq!(carol[0].participant_source(), Some(ParticipantSource::Users));

    let address = alice.people_search("someone.new@example.org", "new", &sources, 20).await.unwrap();
    assert!(address.iter().any(|found| found.id == "someone.new@example.org" && found.participant_source() == Some(ParticipantSource::Emails)), "{address:?}");

    // Within a conversation, by its token: those in it already are left out.
    let token = group_with(&alice, "People search", &["bob"]).await;
    let inside = alice.people_search("", &token, &[ParticipantSource::Users], 20).await.unwrap();
    assert!(!inside.iter().any(|found| found.id == env("NC_BOB_USER")), "bob is in already: {inside:?}");
    assert!(inside.iter().any(|found| found.id == env("NC_CAROL_USER")), "carol is not: {inside:?}");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}
