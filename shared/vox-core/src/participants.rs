//! A conversation's participants as the apps show them: in order, with what the account may do to each.
//!
//! **Order:** people before groups and teams; then those in the call; then moderators (owners, moderators, guest
//! moderators) before everyone else, and guests last; then by status (online, away, busy, do not disturb, then
//! offline or none); then by name, ignoring case. Who is in the call and who leads come first because that is what a
//! person looks for in the list; status sorts the rest so the reachable are near the top.
//!
//! **What the account may do** follows Talk's own refusals, so the apps never offer what the server answers 400 or
//! 403 to: only moderators act on others, never on themselves; owners cannot be demoted or removed; groups and
//! teams can be removed and nothing else; promoting is for users and guests, demoting for moderators and guest
//! moderators; invitations go again only to guests invited by email.

use crate::user_status::presence_rank;
use std::cmp::Ordering;
use talk_api::conversations::ParticipantType;
use talk_api::participants::Participant;
use crate::i18n::{fill, tr_n};

/// The participants in the order the apps show them ([module docs](self)).
pub fn ordered(participants: &[Participant]) -> Vec<&Participant> {
    let mut list: Vec<&Participant> = participants.iter().collect();
    list.sort_by(|left, right| compare(left, right));
    list
}

fn compare(left: &Participant, right: &Participant) -> Ordering {
    left.is_collective()
        .cmp(&right.is_collective())
        .then(right.in_call().cmp(&left.in_call()))
        .then(role_rank(left.participant_type).cmp(&role_rank(right.participant_type)))
        .then(presence_rank(left.status.as_deref()).cmp(&presence_rank(right.status.as_deref())))
        .then_with(|| left.name().to_lowercase().cmp(&right.name().to_lowercase()))
        .then(left.attendee_id.cmp(&right.attendee_id))
}

fn role_rank(kind: ParticipantType) -> u8 {
    match kind {
        ParticipantType::Owner => 0,
        ParticipantType::Moderator | ParticipantType::GuestModerator => 1,
        ParticipantType::User | ParticipantType::UserFollowingPublicLink => 2,
        ParticipantType::Guest => 3,
        ParticipantType::Other(_) => 4,
    }
}

/// What the account may do to one participant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub promote: bool,
    pub demote: bool,
    pub remove: bool,
    pub set_permissions: bool,
    pub resend_invitation: bool,
    pub ban: bool,
}

impl Actions {
    pub fn any(&self) -> bool {
        self.promote || self.demote || self.remove || self.set_permissions || self.resend_invitation || self.ban
    }
}

/// What an account of `own_type`, attendee `own_attendee_id` (the conversation's `attendeeId`), may do to `target`
/// ([module docs](self)). `can_ban` is the server's `ban-v1` capability.
pub fn actions(own_type: ParticipantType, own_attendee_id: i64, target: &Participant, can_ban: bool) -> Actions {
    if !own_type.is_moderator() || target.attendee_id == own_attendee_id {
        return Actions::default();
    }
    let target_type = target.participant_type;
    let owner = target_type == ParticipantType::Owner;
    if target.is_collective() {
        return Actions { remove: true, ..Actions::default() };
    }
    let ordinary = matches!(target_type, ParticipantType::User | ParticipantType::Guest | ParticipantType::UserFollowingPublicLink);
    Actions {
        promote: ordinary,
        demote: matches!(target_type, ParticipantType::Moderator | ParticipantType::GuestModerator),
        remove: !owner,
        set_permissions: ordinary,
        resend_invitation: target.actor_type == "emails",
        ban: can_ban && ordinary && matches!(target.actor_type.as_str(), "users" | "guests" | "emails"),
    }
}

/// How many are online, for a header ("3 of 7 online"): people only, whose status is Online or who are in the
/// conversation's call. Away, busy and do not disturb are not counted otherwise: the line says who is there to talk
/// to, as the status's own name does. Those in the call are, though Talk sets their status to Busy ("In a call") for
/// as long as they are in one, which would leave a call of two at "0 online".
pub fn online_count(participants: &[Participant]) -> usize {
    participants.iter().filter(|participant| !participant.is_collective() && (participant.status.as_deref() == Some("online") || participant.in_call != 0)).count()
}

