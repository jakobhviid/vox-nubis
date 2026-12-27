//! What the tools tell an agent of the app, the same on both apps: the state (`get_state`), the sidebar's list
//! (`list_conversations`), whether a conversation may be opened (`open_conversation`), and the settings
//! (`get_settings`). Each app gives what only it knows (the rows its sidebar shows, its panels, its windows), and the
//! rules are here: **a sensitive conversation never reaches an agent**, neither its title nor its token, so it is
//! counted as hidden in a list, shown as hidden where it is open, and opened as if it did not exist.

use serde_json::{json, Map, Value};
use talk_api::conversations::{Conversation, ConversationType};

use crate::conversations::ConversationList;
use crate::settings::Settings;
use crate::store::app::AppStore;
use crate::store::{AccountKey, ConversationKey};
use crate::sidebar::row_unread;

/// A conversation's kind, in the agent's words.
pub(crate) fn kind(conversation: &Conversation) -> &'static str {
    match conversation.kind {
        ConversationType::OneToOne => "one-to-one",
        ConversationType::Group => "group",
        ConversationType::Public => "public",
        ConversationType::Changelog => "changelog",
        ConversationType::FormerOneToOne => "former-one-to-one",
        ConversationType::NoteToSelf => "note-to-self",
        ConversationType::Other(_) => "other",
    }
}

/// The sidebar's rows for an agent: `shown`, the tokens the sidebar lists now in its order, as the app has them;
/// `open`, the conversation open. At most `limit` from `offset`; the sensitive ones counted in `hidden`, never named.
pub fn conversations(list: &ConversationList, shown: &[String], open: Option<&str>, offset: usize, limit: usize) -> Value {
    let listed: Vec<&Conversation> = shown.iter().filter_map(|token| list.get(token)).collect();
    let hidden = listed.iter().filter(|conversation| conversation.is_sensitive).count();
    let visible: Vec<Value> = listed
        .iter()
        .filter(|conversation| !conversation.is_sensitive)
        .skip(offset)
        .take(limit)
        .map(|conversation| {
            let unread = row_unread(list, conversation);
            json!({
                "token": conversation.token,
                "title": conversation.display_name,
                "kind": kind(conversation),
                "unread": unread.messages,
                "mentioned": unread.mentioned,
                "favorite": conversation.is_favorite,
                "archived": conversation.is_archived,
                "hasCall": conversation.has_call,
                "open": open == Some(conversation.token.as_str()),
            })
        })
        .collect();
    json!({ "total": listed.len() - hidden, "offset": offset, "conversations": visible, "hidden": hidden })
}

/// The conversation `token` as an agent may see it: its token and title, `{"hidden": true}` for a sensitive one, null
/// for none or one not in the list.
pub fn conversation(list: &ConversationList, token: Option<&str>) -> Value {
    match token.and_then(|token| list.get(token)) {
        Some(conversation) if conversation.is_sensitive => json!({ "hidden": true }),
        Some(conversation) => json!({ "token": conversation.token, "title": conversation.display_name }),
        None => Value::Null,
    }
}

/// Whether a sensitive conversation is `token`: a picture is not taken while one is open or in the call.
pub fn is_sensitive(list: &ConversationList, token: Option<&str>) -> bool {
    token.and_then(|token| list.get(token)).is_some_and(|conversation| conversation.is_sensitive)
}

/// The tokens of the sensitive conversations, which the log leaves out.
pub fn sensitive_tokens(list: &ConversationList) -> Vec<String> {
    list.all().filter(|conversation| conversation.is_sensitive).map(|conversation| conversation.token.clone()).collect()
}

/// How the window's tools name a conversation (`list_conversations`, `open_conversation`, `get_state`): the first
/// account's by its token, another account's by its id (`ConversationKey::id`: its token, a space, its account), as
/// the Mac's window names them. `first` is the first account.
pub fn window_name(first: Option<&AccountKey>, key: &ConversationKey) -> String {
    if first == Some(&key.account) {
        key.token.clone()
    } else {
        key.id()
    }
}

/// Every account's conversations as the window's tools name them ([`window_name`]), in one list for [`conversations`],
/// [`state`], [`openable`] and [`is_sensitive`]: the first account's as its list has them, each other account's under
/// its id, its unread count as its row counts it (its breakout rooms' within). Sensitive as the lists show it: by a
/// conversation's own flag or its federated pair's.
pub fn window_list(app: &AppStore, first: Option<&AccountKey>) -> ConversationList {
    let mut merged = ConversationList::default();
    for (key, driver) in app.drivers() {
        let list = driver.list();
        for conversation in list.all() {
            let mut named = conversation.clone();
            if first != Some(&key) {
                let unread = row_unread(&list, conversation);
                (named.unread_messages, named.unread_mention) = (unread.messages, unread.mentioned);
                named.token = key.conversation(&conversation.token).id();
            }
            merged.upsert(named);
        }
    }
    merged
}

