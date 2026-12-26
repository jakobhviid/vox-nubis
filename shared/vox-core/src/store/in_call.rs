//! In a call on every account (SPEC.md, "More than one account"; ROADMAP.md, "One status for all"): while this client
//! is in a call on one account, the other accounts show "In a call" too, as Talk shows the call's own account (busy,
//! with Talk's predefined message `call`), so work contacts see "busy" during a private call and nothing more. After
//! the call each such account gets its earlier status back, but only where nothing changed it meanwhile: a status set
//! by the person in Vox Nubis or elsewhere, or by Talk, stays. A setting, on by default (`Settings::in_call_for_all`).
//!
//! - **Who takes part:** the accounts the status for all goes to (`AppStore::status_targets`: connected, with
//!   statuses, without a lasting status of their own), but the call's own account, which Talk sets itself; and of
//!   those only an account showing online or away, as Talk sets the call's own: a status chosen to say more (busy, do
//!   not disturb, invisible) stays as it is.
//! - **Writes:** a consequence of the person's call (`ConsequenceRule::InCallForAll`), as intents of the account
//!   (`Action::SetWholeStatus`), never from watching state: the call joined starts them, the call left ends them.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use talk_api::ticket::ConsequenceRule;
use talk_api::user_status::{OwnStatus, StatusType};

use super::app::AppStore;
use super::intents::{Action, Origin};
use super::keys::{AccountKey, ConversationKey};

/// Talk's own message for an account in a call ("In a call", 💬), which it sets on the call's own account.
pub const CALL_MESSAGE: &str = "call";

/// A status message as it was, to put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptMessage {
    None,
    /// One of the server's predefined messages, by its id.
    Predefined { id: String, clear_at: Option<i64> },
    /// The person's own words, with their emoji.
    Custom { icon: Option<String>, text: String, clear_at: Option<i64> },
}

impl KeptMessage {
    /// `status`'s message.
    pub fn of(status: &OwnStatus) -> Self {
        match (&status.message_id, &status.message) {
            (Some(id), _) if status.message_is_predefined => KeptMessage::Predefined { id: id.clone(), clear_at: status.clear_at },
            (_, Some(text)) if !text.is_empty() => KeptMessage::Custom { icon: status.icon.clone(), text: text.clone(), clear_at: status.clear_at },
            _ => KeptMessage::None,
        }
    }
}

/// An account's status before the call: its kind and its message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub status: StatusType,
    pub message: KeptMessage,
}

impl Earlier {
    pub fn of(status: &OwnStatus) -> Self {
        Self { status: status.status, message: KeptMessage::of(status) }
    }
}

/// Whether an account showing `status` is shown in a call: online or away, as Talk does for the call's own account.
pub fn joins(status: &OwnStatus) -> bool {
    matches!(status.status, StatusType::Online | StatusType::Away)
}

/// Whether the account still shows what the call set (busy, with Talk's call message). Anything else was changed
/// meanwhile and stays.
pub fn untouched(status: &OwnStatus) -> bool {
    status.status == StatusType::Busy && status.message_id.as_deref() == Some(CALL_MESSAGE)
}

/// The status the other accounts show in a call.
pub fn in_a_call(account: AccountKey) -> Action {
    Action::SetWholeStatus { account, status: StatusType::Busy, message: KeptMessage::Predefined { id: CALL_MESSAGE.to_owned(), clear_at: None } }
}

