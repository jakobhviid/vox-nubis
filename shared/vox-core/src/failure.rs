//! A failure in words (SPEC.md, "Errors in words"; DESIGN.md, "Errors"): what the person tried ([`Action`]) and the
//! server's answer (a [`talk_api::Error`]) made into a sentence in their language that says what failed and what to
//! do, from this one place, for every app. The technical reason goes to the log only, with any address in it cut to
//! its host ([`log`]): a request's URL carries the conversation's token, which is a secret for a public conversation.
//!
//! **The sentence** is "{what failed}: {why}." and, where something helps, what to do ("Try again in a minute."),
//! as "Cannot add the reaction: the server cannot be reached. Try again when the connection is back." Where the
//! reason says it all by itself it stands alone: "You cannot react in this conversation.", "This message was
//! deleted.", the lobby, a file too large. [`why`] gives the reason alone, for a line that names what failed itself
//! ("Not sent: you cannot write in this conversation").
//!
//! **What the drivers do with it** is [`Kind`]'s: a refusal (403) or the lobby (412) fetches the conversation again,
//! as its permissions changed while it was open; a failure of the connection is taken back once the server answers.

use crate::i18n::{fill, tr};

/// What the person tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    // A message.
    React,
    Edit,
    Delete,
    Pin,
    Unpin,
    Remind,
    MarkUnread,
    ShowMessage,
    Vote,
    EndPoll,
    ShowPoll,
    // The conversation's chat.
    LoadMessages,
    Send,
    CreatePoll,
    SendFile,
    MarkRead,
    ShowThread,
    ShowThreads,
    RenameThread,
    ThreadNotifications,
    HidePin,
    Schedule,
    ShowScheduled,
    ChangeScheduled,
    // The conversation.
    OpenConversation,
    StartConversation,
    Favorite,
    Archive,
    Unarchive,
    Notifications,
    ChangeSetting,
    Leave,
    DeleteConversation,
    AddPeople,
    ChangeParticipant,
    ShowParticipants,
    ShowSharedItems,
    BreakoutRooms,
    JoinRoom,
    AskForHelp,
    // Calls.
    JoinCall,
    EndCallForEveryone,
    // Files.
    Download,
    OpenFile,
    SaveFile,
    Play,
    // The account.
    /// Setting the status itself (online, away, ...).
    SetPresence,
    /// Setting the status message.
    SetStatus,
    ClearStatus,
    Search,
    ChangePreference,
    SignIn,
}

/// What it is about, for the words of a refusal or of something gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Message,
    Chat,
    Conversation,
    Call,
    File,
    Account,
}

impl Action {
    fn scope(self) -> Scope {
        use Action::*;
        match self {
            React | Edit | Delete | Pin | Unpin | Remind | MarkUnread | ShowMessage | Vote | EndPoll | ShowPoll => Scope::Message,
            LoadMessages | Send | CreatePoll | SendFile | MarkRead | ShowThread | ShowThreads | RenameThread | ThreadNotifications | HidePin | Schedule | ShowScheduled | ChangeScheduled => Scope::Chat,
            OpenConversation | StartConversation | Favorite | Archive | Unarchive | Notifications | ChangeSetting | Leave | DeleteConversation | AddPeople
            | ChangeParticipant | ShowParticipants | ShowSharedItems | BreakoutRooms | JoinRoom | AskForHelp => Scope::Conversation,
            JoinCall | EndCallForEveryone => Scope::Call,
            Download | OpenFile | SaveFile | Play => Scope::File,
            SetPresence | SetStatus | ClearStatus | Search | ChangePreference | SignIn => Scope::Account,
        }
    }