/// The tokens of every account's sensitive conversations (by their own flag or their pair's), which the log leaves
/// out: as the server knows them, without their accounts.
pub fn every_sensitive_token(app: &AppStore) -> Vec<String> {
    let mut tokens: Vec<String> = app.drivers().into_iter().flat_map(|(_, driver)| sensitive_tokens(&driver.list())).collect();
    tokens.sort();
    tokens.dedup();
    tokens
}

/// The conversation an agent asked to open, or why not: a sensitive one is answered as one not listed, so an agent
/// cannot tell it exists.
pub fn openable<'a>(list: &'a ConversationList, token: &str) -> Result<&'a Conversation, String> {
    match list.get(token) {
        Some(conversation) if !conversation.is_sensitive => Ok(conversation),
        _ => Err(format!("No conversation {token} is listed: list_all_conversations gives the tokens.")),
    }
}

/// One of the app's windows, as the state tells it: its kind (`main`, `settings`, `call`, `conversation`...), its size
/// in points, whether it has the focus, and the conversation it shows, where it shows one.
#[derive(Debug, Clone, Default)]
pub struct WindowShown {
    pub kind: String,
    pub width: i32,
    pub height: i32,
    pub focused: bool,
    pub conversation: Option<String>,
}

/// What the app shows, as each app knows it.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    /// The platform, "linux" or "macos" with its version.
    pub platform: String,
    /// The account's server and user id, while one is signed in.
    pub account: Option<(String, String)>,
    /// The connection's state in a word: connected, connecting, offline.
    pub connection: String,
    /// The conversation open in the main window.
    pub open: Option<String>,
    /// The panels open beside it: details, threads, search, shared-items...
    pub panels: Vec<String>,
    /// The sidebar's filter (`vox_core::list_filter::Show::key`) and order (`SortOrder::key`).
    pub filter: String,
    pub order: String,
    /// The conversation of the call this client is in.
    pub call: Option<String>,
    pub windows: Vec<WindowShown>,
}

/// `get_state`'s answer: `version` is the app's.
pub fn state(shown: &Shown, list: &ConversationList, version: &str) -> Value {
    let mut state = Map::new();
    state.insert("app".into(), json!("Vox Nubis"));
    state.insert("version".into(), json!(version));
    state.insert("platform".into(), json!(shown.platform));
    state.insert("signedIn".into(), json!(shown.account.is_some()));
    if let Some((server, user)) = &shown.account {
        state.insert("server".into(), json!(server));
        state.insert("user".into(), json!(user));
    }
    state.insert("connection".into(), json!(shown.connection));
    state.insert("open".into(), conversation(list, shown.open.as_deref()));
    state.insert("panels".into(), json!(shown.panels));
    state.insert("filter".into(), json!(shown.filter));
    state.insert("order".into(), json!(shown.order));
    state.insert("call".into(), conversation(list, shown.call.as_deref()));
    let windows: Vec<Value> = shown
        .windows
        .iter()
        .map(|window| {
            let mut described = json!({ "kind": window.kind, "width": window.width, "height": window.height, "focused": window.focused });
            if window.conversation.is_some() {
                described["conversation"] = conversation(list, window.conversation.as_deref());
            }
            described
        })
        .collect();
    state.insert("windows".into(), Value::Array(windows));
    Value::Object(state)
}

/// `get_state`'s answer with every account signed in, by key (`user@server`), the first first: what the Read and Act
/// tools' `account` names.
pub fn with_accounts(mut state: Value, accounts: &[crate::store::AccountKey]) -> Value {
    if let Value::Object(fields) = &mut state {
        fields.insert("accounts".into(), json!(accounts.iter().map(ToString::to_string).collect::<Vec<_>>()));
    }
    state
}

