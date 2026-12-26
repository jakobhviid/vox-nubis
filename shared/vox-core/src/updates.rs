//! When the app fetches the conversation list and the notifications: when Client Push says something changed, where
//! the server has it ([`talk_api::push`]), and on timers. Talk's desktop app does the same: its notifications follow
//! Client Push and are polled every 30 seconds only where the server has none, and its conversation list is polled
//! every 30 seconds either way.
//!
//! **Rules.**
//! - The app fetches both when it starts; the first checks are due an interval later.
//! - The conversation list is fetched every 30 seconds, with Client Push or without: a message in a group, without a
//!   mention, notifies nobody, so only the list shows it.
//! - The notifications are fetched every 30 seconds without Client Push (the server has none, or the connection is
//!   down), and every 15 minutes with it, as push is best effort.
//! - A notification event (one created, processed or dismissed) fetches the notifications alone: their diff names the
//!   conversations a mention, a message in a one-to-one, an invitation, a call or a read elsewhere changed, and the
//!   store fetches those alone (`store::refresh`), so the list keeps its timer. An activity event fetches the
//!   conversation list; file events and apps' own messages fetch nothing. What an event fetches waits a full
//!   interval for its next timed fetch.
//! - Connecting, or connecting again, fetches both at once, for what happened while there was no connection; so
//!   does losing the connection, as polling starts.
//! - While the network is down, both are fetched every 5 minutes at most. When it comes back, both are fetched at
//!   once and Client Push is connected again without waiting out its backoff.
//!
//! [`Schedule`] is these rules as a pure state machine. [`Updates`] drives it with a [`PushListener`] and the clock:
//! the app calls [`Updates::next`] in a loop and fetches what it asks for, and says through [`Network`] whether the
//! network is up.
//!
//! **A push server whose certificate the system does not trust** (on another host than the server, with a
//! certificate of its own) is refused like any other host's: the refused certificate is offered through
//! [`Updates::untrusted_certificate`], once per certificate, for the app to ask about, and polling goes on
//! meanwhile. Trusted, [`Network::connect_again`] connects at once rather than after the backoff.

use std::time::{Duration, Instant};
use talk_api::capabilities::Capabilities;
use std::sync::Arc;
use talk_api::push::{ListenerEvent, PushEvent, PushListener};
use talk_api::{Client, PresentedCertificate};
use tokio::sync::{watch, Notify};

/// How often to fetch the conversation list, and the notifications without Client Push.
pub const POLL_INTERVAL: Duration = Duration::from_secs(30);
/// How often to fetch the notifications with Client Push connected, in case it missed something.
pub const PUSH_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// How often to fetch either while the network is down, at most.
pub const OFFLINE_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// What tells the app to fetch the notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Client Push, connected.
    Push,
    /// A timer.
    Poll,
}

/// What to fetch now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fetch {
    pub conversations: bool,
    pub notifications: bool,
}

impl Fetch {
    pub const BOTH: Fetch = Fetch { conversations: true, notifications: true };
    pub const NOTHING: Fetch = Fetch { conversations: false, notifications: false };
    pub const CONVERSATIONS: Fetch = Fetch { conversations: true, notifications: false };
    pub const NOTIFICATIONS: Fetch = Fetch { conversations: false, notifications: true };

    pub fn any(&self) -> bool {
        self.conversations || self.notifications
    }
}

/// The rules, without a clock or a network: the times come in as arguments.
#[derive(Clone, Debug)]
pub struct Schedule {
    source: Source,
    online: bool,
    conversations_at: Instant,
    notifications_at: Instant,
}