    /// What failed, as the sentence begins.
    pub fn failed(self) -> &'static str {
        use Action::*;
        // Translators: what failed, at the start of a sentence that goes on to say why ("Cannot add the reaction: the
        // server cannot be reached.").
        match self {
            React => tr("Cannot change the reaction"),
            Edit => tr("The edit was not saved"),
            Delete => tr("Cannot delete the message"),
            Pin => tr("Cannot pin the message"),
            Unpin => tr("Cannot unpin the message"),
            Remind => tr("Cannot set the reminder"),
            MarkUnread => tr("Cannot mark as unread"),
            ShowMessage => tr("Cannot show the message"),
            Vote => tr("Cannot vote"),
            EndPoll => tr("Cannot end the poll"),
            ShowPoll => tr("Cannot show the poll"),
            LoadMessages => tr("Cannot load the messages"),
            Send => tr("The message was not sent"),
            CreatePoll => tr("Cannot create the poll"),
            SendFile => tr("The file was not sent"),
            MarkRead => tr("Cannot mark as read"),
            ShowThread => tr("Cannot show the thread"),
            ShowThreads => tr("Cannot show the threads"),
            RenameThread => tr("Cannot rename the thread"),
            // Translators: a failure's start: following a thread, or changing how it notifies.
            ThreadNotifications => tr("Cannot change the thread's notifications"),
            HidePin => tr("Cannot hide the pinned message"),
            Schedule => tr("Cannot schedule the message"),
            ShowScheduled => tr("Cannot show the scheduled messages"),
            ChangeScheduled => tr("Cannot change the scheduled message"),
            OpenConversation => tr("Cannot open the conversation"),
            StartConversation => tr("Cannot start the conversation"),
            Favorite => tr("Cannot change Favorite"),
            Archive => tr("Cannot archive"),
            Unarchive => tr("Cannot unarchive"),
            Notifications => tr("Cannot change the notifications"),
            ChangeSetting => tr("Cannot change this setting"),
            Leave => tr("Cannot leave the conversation"),
            DeleteConversation => tr("Cannot delete the conversation"),
            AddPeople => tr("Cannot add people"),
            ChangeParticipant => tr("Cannot change the participant"),
            ShowParticipants => tr("Cannot show the participants"),
            ShowSharedItems => tr("Cannot show the shared items"),
            BreakoutRooms => tr("Cannot change the breakout rooms"),
            JoinRoom => tr("Cannot join the room"),
            AskForHelp => tr("Cannot ask for help"),
            JoinCall => tr("Cannot join the call"),
            EndCallForEveryone => tr("Cannot end the call for everyone"),
            Download => tr("Cannot download the file"),
            OpenFile => tr("Cannot open the file"),
            SaveFile => tr("Cannot save the file"),
            Play => tr("Cannot play the file"),
            SetPresence => tr("Cannot set the status"),
            SetStatus => tr("Cannot set the status message"),
            ClearStatus => tr("Cannot clear the status message"),
            Search => tr("Cannot search"),
            ChangePreference => tr("Cannot change this setting"),
            SignIn => tr("Cannot sign in"),
        }
    }

    /// What failed, naming what it was done to ("Cannot open “a.pdf”", "Cannot add Anna"); [`Action::failed`] where
    /// the action names nothing.
    pub fn failed_on(self, name: &str) -> String {
        use Action::*;
        // Translators: what failed, at the start of a sentence that goes on to say why ("Cannot open “a.pdf”: the
        // server cannot be reached."). {name} is a file's name, or a person's for adding them.
        let text = match self {
            Download => tr("Cannot download “{name}”"),
            OpenFile => tr("Cannot open “{name}”"),
            SaveFile => tr("Cannot save “{name}”"),
            Play => tr("Cannot play “{name}”"),
            AddPeople => tr("Cannot add {name}"),
            _ => return self.failed().to_string(),
        };
        fill(text, &[("name", &name)])
    }
}

/// What kind of failure an error is, as the apps and drivers tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The server cannot be reached: the network, the name, a refused connection.
    Unreachable,
    /// The server did not answer in time.
    Timeout,
    /// The server's certificate is not trusted (the app asks the person about it).
    Certificate,
    /// The credential was refused: the account needs signing in again.
    SignedOut,
    /// 403: not allowed here (the permissions changed, or the conversation is read-only).
    Forbidden,
    /// 404: gone from the server.
    NotFound,
    /// The server has no such endpoint: the app that serves it is off or older (`talk_api::Error::NotOffered`).
    NotOffered,
    /// 409: it changed on the server meanwhile.
    Conflict,
    /// 412: the conversation's lobby holds the person back.
    Lobby,
    /// 413: too large for the server.
    TooLarge,
    /// 423: locked on the server.
    Locked,
    /// 429: too many requests.
    TooMany,
    /// 503: the server is in maintenance.
    Maintenance,
    /// 507: no space left in the person's storage.
    NoSpace,
    /// Another 5xx: the server failed.
    ServerError,
    /// 400 for Talk's `age`: an edit after a day.
    TooOld,
    /// Another 400, or a status nothing here expects: the server did not take it.
    Refused,
    /// The server's answer could not be read.
    Unreadable,
    /// Reading or writing on this computer failed.
    Local(std::io::ErrorKind),
    /// Not a server address.
    Address,
    /// No app on this computer opens the file (the app's own finding; never the server's answer).
    NoApp,
}