/// The participants in one line, for a group's header and the details panel: "4 people · 1 online". People only: a
/// group or team added as a whole is not one person.
pub fn summary(participants: &[Participant]) -> String {
    let people = participants.iter().filter(|participant| !participant.is_collective()).count();
    // Translators: a group conversation's participants in one line, under its name: "4 people · 1 online". {count}
    // is how many people take part, {online} how many of them are online.
    fill(tr_n("{count} person · {online} online", "{count} people · {online} online", people as u64), &[("count", &people), ("online", &online_count(participants))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(attendee_id: i64, actor_type: &str, name: &str, kind: u8, status: Option<&str>, in_call: u32) -> Participant {
        serde_json::from_value(serde_json::json!({
            "attendeeId": attendee_id, "actorType": actor_type, "actorId": name.to_lowercase(), "displayName": name,
            "participantType": kind, "status": status, "inCall": in_call
        }))
        .unwrap()
    }

    #[test]
    fn the_summary_counts_people_and_those_online() {
        let list = vec![
            participant(1, "groups", "Admins", 3, None, 0),
            participant(2, "users", "Alice", 1, Some("online"), 0),
            participant(3, "users", "Bob", 3, Some("offline"), 0),
            participant(4, "users", "Carol", 3, Some("away"), 0),
            participant(5, "users", "Dave", 3, Some("dnd"), 0),
            participant(6, "users", "Erin", 3, Some("busy"), 0),
        ];
        assert_eq!(summary(&list), "5 people · 1 online");
        assert_eq!(summary(&list[1..2]), "1 person · 1 online");
    }

    #[test]
    fn people_in_the_call_and_leaders_come_first() {
        let list = vec![
            participant(1, "groups", "Admins", 3, None, 0),
            participant(2, "users", "zoe", 3, Some("online"), 0),
            participant(3, "users", "Bob", 3, Some("offline"), 0),
            participant(4, "users", "Carol", 2, Some("away"), 0),
            participant(5, "users", "Alice", 1, None, 0),
            participant(6, "users", "Dave", 3, Some("dnd"), 1),
            participant(7, "guests", "Guest", 4, None, 0),
            participant(8, "users", "anna", 3, Some("online"), 0),
        ];
        let order: Vec<i64> = ordered(&list).iter().map(|participant| participant.attendee_id).collect();
        assert_eq!(order, vec![6, 5, 4, 8, 2, 3, 7, 1]);
        // Dave is in the call.
        assert_eq!(online_count(&list), 3);
    }

    #[test]
    fn people_in_the_call_count_as_online_though_talk_says_busy() {
        let list = vec![participant(1, "users", "Alice", 1, Some("busy"), 1), participant(2, "users", "Bob", 3, Some("busy"), 7), participant(3, "users", "Carol", 3, Some("busy"), 0)];
        assert_eq!(summary(&list), "3 people · 2 online");
    }

    #[test]
    fn only_moderators_act_and_never_on_themselves_or_owners() {
        let owner = participant(1, "users", "Alice", 1, None, 0);
        let user = participant(2, "users", "Bob", 3, None, 0);
        let moderator = participant(3, "users", "Carol", 2, None, 0);
        let group = participant(4, "groups", "Admins", 3, None, 0);
        let email = participant(5, "emails", "", 4, None, 0);

        assert!(!actions(ParticipantType::User, 2, &moderator, true).any(), "users act on nobody");
        assert!(!actions(ParticipantType::Owner, 1, &owner, true).any(), "nobody acts on themselves");
        let on_owner = actions(ParticipantType::Moderator, 3, &owner, true);
        assert!(!on_owner.remove && !on_owner.demote);
        let on_user = actions(ParticipantType::Owner, 1, &user, true);
        assert!(on_user.promote && on_user.remove && on_user.ban && on_user.set_permissions && !on_user.demote);
        assert!(!actions(ParticipantType::Owner, 1, &user, false).ban, "no ban without ban-v1");
        let on_moderator = actions(ParticipantType::Owner, 1, &moderator, true);
        assert!(on_moderator.demote && !on_moderator.promote && !on_moderator.ban);
        assert_eq!(actions(ParticipantType::Owner, 1, &group, true), Actions { remove: true, ..Actions::default() });
        assert!(actions(ParticipantType::Owner, 1, &email, true).resend_invitation);
    }
}