impl Schedule {
    /// Polling until Client Push connects; the first checks an interval from `now`, as the app fetches at start.
    pub fn new(now: Instant) -> Self {
        Self { source: Source::Poll, online: true, conversations_at: now + POLL_INTERVAL, notifications_at: now + POLL_INTERVAL }
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn is_online(&self) -> bool {
        self.online
    }

    /// When the next timed fetch is due.
    pub fn next_check(&self) -> Instant {
        self.conversations_at.min(self.notifications_at)
    }

    fn conversations_interval(&self) -> Duration {
        if self.online {
            POLL_INTERVAL
        } else {
            OFFLINE_INTERVAL
        }
    }

    fn notifications_interval(&self) -> Duration {
        match (self.source, self.online) {
            (Source::Push, true) => PUSH_INTERVAL,
            (Source::Poll, true) => POLL_INTERVAL,
            (_, false) => OFFLINE_INTERVAL,
        }
    }

    /// Marks what is fetched now, so its next timed fetch is an interval later.
    fn fetching(&mut self, fetch: Fetch, now: Instant) -> Fetch {
        if fetch.conversations {
            self.conversations_at = now + self.conversations_interval();
        }
        if fetch.notifications {
            self.notifications_at = now + self.notifications_interval();
        }
        fetch
    }

    /// What is due by `now`.
    pub fn due(&mut self, now: Instant) -> Fetch {
        let due = Fetch { conversations: now >= self.conversations_at, notifications: now >= self.notifications_at };
        self.fetching(due, now)
    }

    /// Client Push connected: both, for what happened before; the notifications slow to the safety interval.
    pub fn push_connected(&mut self, now: Instant) -> Fetch {
        self.source = Source::Push;
        self.fetching(Fetch::BOTH, now)
    }

    /// Client Push failed to connect or dropped. Losing a connection fetches both and starts polling; failing to
    /// connect while polling changes nothing.
    pub fn push_lost(&mut self, now: Instant) -> Fetch {
        if self.source == Source::Poll {
            return Fetch::NOTHING;
        }
        self.source = Source::Poll;
        self.fetching(Fetch::BOTH, now)
    }

    /// What an event from Client Push fetches.
    pub fn push_event(&mut self, event: &PushEvent, now: Instant) -> Fetch {
        let fetch = match event {
            PushEvent::Notification => Fetch::NOTIFICATIONS,
            PushEvent::Activity => Fetch::CONVERSATIONS,
            PushEvent::Files(_) | PushEvent::Custom { .. } => Fetch::NOTHING,
        };
        self.fetching(fetch, now)
    }

    /// The network went down or came back. Coming back fetches both at once; going down slows the timers.
    pub fn set_online(&mut self, online: bool, now: Instant) -> Fetch {
        let was = std::mem::replace(&mut self.online, online);
        match (was, online) {
            (false, true) => self.fetching(Fetch::BOTH, now),
            (true, false) => {
                self.conversations_at = self.conversations_at.max(now + OFFLINE_INTERVAL);
                self.notifications_at = self.notifications_at.max(now + OFFLINE_INTERVAL);
                Fetch::NOTHING
            }
            _ => Fetch::NOTHING,
        }
    }
}

/// Tells [`Updates`] whether the network is up (from the platform's network monitor), and when to connect Client
/// Push again at once. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Network {
    online: watch::Sender<bool>,
    again: Arc<Notify>,
}

impl Network {
    pub fn set_online(&self, online: bool) {
        self.online.send_if_modified(|current| std::mem::replace(current, online) != online);
    }

    /// Connects Client Push again now, without waiting out its backoff: its certificate was just trusted.
    pub fn connect_again(&self) {
        self.again.notify_one();
    }
}

/// Drives a [`Schedule`] with Client Push and the clock. Holds no task of its own: the app calls [`Updates::next`] in
/// a loop (on its async runtime), and it may be cancelled and called again.
pub struct Updates {
    schedule: Schedule,
    listener: Option<PushListener>,
    network: watch::Receiver<bool>,
    network_sender: Network,
    /// Whoever reported the network has gone: the network is taken as up from then on.
    network_gone: bool,
    /// The certificate the push server presented and the system refused, until it connects.
    untrusted: watch::Sender<Option<PresentedCertificate>>,
}

impl Updates {
    /// For an account on a server with these capabilities: with Client Push when the server has it.
    pub fn new(client: Client, capabilities: &Capabilities) -> Self {
        // Said once, as it explains why messages wait for the timers: the server's setting, not this client's.
        if let Some((endpoints, why)) = capabilities.push.as_ref().and_then(|endpoints| endpoints.refusal(&client).map(|why| (endpoints, why))) {
            log::warn!("the server offers Client Push at {}, but {why}: fetching every {} seconds instead", endpoints.websocket, POLL_INTERVAL.as_secs());
        }
        let (sender, network) = watch::channel(true);
        Self {
            schedule: Schedule::new(now()),
            listener: PushListener::new(client, capabilities),
            network,
            network_sender: Network { online: sender, again: Arc::new(Notify::new()) },
            network_gone: false,
            untrusted: watch::channel(None).0,
        }
    }

    /// The push server's certificate while the system refuses it, to ask the person about ([module docs](self)):
    /// it changes when another certificate is refused and back to `None` once Client Push connects.
    pub fn untrusted_certificate(&self) -> watch::Receiver<Option<PresentedCertificate>> {
        self.untrusted.subscribe()
    }