impl Kind {
    pub fn of(error: &talk_api::Error) -> Self {
        use talk_api::Error;
        match error {
            Error::Network(error) if error.is_timeout() => Kind::Timeout,
            Error::Network(_) => Kind::Unreachable,
            Error::UntrustedCertificate(_) => Kind::Certificate,
            Error::Unauthorized { .. } | Error::SignedOut { .. } => Kind::SignedOut,
            Error::PasswordNeeded { .. } => Kind::Refused,
            Error::Protocol { .. } => Kind::Unreadable,
            // A download the server stopped sending.
            Error::Local { source, .. } if source.kind() == std::io::ErrorKind::TimedOut => Kind::Timeout,
            Error::Local { source, .. } => Kind::Local(source.kind()),
            Error::Address(_) => Kind::Address,
            Error::NotOffered { .. } => Kind::NotOffered,
            Error::Status { status, message, .. } => Kind::of_status(*status, message.as_deref()),
        }
    }

    /// The kind of an answer with `status`, and Talk's `message` with it (`age` for an edit after a day).
    pub fn of_status(status: u16, message: Option<&str>) -> Self {
        match status {
            400 if message == Some("age") => Kind::TooOld,
            401 => Kind::SignedOut,
            403 => Kind::Forbidden,
            404 | 410 => Kind::NotFound,
            408 | 425 | 504 => Kind::Timeout,
            409 => Kind::Conflict,
            412 => Kind::Lobby,
            413 => Kind::TooLarge,
            423 => Kind::Locked,
            429 => Kind::TooMany,
            503 => Kind::Maintenance,
            507 => Kind::NoSpace,
            500..=599 => Kind::ServerError,
            _ => Kind::Refused,
        }
    }

    /// A failure of the connection, which is over once the server answers again.
    pub fn is_connection(self) -> bool {
        matches!(self, Kind::Unreachable | Kind::Timeout)
    }

    /// The server refused it for what the person may do there now: the conversation is fetched again, as its
    /// permissions, its read-only state or its lobby changed.
    pub fn is_refusal(self) -> bool {
        matches!(self, Kind::Forbidden | Kind::Lobby)
    }
}

/// A failure, as the drivers keep it: its words, and its kind where it came from the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub text: String,
    pub kind: Option<Kind>,
}

impl Failure {
    /// `action` failed with `error`: its sentence, and the technical reason in the log.
    pub fn of(action: Action, error: &talk_api::Error) -> Self {
        Failure { text: say(action, error), kind: Some(Kind::of(error)) }
    }
}

/// Words that are already the person's (a driver's own: "The message was sent already").
impl From<String> for Failure {
    fn from(text: String) -> Self {
        Failure { text, kind: None }
    }
}

/// The sentence for `action` failing with `error`; the technical reason goes to the log.
pub fn say(action: Action, error: &talk_api::Error) -> String {
    log(action, error);
    sentence(action, Kind::of(error), prose(error))
}

/// Why `action` failed, alone, as a fragment to follow words that name what failed ("Not sent: {why}"); the
/// technical reason goes to the log.
pub fn why(action: Action, error: &talk_api::Error) -> String {
    log(action, error);
    reason(action, Kind::of(error), prose(error)).0
}

/// The sentence for `action` done to something named, a file or a person ("Cannot open “a.pdf”: the server cannot be
/// reached. Try again when the connection is back."); the technical reason goes to the log.
pub fn say_on(action: Action, name: &str, error: &talk_api::Error) -> String {
    log(action, error);
    if action == Action::AddPeople {
        if let Some(why) = not_added(error) {
            return fill(tr("{failed}: {why}."), &[("failed", &action.failed_on(name)), ("why", &why)]);
        }
    }
    named(action, name, Kind::of(error), prose(error))
}

/// The sentence for `action` failing, where only the failure's kind is known: a failure the app found itself, or one
/// that crossed to another language without the server's answer (the Mac's bridge). The app logs its technical reason.
pub fn said(action: Action, kind: Kind) -> String {
    sentence(action, kind, None)
}

/// What failed and why, for a reason already in words ([`why`]): "The edit was not saved: you cannot edit this
/// message."
pub fn because(action: Action, why: &str) -> String {
    let why = why.trim_end_matches('.');
    fill(tr("{failed}: {why}."), &[("failed", &action.failed()), ("why", &why)])
}

/// The sentence for `action` done to something named, for a failure the app found itself (no app opens the file, the
/// disk refused it); the app logs its technical reason.
pub fn said_on(action: Action, name: &str, kind: Kind) -> String {
    named(action, name, kind, None)
}

/// Why `action` failed, in a sentence or two without what failed, for a place whose title already says that (the
/// player's "Cannot Play"): "The server cannot be reached. Try again when the connection is back."
pub fn plainly(action: Action, kind: Kind) -> String {
    let (why, _) = reason(action, kind, None);
    let first = format!("{}.", capitalized(&why));
    match then_for(action, kind) {
        Some(then) => format!("{first} {then}"),
        None => first,
    }
}

