//! Failures in words for the Mac (`vox_core::failure`; SPEC.md, "Errors in words"): Swift names what the person
//! tried ([`Attempt`]) and hands over the bridge's error, and the core makes the sentence, so the Mac says what Linux
//! says. A failure Swift found itself (a file that cannot be written) is a [`FailureKind`] of its own.

use vox_core::failure::{self, Action, Kind};

use crate::BridgeError;

/// What the person tried, as the Mac words a failure of it (`vox_core::failure::Action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Attempt {
    React,
    OpenConversation,
    StartConversation,
    Send,
    SendFile,
    Edit,
    Schedule,
    Remind,
    Download,
    OpenFile,
    SaveFile,
    Favorite,
    Archive,
    Unarchive,
    MarkRead,
    MarkUnread,
    Notifications,
    Leave,
    Search,
    /// Setting the status itself (online, away, ...).
    SetPresence,
    SetStatus,
    ClearStatus,
    SignIn,
    /// A setting of the account's in Talk (Settings: Share Read Status, Unarchive on New Messages).
    ChangeSetting,
}

impl From<Attempt> for Action {
    fn from(attempt: Attempt) -> Self {
        match attempt {
            Attempt::React => Action::React,
            Attempt::OpenConversation => Action::OpenConversation,
            Attempt::StartConversation => Action::StartConversation,
            Attempt::Send => Action::Send,
            Attempt::SendFile => Action::SendFile,
            Attempt::Edit => Action::Edit,
            Attempt::Schedule => Action::Schedule,
            Attempt::Remind => Action::Remind,
            Attempt::Download => Action::Download,
            Attempt::OpenFile => Action::OpenFile,
            Attempt::SaveFile => Action::SaveFile,
            Attempt::Favorite => Action::Favorite,
            Attempt::Archive => Action::Archive,
            Attempt::Unarchive => Action::Unarchive,
            Attempt::MarkRead => Action::MarkRead,
            Attempt::MarkUnread => Action::MarkUnread,
            Attempt::Notifications => Action::Notifications,
            Attempt::Leave => Action::Leave,
            Attempt::Search => Action::Search,
            Attempt::SetPresence => Action::SetPresence,
            Attempt::SetStatus => Action::SetStatus,
            Attempt::ClearStatus => Action::ClearStatus,
            Attempt::SignIn => Action::SignIn,
            Attempt::ChangeSetting => Action::ChangePreference,
        }
    }
}

/// What kind of failure an error is (`vox_core::failure::Kind`), as [`BridgeError::Failed`] carries it to Swift and
/// Swift hands it back with what was tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FailureKind {
    Unreachable,
    Timeout,
    Certificate,
    SignedOut,
    Forbidden,
    NotFound,
    /// The server does not offer it: the app that serves it is off or older.
    NotOffered,
    Conflict,
    Lobby,
    TooLarge,
    Locked,
    TooMany,
    Maintenance,
    NoSpace,
    ServerError,
    TooOld,
    Refused,
    Unreadable,
    /// The file is not on this computer any more.
    LocalMissing,
    /// This computer does not allow it (a folder that cannot be written to).
    LocalDenied,
    /// The disk is full.
    LocalFull,
    /// Something else on this computer could not be read or written.
    Local,
    Address,
    NoApp,
}

impl From<Kind> for FailureKind {
    fn from(kind: Kind) -> Self {
        use std::io::ErrorKind;
        match kind {
            Kind::Unreachable => Self::Unreachable,
            Kind::Timeout => Self::Timeout,
            Kind::Certificate => Self::Certificate,
            Kind::SignedOut => Self::SignedOut,
            Kind::Forbidden => Self::Forbidden,
            Kind::NotFound => Self::NotFound,
            Kind::NotOffered => Self::NotOffered,
            Kind::Conflict => Self::Conflict,
            Kind::Lobby => Self::Lobby,
            Kind::TooLarge => Self::TooLarge,
            Kind::Locked => Self::Locked,
            Kind::TooMany => Self::TooMany,
            Kind::Maintenance => Self::Maintenance,
            Kind::NoSpace => Self::NoSpace,
            Kind::ServerError => Self::ServerError,
            Kind::TooOld => Self::TooOld,
            Kind::Refused => Self::Refused,
            Kind::Unreadable => Self::Unreadable,
            Kind::Local(ErrorKind::NotFound) => Self::LocalMissing,
            Kind::Local(ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) => Self::LocalDenied,
            Kind::Local(ErrorKind::StorageFull) => Self::LocalFull,
            Kind::Local(_) => Self::Local,
            Kind::Address => Self::Address,
            Kind::NoApp => Self::NoApp,
        }
    }
}