    fn refused(&self, certificate: Option<&PresentedCertificate>) {
        self.untrusted.send_if_modified(|current| {
            let changed = current.as_ref().map(|known| &known.sha256) != certificate.map(|presented| &presented.sha256);
            if changed {
                *current = certificate.cloned();
            }
            changed
        });
    }

    /// Whether the server has Client Push at all.
    pub fn has_push(&self) -> bool {
        self.listener.is_some()
    }

    pub fn source(&self) -> Source {
        self.schedule.source()
    }

    /// Where the app says whether the network is up.
    pub fn network(&self) -> Network {
        self.network_sender.clone()
    }

    /// Waits until something should be fetched, and says what.
    pub async fn next(&mut self) -> Fetch {
        loop {
            let due = self.schedule.due(now());
            if due.any() {
                return due;
            }
            let deadline = tokio::time::Instant::from_std(self.schedule.next_check());
            let listener = self.listener.as_mut();
            let push = async move {
                match listener {
                    Some(listener) => listener.next().await,
                    None => std::future::pending().await,
                }
            };
            let network = &mut self.network;
            let again = self.network_sender.again.clone();
            let woke = tokio::select! {
                _ = tokio::time::sleep_until(deadline) => Woke::Timer,
                _ = again.notified() => Woke::Again,
                changed = network.changed(), if !self.network_gone => match changed {
                    Ok(()) => Woke::Network(Some(*network.borrow_and_update())),
                    Err(_) => Woke::Network(None),
                },
                event = push => Woke::Push(event),
            };
            let fetch = match woke {
                Woke::Timer => Fetch::NOTHING,
                Woke::Again => {
                    if let Some(listener) = self.listener.as_mut() {
                        listener.retry_now();
                    }
                    Fetch::NOTHING
                }
                Woke::Network(Some(online)) => {
                    if online {
                        if let Some(listener) = self.listener.as_mut() {
                            listener.retry_now();
                        }
                    }
                    self.schedule.set_online(online, now())
                }
                Woke::Network(None) => {
                    self.network_gone = true;
                    self.schedule.set_online(true, now())
                }
                Woke::Push(ListenerEvent::Connected) => {
                    self.refused(None);
                    self.schedule.push_connected(now())
                }
                Woke::Push(ListenerEvent::Event(event)) => self.schedule.push_event(&event, now()),
                Woke::Push(ListenerEvent::Lost { error, .. }) => {
                    if let Some(certificate) = error.untrusted_certificate() {
                        self.refused(Some(certificate));
                    }
                    self.schedule.push_lost(now())
                }
            };
            if fetch.any() {
                return fetch;
            }
        }
    }
}

/// What ended a wait in [`Updates::next`].
enum Woke {
    Timer,
    /// Connect Client Push again now ([`Network::connect_again`]).
    Again,
    /// The network went up or down; `None` when nobody reports it any more.
    Network(Option<bool>),
    Push(ListenerEvent),
}

/// Now, on the async runtime's clock (which tests may pause), as a standard instant.
fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

/// How long the open conversation's wait for new messages lasts while its window shows.
pub const CHAT_WAIT_SHOWN: Duration = Duration::from_secs(10);
/// How long it lasts while the window is minimised or hidden.
pub const CHAT_WAIT_HIDDEN: Duration = Duration::from_secs(30);

/// How long each wait for new messages in the open conversation lasts (`Client::wait_for_messages`).
///
/// Talk ends a wait at once for a new message, an edit, a deletion or a reaction taken back, but not for the
/// others reading further: the wait's answer brings the new common read only when it ends. So the read marks on
/// one's own messages follow the others within one wait: 10 seconds while the window shows, 30 (as Talk's own
/// clients wait) while it is minimised or hidden, where nobody sees them. When the window shows again, the wait in
/// flight is given up and one that answers at once catches up.
///
/// A reaction added ends no wait either, and the answer of a wait that ends does not bring it: Talk remembers for
/// 30 seconds that a conversation has nothing newer, and a reaction does not clear that. It reaches every client
/// when that runs out, however long they wait.
#[derive(Clone, Copy, Debug)]
pub struct ChatWait {
    shown: bool,
    catch_up: bool,
}

impl ChatWait {
    pub fn new(shown: bool) -> Self {
        Self { shown, catch_up: false }
    }

    /// The window was shown or hidden. Answers whether the wait in flight should be given up: it was shown again.
    pub fn set_shown(&mut self, shown: bool) -> bool {
        let again = shown && !self.shown;
        self.shown = shown;
        self.catch_up |= again;
        again
    }