/// Why `error` happened, in a sentence or two of its own, for words that already say what failed before it ("“a.pdf”
/// could not be downloaded. The server cannot be reached. Try again when the connection is back."); the technical
/// reason goes to the log.
pub fn briefly(error: &talk_api::Error) -> String {
    log::warn!("failed: {}", redact(&error.to_string()));
    let kind = Kind::of(error);
    let why = prose(error).map(|prose| prose.trim_end_matches('.')).unwrap_or_else(|| general(kind));
    let first = format!("{}.", capitalized(why));
    match then(kind) {
        Some(then) => format!("{first} {then}"),
        None => first,
    }
}

/// The technical reason, for the log: never shown to the person, and any address in it cut to its host.
pub fn log(action: Action, error: &talk_api::Error) {
    log::warn!("{action:?} failed: {}", redact(&error.to_string()));
}

/// Talk's own words for a refusal, where they are words a person reads (a password the policy refuses), not a
/// code (`age`, `message`) or the status's name (`Not found`).
fn prose(error: &talk_api::Error) -> Option<&str> {
    let text = error.server_message().filter(|_| error.status() == Some(400))?;
    (text.contains(' ') && text.ends_with('.')).then_some(text)
}

fn sentence(action: Action, kind: Kind, prose: Option<&str>) -> String {
    worded(action, action.failed().to_string(), kind, prose)
}

fn named(action: Action, name: &str, kind: Kind, prose: Option<&str>) -> String {
    worded(action, action.failed_on(name), kind, prose)
}

/// The sentence, with what failed in `failed`.
fn worded(action: Action, failed: String, kind: Kind, prose: Option<&str>) -> String {
    if action == Action::Send && kind.is_connection() {
        // The outbox sends it by itself once the server answers.
        // Translators: a message could not leave yet; {why} says why ("the server cannot be reached").
        return fill(tr("The message was not sent yet: {why}. It will be sent when the connection is back."), &[("why", &general(kind))]);
    }
    let (why, alone) = reason(action, kind, prose);
    let first = if alone { capitalized(&why) } else { fill(tr("{failed}: {why}."), &[("failed", &failed), ("why", &why)]) };
    let first = if alone && !first.ends_with('.') { format!("{first}.") } else { first };
    match then_for(action, kind) {
        Some(then) => format!("{first} {then}"),
        None => first,
    }
}

/// Why, as a fragment, and whether it says enough alone (without what failed before it).
fn reason(action: Action, kind: Kind, prose: Option<&str>) -> (String, bool) {
    if let Some(own) = particular(action, kind) {
        return (own.to_string(), false);
    }
    if let Some(own) = specific(action, kind) {
        return (own.to_string(), true);
    }
    if let Some(prose) = prose {
        return (prose.trim_end_matches('.').to_string(), false);
    }
    (general(kind).to_string(), false)
}

/// Reasons for what the person tried that follow what failed ("Cannot save “a.pdf”: that folder cannot be written
/// to.").
fn particular(action: Action, kind: Kind) -> Option<&'static str> {
    use std::io::ErrorKind;
    // Translators: why something failed, after what failed and a colon ("Cannot save “a.pdf”: that folder cannot be
    // written to.").
    Some(match (kind, action) {
        (Kind::Local(ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem), Action::SaveFile) => tr("that folder cannot be written to"),
        (Kind::Forbidden, Action::AddPeople) => tr("only moderators can add people here"),
        (Kind::NotFound, Action::AddPeople) => tr("they cannot be found on the server"),
        (Kind::NotOffered, Action::SetPresence | Action::SetStatus | Action::ClearStatus) => tr("this server does not offer statuses"),
        _ => return None,
    })
}

/// Why the server did not add someone, where Talk names it: a refusal comes with a key (`ban`, `reach-remote`).
fn not_added(error: &talk_api::Error) -> Option<&'static str> {
    let talk_api::Error::Status { message: Some(key), .. } = error else { return None };
    // Translators: why the server did not add a person to a conversation, after "Cannot add Anna:".
    Some(match key.as_str() {
        "ban" => tr("they are banned from this conversation"),
        "cloud-id" => tr("that is not a user of another server"),
        "federation" => tr("this server does not invite users of other servers"),
        "outgoing" => tr("this server does not send invitations to other servers"),
        "trusted-servers" => tr("their server is not among this server's trusted servers"),
        "reach-remote" => tr("their server did not take the invitation"),
        "sip" => tr("this conversation cannot call phone numbers"),
        "room-type" => tr("this kind of conversation takes no one else"),
        _ => return None,
    })
}