/// The settings an agent reads (`get_settings`): the app's own, by their keys in `settings.json`, as the platform's
/// defaults make them; the AI Agents page's own among them. Never a secret: the file holds none, and the devices' and
/// conversations' choices are named as kept.
pub fn settings(settings: &Settings) -> Value {
    let Ok(Value::Object(all)) = serde_json::to_value(settings) else { return json!({}) };
    // What the window keeps for itself, and what Talk decided once: not settings a person chooses.
    const NOT_SETTINGS: &[&str] = &[
        "windowWidth",
        "windowHeight",
        "windowMaximized",
        "openConversation",
        "toldRunningInBackground",
        "trayShowChosen",
        "favoritesGridChosen",
        "manualOrder",
        "archivedBefore",
        "unarchiveChosen",
        "unarchiveGiven",
        "miniWindowCorner",
        "miniWindowWidth",
        "miniWindowDisplay",
        "toldAlwaysOnTop",
    ];
    let kept: Map<String, Value> = all.into_iter().filter(|(key, _)| !NOT_SETTINGS.contains(&key.as_str())).collect();
    Value::Object(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::conversations::ConversationList as Fetched;

    fn conversation(token: &str, name: &str, activity: i64, sensitive: bool, unread: u32) -> Conversation {
        serde_json::from_value(json!({
            "id": 1, "token": token, "type": 2, "displayName": name, "participantType": 3, "lastActivity": activity,
            "isSensitive": sensitive, "unreadMessages": unread
        }))
        .unwrap()
    }

    fn sample() -> ConversationList {
        let mut list = ConversationList::default();
        let mut favourite = conversation("design", "Design review", 5, false, 2);
        favourite.is_favorite = true;
        let conversations = vec![favourite, conversation("hr", "Salaries 2027", 4, true, 1), conversation("lunch", "Lunch", 3, false, 0)];
        list.apply(Fetched { conversations, talk_hash: None, modified_before: Some(1) }, None, 0);
        list
    }

    fn shown() -> Vec<String> {
        ["design", "hr", "lunch"].map(String::from).to_vec()
    }

    #[test]
    fn a_sensitive_conversation_is_counted_never_named() {
        let list = sample();
        let rows = conversations(&list, &shown(), Some("design"), 0, 100);
        let written = rows.to_string();
        assert!(!written.contains("Salaries") && !written.contains("\"hr\""), "{written}");
        assert_eq!(rows["hidden"], 1);
        assert_eq!(rows["total"], 2);
        assert_eq!(rows["conversations"][0]["title"], "Design review");
        assert_eq!(rows["conversations"][0]["unread"], 2);
        assert_eq!(rows["conversations"][0]["favorite"], true);
        assert_eq!(rows["conversations"][0]["open"], true);
        assert_eq!(rows["conversations"][1]["token"], "lunch");
        // A page of the list.
        let page = conversations(&list, &shown(), None, 1, 1);
        assert_eq!(page["conversations"].as_array().unwrap().len(), 1);
        assert_eq!(page["conversations"][0]["token"], "lunch");
    }

    #[test]
    fn a_sensitive_conversation_open_is_hidden_and_cannot_be_opened() {
        let list = sample();
        let state = state(&Shown { open: Some("hr".into()), call: Some("hr".into()), windows: vec![WindowShown { kind: "conversation".into(), conversation: Some("hr".into()), ..Default::default() }], ..Default::default() }, &list, "2.1.0");
        let written = state.to_string();
        assert!(!written.contains("Salaries") && !written.contains("\"hr\""), "{written}");
        assert_eq!(state["open"], json!({ "hidden": true }));
        assert_eq!(state["windows"][0]["conversation"], json!({ "hidden": true }));
        assert!(is_sensitive(&list, Some("hr")) && !is_sensitive(&list, Some("design")) && !is_sensitive(&list, None));
        // Asked to open it, the answer is the one for a token not listed.
        assert_eq!(openable(&list, "hr").unwrap_err(), openable(&list, "nowhere").unwrap_err().replace("nowhere", "hr"));
        assert_eq!(openable(&list, "design").unwrap().display_name, "Design review");
        assert_eq!(sensitive_tokens(&list), ["hr"]);
    }

    #[test]
    fn the_state_names_the_open_conversation_and_the_account() {
        let list = sample();
        let state = state(&Shown { account: Some(("cloud.example.com".into(), "ann".into())), open: Some("design".into()), panels: vec!["details".into()], filter: "all".into(), ..Default::default() }, &list, "2.1.0");
        assert_eq!(state["signedIn"], true);
        assert_eq!(state["server"], "cloud.example.com");
        assert_eq!(state["open"], json!({ "token": "design", "title": "Design review" }));
        assert_eq!(state["panels"], json!(["details"]));
        assert_eq!(state["call"], Value::Null);
        let signed_out = super::state(&Shown::default(), &ConversationList::default(), "2.1.0");
        assert_eq!(signed_out["signedIn"], false);
        assert!(signed_out.get("server").is_none());
    }

    #[test]
    fn the_settings_are_the_persons_choices() {
        let read = settings(&Settings { open_conversation: "design".into(), ..Settings::default() });
        assert_eq!(read["sendTyping"], true);
        assert!(read.get("openConversation").is_none() && read.get("manualOrder").is_none());
    }
}