    /// How long the next wait lasts: none once after the window showed again, then the wait for how it is.
    pub fn take_next(&mut self) -> Duration {
        if std::mem::take(&mut self.catch_up) {
            Duration::ZERO
        } else if self.shown {
            CHAT_WAIT_SHOWN
        } else {
            CHAT_WAIT_HIDDEN
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_push_both_are_fetched_every_thirty_seconds() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        assert_eq!(schedule.due(start), Fetch::NOTHING, "the app fetched at start");
        assert_eq!(schedule.due(start + Duration::from_secs(29)), Fetch::NOTHING);
        assert_eq!(schedule.due(start + POLL_INTERVAL), Fetch::BOTH);
        assert_eq!(schedule.next_check(), start + POLL_INTERVAL * 2);
        assert_eq!(schedule.source(), Source::Poll);
    }

    #[test]
    fn with_push_notifications_follow_events_and_the_list_keeps_its_timer() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        assert_eq!(schedule.push_connected(start), Fetch::BOTH, "for what happened before");
        assert_eq!(schedule.source(), Source::Push);
        assert_eq!(schedule.due(start + POLL_INTERVAL), Fetch::CONVERSATIONS, "a group message without a mention notifies nobody");
        let event = start + Duration::from_secs(40);
        assert_eq!(schedule.push_event(&PushEvent::Notification, event), Fetch::NOTIFICATIONS, "their diff names the conversations");
        assert_eq!(schedule.push_event(&PushEvent::Activity, event), Fetch::CONVERSATIONS);
        assert_eq!(schedule.due(event + POLL_INTERVAL), Fetch::CONVERSATIONS, "the activity's fetch was the list's");
        assert_eq!(schedule.push_event(&PushEvent::Files(None), event), Fetch::NOTHING);
        assert_eq!(schedule.push_event(&PushEvent::Custom { kind: "app_message".into(), body: None }, event), Fetch::NOTHING);
        assert!(schedule.due(event + PUSH_INTERVAL).notifications, "the safety check");
    }

    #[test]
    fn the_polls_keep_their_intervals() {
        // Notification events, however many, fetch the notifications and leave the list's timer as it was: every 30
        // seconds with Client Push, as a group message without a mention notifies nobody; the notifications' own
        // safety check stays at 15 minutes.
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        schedule.push_connected(start);
        let mut lists = Vec::new();
        let mut notifications = 0;
        for second in 1..=PUSH_INTERVAL.as_secs() {
            let now = start + Duration::from_secs(second);
            if second % 7 == 0 {
                assert_eq!(schedule.push_event(&PushEvent::Notification, now), Fetch::NOTIFICATIONS);
            }
            let due = schedule.due(now);
            if due.conversations {
                lists.push(second);
            }
            notifications += usize::from(due.notifications);
        }
        assert_eq!(lists.len() as u64, PUSH_INTERVAL.as_secs() / POLL_INTERVAL.as_secs());
        assert!(lists.windows(2).all(|pair| pair[1] - pair[0] == POLL_INTERVAL.as_secs()), "{lists:?}");
        assert_eq!(notifications, 0, "the events' fetches moved the safety check past the quarter hour");
        assert!(schedule.due(start + PUSH_INTERVAL + Duration::from_secs(7 * 128)).notifications);
    }