/// Reasons that say it all, for what the person tried.
fn specific(action: Action, kind: Kind) -> Option<&'static str> {
    use Action::*;
    let scope = action.scope();
    // Translators: why something failed, as the whole of a sentence (its first letter made a capital where it
    // begins one): what the person cannot do, or what is gone.
    Some(match (kind, action, scope) {
        (Kind::Forbidden, React, _) => tr("you cannot react in this conversation"),
        (Kind::Forbidden, Send | CreatePoll | SendFile | Schedule | ChangeScheduled | Vote, _) => tr("you cannot write in this conversation"),
        (Kind::Forbidden, Edit, _) => tr("you cannot edit this message"),
        (Kind::Forbidden, Delete, _) => tr("you cannot delete this message"),
        (Kind::Forbidden, Pin | Unpin | HidePin, _) => tr("only moderators can pin messages here"),
        (Kind::Forbidden, EndPoll, _) => tr("only the poll's author and moderators can end it"),
        (Kind::Forbidden, JoinCall, _) => tr("you cannot join calls in this conversation"),
        (Kind::Forbidden, EndCallForEveryone, _) => tr("only moderators can end the call for everyone"),
        (Kind::Forbidden, _, Scope::Conversation) => tr("only moderators can change this"),
        (Kind::NotFound, _, Scope::Message) => tr("this message was deleted"),
        (Kind::NotFound, _, Scope::Chat | Scope::Conversation | Scope::Call) => tr("this conversation is gone"),
        (Kind::NotFound, _, Scope::File) => tr("the file is no longer on the server"),
        (Kind::TooOld, Edit, _) => tr("Talk lets a message be edited for a day only"),
        (Kind::Refused, Delete, _) => tr("the message is too old to delete"),
        (Kind::Refused, React, _) => tr("this message cannot have reactions"),
        (Kind::Lobby, _, _) => crate::allowed::lobby(),
        (Kind::TooLarge, _, _) => tr("the file is too large for the server"),
        (Kind::NoSpace, _, _) => tr("your storage on the server is full"),
        (Kind::SignedOut, _, _) => tr("the account needs to sign in again"),
        _ => return None,
    })
}

/// Why, for a kind, whatever was tried.
fn general(kind: Kind) -> &'static str {
    // Translators: why something failed, after what failed and a colon ("Cannot vote: the server cannot be
    // reached.").
    match kind {
        Kind::Unreachable => tr("the server cannot be reached"),
        Kind::Timeout => tr("the server did not answer in time"),
        Kind::Certificate => tr("the server's certificate is not trusted"),
        Kind::Forbidden => tr("you are not allowed to do that here"),
        Kind::NotFound => tr("it is no longer on the server"),
        Kind::NotOffered => tr("this server does not offer it"),
        Kind::Conflict => tr("it changed on the server meanwhile"),
        Kind::Locked => tr("it is locked on the server"),
        Kind::TooMany => tr("the server has had too many requests"),
        Kind::Maintenance => tr("the server is in maintenance"),
        Kind::ServerError => tr("the server had a problem"),
        Kind::Unreadable => tr("the server's answer could not be read"),
        Kind::Local(std::io::ErrorKind::NotFound) => tr("the file is not on this computer any more"),
        Kind::Local(std::io::ErrorKind::PermissionDenied) => tr("this computer does not allow it"),
        Kind::Local(std::io::ErrorKind::StorageFull) => tr("the disk is full"),
        Kind::Local(_) => tr("it could not be read or written on this computer"),
        Kind::Address => tr("that is not a server address"),
        Kind::NoApp => tr("no app on this computer opens it"),
        Kind::TooOld | Kind::Refused => tr("the server did not accept it"),
        // Said alone (`specific`), but a fragment all the same where asked for one.
        Kind::SignedOut => tr("the account needs to sign in again"),
        Kind::Lobby => crate::allowed::lobby(),
        Kind::TooLarge => tr("the file is too large for the server"),
        Kind::NoSpace => tr("your storage on the server is full"),
    }
}

/// Why the system does not trust a server's certificate, as a fragment after "This system does not trust the
/// certificate of cloud.example.org:".
pub fn distrust(problem: talk_api::tls::Distrust, host: &str) -> String {
    use talk_api::tls::Distrust;
    // Translators: why the system does not trust a server's certificate, after "This system does not trust the
    // certificate of cloud.example.org:".
    let text = match problem {
        Distrust::UnknownIssuer => tr("it is not issued by an authority this system trusts"),
        Distrust::Expired => tr("it has expired"),
        Distrust::NotValidYet => tr("it is not valid yet"),
        // Translators: {host} is the server's name (cloud.example.org).
        Distrust::NotForHost => tr("it is not made for {host}"),
        Distrust::Revoked => tr("it was revoked"),
        Distrust::BadSignature => tr("its signature is wrong"),
        Distrust::AuthorityAsServer => tr("it is an authority's certificate, used as the server's own"),
        Distrust::Unchecked => tr("the system cannot check it"),
    };
    fill(text, &[("host", &host)])
}