/// This client's call, and the accounts it showed in a call with what each showed before.
#[derive(Debug, Default)]
pub struct InCall {
    call: Option<ConversationKey>,
    changed: Vec<(AccountKey, Earlier)>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn origin() -> Origin {
    Origin::Consequence { of: None, rule: ConsequenceRule::InCallForAll }
}

/// This client's call in `key` is up: the other accounts that take part show "In a call". A call in another
/// conversation before it puts its accounts back first.
pub async fn began(app: Arc<AppStore>, state: &Mutex<InCall>, key: ConversationKey) {
    let before = {
        let mut in_call = locked(state);
        if in_call.call.as_ref() == Some(&key) {
            return;
        }
        in_call.call = Some(key.clone());
        std::mem::take(&mut in_call.changed)
    };
    put_back(&app, before).await;
    let mut changed = Vec::new();
    for (account, driver) in app.status_targets().into_iter().filter(|(account, _)| *account != key.account) {
        let Some(session) = driver.session() else { continue };
        let Ok(Some(now)) = session.client.own_status().await else { continue };
        if !joins(&now) {
            continue;
        }
        match driver.act_and_wait(origin(), in_a_call(account.clone())).await {
            Ok(_) => changed.push((account, Earlier::of(&now))),
            Err(error) => log::warn!("in a call on every account: an account's status could not be set: {error}"),
        }
    }
    if !changed.is_empty() {
        log::info!("in a call on every account: {} other account(s) show in a call", changed.len());
    }
    let late = {
        let mut in_call = locked(state);
        if in_call.call.as_ref() == Some(&key) {
            in_call.changed.extend(changed);
            Vec::new()
        } else {
            changed
        }
    };
    // The call ended while the statuses were being set: they go back at once.
    put_back(&app, late).await;
}

/// This client left its call in `key`: each account it showed in a call gets its earlier status back, where it still
/// shows the call's. A leave named by the token alone (a view that names its own call) ends it too.
pub async fn ended(app: Arc<AppStore>, state: &Mutex<InCall>, key: ConversationKey) {
    let changed = {
        let mut in_call = locked(state);
        if in_call.call.as_ref().is_none_or(|call| call.token != key.token) {
            return;
        }
        in_call.call = None;
        std::mem::take(&mut in_call.changed)
    };
    put_back(&app, changed).await;
}

async fn put_back(app: &AppStore, changed: Vec<(AccountKey, Earlier)>) {
    for (account, earlier) in changed {
        let Some(driver) = app.account(&account) else { continue };
        let Some(session) = driver.session() else { continue };
        let Ok(Some(now)) = session.client.own_status().await else { continue };
        if !untouched(&now) {
            log::info!("in a call on every account: an account's status changed during the call, and stays");
            continue;
        }
        let action = Action::SetWholeStatus { account, status: earlier.status, message: earlier.message };
        if let Err(error) = driver.act_and_wait(origin(), action).await {
            log::warn!("in a call on every account: an account's earlier status could not be put back: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(json: &str) -> OwnStatus {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn online_and_away_show_a_call_and_a_chosen_status_stays() {
        for (kind, shown) in [("online", true), ("away", true), ("busy", false), ("dnd", false), ("invisible", false), ("offline", false)] {
            let now = status(&format!(r#"{{"userId":"ann","status":"{kind}"}}"#));
            assert_eq!(joins(&now), shown, "{kind}");
        }
    }

    #[test]
    fn the_earlier_status_comes_back_only_while_the_calls_shows() {
        let set = status(r#"{"userId":"ann","status":"busy","messageId":"call","messageIsPredefined":true,"message":"In a call","icon":"💬"}"#);
        assert!(untouched(&set));
        // Changed meanwhile: another status, or busy with words of one's own.
        assert!(!untouched(&status(r#"{"userId":"ann","status":"dnd","messageId":"call","messageIsPredefined":true}"#)));
        assert!(!untouched(&status(r#"{"userId":"ann","status":"busy","message":"Lunch","messageIsPredefined":false}"#)));
        assert!(!untouched(&status(r#"{"userId":"ann","status":"online"}"#)));
    }

    #[test]
    fn the_earlier_message_is_kept_whole() {
        let custom = status(r#"{"userId":"ann","status":"away","message":"Back at 3","icon":"🍕","clearAt":1797553264,"messageIsPredefined":false}"#);
        assert_eq!(Earlier::of(&custom), Earlier { status: StatusType::Away, message: KeptMessage::Custom { icon: Some("🍕".into()), text: "Back at 3".into(), clear_at: Some(1797553264) } });
        let predefined = status(r#"{"userId":"ann","status":"online","messageId":"remote-work","message":"Working remotely","messageIsPredefined":true}"#);
        assert_eq!(KeptMessage::of(&predefined), KeptMessage::Predefined { id: "remote-work".into(), clear_at: None });
        assert_eq!(KeptMessage::of(&status(r#"{"userId":"ann","status":"online","message":null}"#)), KeptMessage::None);
    }
}