    #[test]
    fn losing_push_fetches_and_polls_and_failing_again_changes_nothing() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        assert_eq!(schedule.push_lost(start), Fetch::NOTHING, "never connected: polling already");
        schedule.push_connected(start);
        let lost = start + Duration::from_secs(100);
        assert_eq!(schedule.push_lost(lost), Fetch::BOTH);
        assert_eq!(schedule.source(), Source::Poll);
        assert_eq!(schedule.due(lost + POLL_INTERVAL), Fetch::BOTH, "notifications polled again");
        assert_eq!(schedule.push_lost(lost + Duration::from_secs(2)), Fetch::NOTHING);
    }

    #[test]
    fn offline_polls_slower_and_coming_back_fetches_at_once() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        assert_eq!(schedule.set_online(false, start), Fetch::NOTHING);
        assert!(!schedule.is_online());
        assert_eq!(schedule.due(start + POLL_INTERVAL), Fetch::NOTHING, "slower while offline");
        assert_eq!(schedule.due(start + OFFLINE_INTERVAL), Fetch::BOTH);
        assert_eq!(schedule.next_check(), start + OFFLINE_INTERVAL * 2);
        let back = start + Duration::from_secs(330);
        assert_eq!(schedule.set_online(true, back), Fetch::BOTH);
        assert_eq!(schedule.next_check(), back + POLL_INTERVAL);
        assert_eq!(schedule.set_online(true, back), Fetch::NOTHING, "no change, nothing to do");
    }

    fn client_without_push() -> (Client, Capabilities) {
        let client = Client::new("https://cloud.example.com", "test").unwrap();
        let server = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        (client, Capabilities { server, talk: None, reference_api: false, push: None, user_status: None, notifications: false })
    }

    fn presented(host: &str, sha256: &str) -> PresentedCertificate {
        PresentedCertificate {
            host: host.into(),
            subject: format!("CN={host}"),
            issuer: format!("CN={host}"),
            not_before: 0,
            not_after: 0,
            names: vec![host.into()],
            sha256: sha256.into(),
            problem: Some(talk_api::tls::Distrust::UnknownIssuer),
            trusted_before: None,
            der: Vec::new(),
        }
    }

    #[test]
    fn a_refused_push_certificate_is_offered_once_until_it_connects() {
        let (client, capabilities) = client_without_push();
        let updates = Updates::new(client, &capabilities);
        let mut untrusted = updates.untrusted_certificate();
        assert_eq!(*untrusted.borrow_and_update(), None);
        let push = presented("push.example.com", "aa");
        updates.refused(Some(&push));
        assert!(untrusted.has_changed().unwrap());
        assert_eq!(untrusted.borrow_and_update().as_ref().map(|certificate| certificate.host.as_str()), Some("push.example.com"));
        updates.refused(Some(&push));
        assert!(!untrusted.has_changed().unwrap(), "each retry of the same certificate asks nothing more");
        updates.refused(Some(&presented("push.example.com", "bb")));
        assert!(untrusted.has_changed().unwrap(), "another certificate is asked about");
        untrusted.borrow_and_update();
        updates.refused(None);
        assert_eq!(*untrusted.borrow_and_update(), None, "connected");
    }

    #[tokio::test(start_paused = true)]
    async fn connecting_again_wakes_the_wait_without_a_fetch() {
        let (client, capabilities) = client_without_push();
        let mut updates = Updates::new(client, &capabilities);
        updates.network().connect_again();
        let started = tokio::time::Instant::now();
        assert_eq!(updates.next().await, Fetch::BOTH);
        assert_eq!(started.elapsed(), POLL_INTERVAL, "nothing fetched for it: the timer's fetch comes as before");
    }

    #[tokio::test(start_paused = true)]
    async fn updates_poll_without_push_and_follow_the_network() {
        let (client, capabilities) = client_without_push();
        let mut updates = Updates::new(client, &capabilities);
        assert!(!updates.has_push());
        let network = updates.network();
        let started = tokio::time::Instant::now();
        assert_eq!(updates.next().await, Fetch::BOTH);
        assert_eq!(started.elapsed(), POLL_INTERVAL);

        network.set_online(false);
        let offline = tokio::time::Instant::now();
        assert_eq!(updates.next().await, Fetch::BOTH);
        assert_eq!(offline.elapsed(), OFFLINE_INTERVAL, "slower while offline");

        let task = tokio::spawn(async move {
            let fetch = updates.next().await;
            (fetch, updates)
        });
        tokio::time::sleep(Duration::from_secs(10)).await;
        let back = tokio::time::Instant::now();
        network.set_online(true);
        let (fetch, _updates) = task.await.unwrap();
        assert_eq!(fetch, Fetch::BOTH);
        assert_eq!(back.elapsed(), Duration::ZERO, "at once when the network comes back");
    }

    #[test]
    fn the_chat_waits_short_while_shown_and_catches_up_when_shown_again() {
        let mut wait = ChatWait::new(true);
        assert_eq!(wait.take_next(), CHAT_WAIT_SHOWN);
        assert!(!wait.set_shown(false), "hiding gives up nothing");
        assert_eq!(wait.take_next(), CHAT_WAIT_HIDDEN, "as long as Talk's own clients wait, while nobody sees it");
        assert!(!wait.set_shown(false));
        assert!(wait.set_shown(true), "shown again: the wait in flight ends");
        assert_eq!(wait.take_next(), Duration::ZERO, "one that answers at once catches up");
        assert_eq!(wait.take_next(), CHAT_WAIT_SHOWN);
        assert!(!wait.set_shown(true), "already shown");
        assert_eq!(wait.take_next(), CHAT_WAIT_SHOWN);
        let mut hidden = ChatWait::new(false);
        assert_eq!(hidden.take_next(), CHAT_WAIT_HIDDEN);
    }
}