/// What to do after `action` failed, where something helps.
fn then_for(action: Action, kind: Kind) -> Option<&'static str> {
    match (action, kind) {
        // Translators: what to do after a file could not be saved where the person chose.
        (Action::SaveFile, Kind::Local(std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem | std::io::ErrorKind::StorageFull)) => Some(tr("Choose another folder.")),
        _ => then(kind),
    }
}

/// What to do, where something helps.
fn then(kind: Kind) -> Option<&'static str> {
    // Translators: what to do after something failed, the sentence after the one that says what failed.
    Some(match kind {
        Kind::Unreachable => tr("Try again when the connection is back."),
        Kind::Timeout | Kind::Conflict => tr("Try again in a moment."),
        Kind::TooMany => tr("Try again in a minute."),
        Kind::Maintenance | Kind::ServerError | Kind::Locked | Kind::Unreadable => tr("Try again later."),
        _ => return None,
    })
}

/// The first letter a capital, for a fragment that begins a sentence.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `text` with every address in it cut to its scheme and host: a path or a query may carry a conversation's token,
/// a file's name or a credential.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("://") {
        let scheme_start = rest[..start].rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')).map_or(0, |index| index + 1);
        let after = &rest[start + 3..];
        let end = after.find(|c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | '>')).unwrap_or(after.len());
        let address = &after[..end];
        // The host, without anything before an `@` (a user and password).
        let authority = address.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("");
        out.push_str(&rest[..scheme_start]);
        out.push_str(&rest[scheme_start..start]);
        out.push_str("://");
        out.push_str(host);
        if address.len() > authority.len() {
            out.push_str("/…");
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(status: u16) -> talk_api::Error {
        talk_api::Error::Status { what: "a test", status, message: None }
    }

    #[test]
    fn a_refused_reaction_says_what_the_person_cannot_do() {
        assert_eq!(say(Action::React, &status(403)), "You cannot react in this conversation.");
        assert_eq!(say(Action::Send, &status(403)), "You cannot write in this conversation.");
        assert_eq!(say(Action::Pin, &status(403)), "Only moderators can pin messages here.");
        assert_eq!(say(Action::ChangeSetting, &status(403)), "Only moderators can change this.");
        assert_eq!(say(Action::Favorite, &status(403)), "Only moderators can change this.");
        assert_eq!(say(Action::Search, &status(403)), "Cannot search: you are not allowed to do that here.");
    }

    #[test]
    fn something_gone_says_what_is_gone() {
        assert_eq!(say(Action::React, &status(404)), "This message was deleted.");
        assert_eq!(say(Action::Edit, &status(404)), "This message was deleted.");
        assert_eq!(say(Action::LoadMessages, &status(404)), "This conversation is gone.");
        assert_eq!(say(Action::Download, &status(404)), "The file is no longer on the server.");
    }

    #[test]
    fn each_status_has_its_words_and_what_to_do() {
        assert_eq!(said(Action::React, Kind::Unreachable), "Cannot change the reaction: the server cannot be reached. Try again when the connection is back.");
        assert_eq!(said(Action::Vote, Kind::Timeout), "Cannot vote: the server did not answer in time. Try again in a moment.");
        assert_eq!(say(Action::SendFile, &status(413)), "The file is too large for the server.");
        assert_eq!(say(Action::SendFile, &status(507)), "Your storage on the server is full.");
        assert_eq!(say(Action::Remind, &status(429)), "Cannot set the reminder: the server has had too many requests. Try again in a minute.");
        assert_eq!(say(Action::Remind, &status(503)), "Cannot set the reminder: the server is in maintenance. Try again later.");
        assert_eq!(say(Action::Remind, &status(502)), "Cannot set the reminder: the server had a problem. Try again later.");
        assert_eq!(say(Action::Delete, &status(409)), "Cannot delete the message: it changed on the server meanwhile. Try again in a moment.");
        assert_eq!(say(Action::React, &status(412)), "You are waiting in the lobby until a moderator opens the conversation.");
        assert_eq!(say(Action::JoinCall, &status(412)), "You are waiting in the lobby until a moderator opens the conversation.");
        assert_eq!(say(Action::Delete, &status(400)), "The message is too old to delete.");
        assert_eq!(say(Action::React, &status(400)), "This message cannot have reactions.");
        assert_eq!(say(Action::MarkRead, &status(400)), "Cannot mark as read: the server did not accept it.");
        assert_eq!(say(Action::Favorite, &talk_api::Error::Unauthorized { what: "a test" }), "The account needs to sign in again.");
        let age = talk_api::Error::Status { what: "a test", status: 400, message: Some("age".into()) };
        assert_eq!(say(Action::Edit, &age), "Talk lets a message be edited for a day only.");
        assert_eq!(why(Action::Edit, &age), "Talk lets a message be edited for a day only");
        let local = talk_api::Error::Local { what: "reading the file", source: std::io::Error::from(std::io::ErrorKind::NotFound) };
        assert_eq!(say(Action::SendFile, &local), "The file was not sent: the file is not on this computer any more.");
        let protocol = talk_api::Error::Protocol { what: "a test", detail: "expected value at line 1".into() };
        assert_eq!(say(Action::ShowPoll, &protocol), "Cannot show the poll: the server's answer could not be read. Try again later.");
    }

    #[test]
    fn talks_own_words_show_where_they_are_a_persons() {
        let policy = talk_api::Error::Status { what: "a test", status: 400, message: Some("Password needs to be at least 10 characters long.".into()) };
        assert_eq!(say(Action::ChangeSetting, &policy), "Cannot change this setting: Password needs to be at least 10 characters long.");
        let code = talk_api::Error::Status { what: "a test", status: 400, message: Some("message".into()) };
        assert_eq!(say(Action::ChangeSetting, &code), "Cannot change this setting: the server did not accept it.");
        let name = talk_api::Error::Status { what: "a test", status: 404, message: Some("Not found".into()) };
        assert_eq!(say(Action::Leave, &name), "This conversation is gone.");
    }

    #[test]
    fn a_message_waiting_for_the_connection_says_it_will_be_sent() {
        assert_eq!(said(Action::Send, Kind::Unreachable), "The message was not sent yet: the server cannot be reached. It will be sent when the connection is back.");
    }

    #[test]
    fn briefly_says_why_alone() {
        assert_eq!(briefly(&status(403)), "You are not allowed to do that here.");
        assert_eq!(briefly(&status(503)), "The server is in maintenance. Try again later.");
    }

    #[test]
    fn a_fragment_for_a_line_that_names_what_failed() {
        assert_eq!(why(Action::Send, &status(403)), "you cannot write in this conversation");
        assert_eq!(why(Action::SendFile, &status(500)), "the server had a problem");
    }

    #[test]
    fn nothing_technical_reaches_the_sentence() {
        let errors = [
            status(400),
            status(401),
            status(403),
            status(404),
            status(409),
            status(412),
            status(413),
            status(418),
            status(429),
            status(500),
            status(503),
            talk_api::Error::Protocol { what: "the chat", detail: "missing field `ocs` at line 1 column 2".into() },
            talk_api::Error::Address("relative URL without a base".into()),
            talk_api::Error::SignedOut { what: "the chat" },
            talk_api::Error::Local { what: "reading", source: std::io::Error::other("os error 5") },
        ];
        let actions = [Action::React, Action::Send, Action::LoadMessages, Action::JoinCall, Action::Download, Action::SetStatus, Action::AddPeople, Action::OpenFile, Action::SaveFile, Action::Play];
        for error in &errors {
            for action in actions {
                for text in [say(action, error), say_on(action, "file.pdf", error), plainly(action, Kind::of(error))] {
                    for leak in ["4", "5", "http", "error", "Error", "ocs", "the chat", "line 1", "answered", "a test", "`"] {
                        assert!(!text.contains(leak), "{action:?} with {error}: {text:?} has {leak:?}");
                    }
                    assert!(text.ends_with('.'), "{text:?} is a sentence");
                    assert!(text.chars().next().is_some_and(char::is_uppercase), "{text:?} begins with a capital");
                }
                let text = say(action, error);
                for leak in ["4", "5", "http", "error", "Error", "ocs", "the chat", "line 1", "answered", "a test", "`"] {
                    assert!(!text.contains(leak), "{action:?} with {error}: {text:?} has {leak:?}");
                }
                assert!(text.ends_with('.'), "{text:?} is a sentence");
                assert!(text.chars().next().is_some_and(char::is_uppercase), "{text:?} begins with a capital");
            }
        }
    }

    #[test]
    fn files_and_people_are_named() {
        let offline = talk_api::Error::Status { what: "a test", status: 503, message: None };
        assert_eq!(say_on(Action::OpenFile, "a.pdf", &offline), "Cannot open “a.pdf”: the server is in maintenance. Try again later.");
        assert_eq!(said_on(Action::OpenFile, "a.pdf", Kind::Unreachable), "Cannot open “a.pdf”: the server cannot be reached. Try again when the connection is back.");
        assert_eq!(say_on(Action::OpenFile, "a.pdf", &status(404)), "The file is no longer on the server.");
        assert_eq!(said_on(Action::OpenFile, "a.xyz", Kind::NoApp), "Cannot open “a.xyz”: no app on this computer opens it.");
        let denied = talk_api::Error::Local { what: "writing the file", source: std::io::Error::from(std::io::ErrorKind::PermissionDenied) };
        assert_eq!(say_on(Action::SaveFile, "a.pdf", &denied), "Cannot save “a.pdf”: that folder cannot be written to. Choose another folder.");
        let full = talk_api::Error::Local { what: "writing the file", source: std::io::Error::from(std::io::ErrorKind::StorageFull) };
        assert_eq!(say_on(Action::SaveFile, "a.pdf", &full), "Cannot save “a.pdf”: the disk is full. Choose another folder.");
        assert_eq!(say_on(Action::Download, "a.pdf", &status(507)), "Your storage on the server is full.");
        assert_eq!(say_on(Action::Send, "a.pdf", &status(500)), "The message was not sent: the server had a problem. Try again later.", "an action that names nothing");
    }

    #[test]
    fn someone_not_added_says_why_in_words() {
        let refused = |key: &str| talk_api::Error::Status { what: "a test", status: 400, message: Some(key.into()) };
        assert_eq!(say_on(Action::AddPeople, "Anna", &refused("ban")), "Cannot add Anna: they are banned from this conversation.");
        assert_eq!(say_on(Action::AddPeople, "Anna", &refused("reach-remote")), "Cannot add Anna: their server did not take the invitation.");
        assert_eq!(say_on(Action::AddPeople, "Anna", &refused("something-new")), "Cannot add Anna: the server did not accept it.");
        assert_eq!(say_on(Action::AddPeople, "Anna", &status(403)), "Cannot add Anna: only moderators can add people here.");
        assert_eq!(say_on(Action::AddPeople, "Anna", &status(404)), "Cannot add Anna: they cannot be found on the server.");
        assert_eq!(say_on(Action::AddPeople, "Anna", &status(412)), "You are waiting in the lobby until a moderator opens the conversation.");
    }

    #[test]
    fn plainly_for_a_title_that_says_what_failed() {
        assert_eq!(plainly(Action::Play, Kind::Unreachable), "The server cannot be reached. Try again when the connection is back.");
        assert_eq!(plainly(Action::Play, Kind::NotFound), "The file is no longer on the server.");
        assert_eq!(plainly(Action::Play, Kind::Local(std::io::ErrorKind::StorageFull)), "The disk is full.");
    }

    #[test]
    fn a_certificates_problem_in_words() {
        use talk_api::tls::Distrust;
        assert_eq!(distrust(Distrust::NotForHost, "cloud.example.org"), "it is not made for cloud.example.org");
        assert_eq!(distrust(Distrust::UnknownIssuer, "x"), "it is not issued by an authority this system trusts");
    }

    #[test]
    fn the_log_has_no_address_past_its_host() {
        let text = "cannot reach the server: error sending request for url (https://cloud.example.com/ocs/v2.php/apps/spreed/api/v1/chat/abc123?lookIntoFuture=1)";
        assert_eq!(redact(text), "cannot reach the server: error sending request for url (https://cloud.example.com/…)");
        assert_eq!(redact("http://user:secret@host:8080/x and https://other"), "http://host:8080/… and https://other");
        assert_eq!(redact("no address here"), "no address here");
    }

    #[test]
    fn a_kind_alone_or_a_reason_alone_makes_the_same_sentence() {
        assert_eq!(said(Action::Remind, Kind::of_status(503, None)), say(Action::Remind, &status(503)));
        assert_eq!(Kind::of_status(400, Some("age")), Kind::TooOld);
        assert_eq!(said(Action::Favorite, Kind::Forbidden), "Only moderators can change this.");
        assert_eq!(because(Action::Edit, "you cannot edit this message"), "The edit was not saved: you cannot edit this message.");
        assert_eq!(because(Action::Edit, "Talk lets a message be edited for a day only."), "The edit was not saved: Talk lets a message be edited for a day only.");
    }

    #[test]
    fn refusals_fetch_the_conversation_and_connection_failures_pass() {
        assert!(Kind::of(&status(403)).is_refusal());
        assert!(Kind::of(&status(412)).is_refusal());
        assert!(!Kind::of(&status(404)).is_refusal());
        assert!(Kind::Unreachable.is_connection() && Kind::Timeout.is_connection());
        assert!(!Kind::of(&status(503)).is_connection(), "maintenance is the banner's, and an answer");
    }
}