impl From<FailureKind> for Kind {
    fn from(kind: FailureKind) -> Self {
        use std::io::ErrorKind;
        match kind {
            FailureKind::Unreachable => Kind::Unreachable,
            FailureKind::Timeout => Kind::Timeout,
            FailureKind::Certificate => Kind::Certificate,
            FailureKind::SignedOut => Kind::SignedOut,
            FailureKind::Forbidden => Kind::Forbidden,
            FailureKind::NotFound => Kind::NotFound,
            FailureKind::NotOffered => Kind::NotOffered,
            FailureKind::Conflict => Kind::Conflict,
            FailureKind::Lobby => Kind::Lobby,
            FailureKind::TooLarge => Kind::TooLarge,
            FailureKind::Locked => Kind::Locked,
            FailureKind::TooMany => Kind::TooMany,
            FailureKind::Maintenance => Kind::Maintenance,
            FailureKind::NoSpace => Kind::NoSpace,
            FailureKind::ServerError => Kind::ServerError,
            FailureKind::TooOld => Kind::TooOld,
            FailureKind::Refused => Kind::Refused,
            FailureKind::Unreadable => Kind::Unreadable,
            FailureKind::LocalMissing => Kind::Local(ErrorKind::NotFound),
            FailureKind::LocalDenied => Kind::Local(ErrorKind::PermissionDenied),
            FailureKind::LocalFull => Kind::Local(ErrorKind::StorageFull),
            FailureKind::Local => Kind::Local(ErrorKind::Other),
            FailureKind::Address => Kind::Address,
            FailureKind::NoApp => Kind::NoApp,
        }
    }
}

/// A request's failure already in the core's words, for a call whose failure the core words itself: the whole
/// sentence for `action`, with Talk's own reason where it gives one (a password its policy refuses), in
/// [`BridgeError::Failed`]'s `reason`, which Swift shows as the error's `localizedDescription` ([`error_words`]).
pub(crate) fn worded(action: Action, error: talk_api::Error) -> BridgeError {
    BridgeError::Failed { kind: Kind::of(&error).into(), reason: failure::say(action, &error) }
}

/// [`worded`] for something named, a person: "Cannot add Anna: they are banned from this conversation."
pub(crate) fn worded_on(action: Action, name: &str, error: talk_api::Error) -> BridgeError {
    BridgeError::Failed { kind: Kind::of(&error).into(), reason: failure::say_on(action, name, &error) }
}

/// The core's kind for a bridge error; none for the sign-in's own failures, which have sentences of their own.
fn kind_of(error: &BridgeError) -> Option<Kind> {
    Some(match error {
        BridgeError::NotAnAddress { .. } => Kind::Address,
        // An empty reason is a call that did not answer in time.
        BridgeError::Unreachable { reason } if reason.is_empty() => Kind::Timeout,
        BridgeError::Unreachable { .. } => Kind::Unreachable,
        BridgeError::UntrustedCertificate { .. } => Kind::Certificate,
        BridgeError::Refused { status } => Kind::of_status(*status, None),
        BridgeError::Maintenance => Kind::Maintenance,
        BridgeError::Failed { kind, .. } => (*kind).into(),
        BridgeError::NotInstalled | BridgeError::TalkNotEnabled | BridgeError::Expired | BridgeError::OtherServer { .. } | BridgeError::Cancelled => {
            return None;
        }
    })
}

/// The sentence for `attempt` failing with `error`, as Linux says it: "Cannot set the reminder: the server cannot be
/// reached. Try again when the connection is back."
#[uniffi::export]
pub fn failure_words(attempt: Attempt, error: BridgeError) -> String {
    match kind_of(&error) {
        Some(kind) => failure::said(attempt.into(), kind),
        None => error_words(error),
    }
}

/// [`failure_words`] for something named, a file or a person: "Cannot save “a.pdf”: that folder cannot be written
/// to. Choose another folder."
#[uniffi::export]
pub fn failure_words_on(attempt: Attempt, name: String, error: BridgeError) -> String {
    match kind_of(&error) {
        Some(kind) => failure::said_on(attempt.into(), &name, kind),
        None => error_words(error),
    }
}

/// What failed and why, for a reason the core already gave in words (an edit the server refused, its `reason`):
/// "The edit was not saved: you cannot edit this message."
#[uniffi::export]
pub fn failure_because(attempt: Attempt, why: String) -> String {
    failure::because(attempt.into(), &why)
}

/// What the person is told for `error` alone, where nothing names what was tried (signing in, a server's status):
/// the core's words, the sign-in's own for its failures. Empty for a call the app cancelled, which says nothing.
#[uniffi::export]
pub fn error_words(error: BridgeError) -> String {
    use vox_core::account::SignInError;
    match error {
        BridgeError::NotInstalled => SignInError::NotInstalled.words(),
        BridgeError::TalkNotEnabled => SignInError::TalkNotEnabled.words(),
        BridgeError::Expired => SignInError::Expired.words(),
        BridgeError::OtherServer { server } => SignInError::OtherServer(server).words(),
        BridgeError::Maintenance => SignInError::Maintenance.words(),
        BridgeError::Cancelled => String::new(),
        // Already the person's words (`vox_core::failure::briefly`), but for a failure the bridge found itself.
        BridgeError::Failed { reason, .. } if !reason.is_empty() => reason,
        other => match kind_of(&other) {
            Some(kind) => failure::plainly(Action::SignIn, kind),
            None => String::new(),
        },
    }
}

/// The connection banner's words (`vox_core::connection::Banner::title`).
#[uniffi::export]
pub fn banner_words(banner: crate::account::Banner) -> String {
    use vox_core::connection::Banner as CoreBanner;
    let banner = match banner {
        crate::account::Banner::Offline => CoreBanner::Offline,
        crate::account::Banner::Unreachable => CoreBanner::Unreachable,
        crate::account::Banner::Maintenance => CoreBanner::Maintenance,
    };
    banner.title().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bridge_error_and_what_was_tried_make_the_cores_sentence() {
        let offline = BridgeError::Unreachable { reason: "connection refused".into() };
        assert_eq!(failure_words(Attempt::Remind, offline.clone()), "Cannot set the reminder: the server cannot be reached. Try again when the connection is back.");
        assert_eq!(failure_words(Attempt::Favorite, BridgeError::Failed { reason: String::new(), kind: FailureKind::Forbidden }), "Only moderators can change this.");
        assert_eq!(failure_words(Attempt::Schedule, BridgeError::Unreachable { reason: String::new() }), "Cannot schedule the message: the server did not answer in time. Try again in a moment.");
        assert_eq!(failure_words_on(Attempt::Download, "a.pdf".into(), offline), "Cannot download “a.pdf”: the server cannot be reached. Try again when the connection is back.");
        assert_eq!(
            failure_words_on(Attempt::SaveFile, "a.pdf".into(), BridgeError::Failed { reason: String::new(), kind: FailureKind::LocalDenied }),
            "Cannot save “a.pdf”: that folder cannot be written to. Choose another folder."
        );
    }

    #[test]
    fn a_talk_error_crosses_with_its_kind() {
        let refused = BridgeError::from(talk_api::Error::Status { what: "a test", status: 403, message: None });
        assert!(matches!(refused, BridgeError::Failed { kind: FailureKind::Forbidden, .. }));
        assert_eq!(failure_words(Attempt::Leave, refused), "Only moderators can change this.");
        let lobby = BridgeError::from(talk_api::Error::Status { what: "a test", status: 412, message: None });
        assert_eq!(failure_words(Attempt::Send, lobby), vox_core::allowed::lobby());
    }

    #[test]
    fn the_sign_ins_failures_keep_their_own_words() {
        assert_eq!(failure_words(Attempt::SignIn, BridgeError::NotInstalled), "The server is not set up yet.");
        assert_eq!(error_words(BridgeError::Expired), "The sign-in in the browser was not finished in time. Sign in again.");
        assert_eq!(error_words(BridgeError::NotAnAddress { reason: "empty host".into() }), "That is not a server address.");
        assert_eq!(error_words(BridgeError::Unreachable { reason: "x".into() }), "The server cannot be reached. Try again when the connection is back.");
        assert!(error_words(BridgeError::Cancelled).is_empty());
    }

    #[test]
    fn a_chip_that_does_not_toggle_says_why() {
        assert_eq!(failure_words(Attempt::React, BridgeError::Failed { reason: String::new(), kind: FailureKind::Forbidden }), "You cannot react in this conversation.");
    }

    #[test]
    fn a_reason_in_words_follows_what_failed() {
        assert_eq!(failure_because(Attempt::Edit, "you cannot edit this message".into()), "The edit was not saved: you cannot edit this message.");
    }

    #[test]
    fn every_kind_goes_there_and_back() {
        for kind in [FailureKind::Unreachable, FailureKind::LocalDenied, FailureKind::LocalFull, FailureKind::LocalMissing, FailureKind::Local, FailureKind::NoApp] {
            assert_eq!(FailureKind::from(Kind::from(kind)), kind);
        }
    }
}
