//! Who connects to whom, and when (ARCHITECTURE.md, "Calls"): a pure state machine. It reads the participants and
//! the signaling messages and answers with [`Action`]s; the [`crate::call`] runtime carries them out with the media
//! engine and the signaling, and tells it the results. No network, no clock of its own: `now` is given in
//! milliseconds, so every rule is a unit test.
//!
//! **Mesh** (internal signaling, or an HPB without a media server): a peer connection to every other participant in
//! the call where either side sends media. The one with the larger session id offers; the other offers itself after
//! 10 seconds without one, as Talk's web client does.
//!
//! **HPB with its media server (`mcu`):** every connection goes to the media server. One publisher connection carries
//! this client's media (an offer sent to its own session id, answered from there); for each other participant who
//! publishes, an offer is requested from their session (again every 10 seconds until it comes) and answered.
//!
//! Screen shares (`roomType` `screen`) are received on connections of their own.
//!
//! **A lost connection** (ICE disconnected or failed: the network changed) is restarted on the same connection by the
//! side that offered it, an ICE restart: in a mesh the offerer, with the media server this client's publisher. Only
//! when the restarts do not bring it back is it made anew (a publisher is restarted until it is back). The side that
//! answered waits for the other's restart; a subscriber to the media server, which cannot ask Janus for one, asks for
//! a new offer instead.

use std::collections::{HashMap, HashSet};
use talk_api::signaling::{PeerMessage, Signal, SignalingSession, StatusMessage, ROOM_SCREEN, ROOM_VIDEO};

/// How long to wait for the other side's offer (mesh) or a requested one (HPB) before acting again.
pub const OFFER_WAIT_MS: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Mesh,
    /// The HPB with its media server.
    MediaServer,
}

/// A peer connection: to a session, for its camera and microphone (`video`) or its screen.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PeerKey {
    pub session: String,
    pub room_type: String,
}

impl PeerKey {
    pub fn video(session: &str) -> Self {
        Self { session: session.to_string(), room_type: ROOM_VIDEO.to_string() }
    }

    /// A screen this client receives from `session`.
    pub fn screen(session: &str) -> Self {
        Self { session: session.to_string(), room_type: ROOM_SCREEN.to_string() }
    }

    /// This client's screen, sent to `session` (or to its own session, the media server's publisher). Apart from
    /// a screen received from the same session, so two people sharing at once in a mesh do not collide.
    pub fn screen_out(session: &str) -> Self {
        Self { session: session.to_string(), room_type: SCREEN_OUT.to_string() }
    }

    pub fn is_screen_out(&self) -> bool {
        self.room_type == SCREEN_OUT
    }

    /// The `roomType` its messages carry.
    pub fn wire_room_type(&self) -> &str {
        if self.is_screen_out() { ROOM_SCREEN } else { &self.room_type }
    }
}

const SCREEN_OUT: &str = "screen-out";

/// What the runtime does next.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Make a connection that offers (sending this client's media where it publishes); send the offer with `sid`.
    CreateOffer { key: PeerKey, sid: String },
    /// Make a connection from the other side's offer, and send the answer with `sid`.
    AcceptOffer { key: PeerKey, sid: String, sdp: String },
    ApplyAnswer { key: PeerKey, sdp: String },
    AddCandidate { key: PeerKey, candidate: talk_api::signaling::Candidate },
    /// Restart ICE on a connection this client offered, and send its new offer with `sid`.
    RestartIce { key: PeerKey, sid: String },
    /// The other side offered an existing connection again (their ICE restart): answer it on that connection, with
    /// `sid`.
    Renegotiate { key: PeerKey, sid: String, sdp: String },
    Close { key: PeerKey },
    /// Send a signaling message as it is.
    Send(PeerMessage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// This client offered (mesh), or its publisher connection (media server).
    Offerer,
    Answerer,
}

#[derive(Clone, Debug)]
struct Peer {
    sid: String,
    role: Role,
    /// When it was made: an offer unanswered too long is made again.
    since: u64,
    answered: bool,
    /// Since when the connection is lost (ICE disconnected or failed), while it is.
    lost_since: Option<u64>,
    /// ICE restarts since it was last connected, and when the last began (made here, or offered by the other side).
    restarts: u32,
    restarted_at: Option<u64>,
}

impl Peer {
    fn new(sid: String, role: Role, now: u64) -> Self {
        Self { sid, role, since: now, answered: false, lost_since: None, restarts: 0, restarted_at: None }
    }
}

/// How a lost connection comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recovery {
    /// This client offered it: an ICE restart, then made anew.
    Restart,
    /// A subscriber to the media server: a new offer asked for.
    Resubscribe,
    /// The other side offered it (mesh): their restart waited for, then made anew.
    AwaitRestart,
}

/// A connection lost this long is restarted by the side that offered it. webrtc-rs reports a connection lost after
/// 5 seconds without a packet, so this is about 7.5 seconds after the last one.
pub const RESTART_AFTER_MS: u64 = 2_500;
/// A restart that has not brought the connection back in this long is made again, up to [`RESTARTS`] times; then
/// the connection is made anew.
pub const RESTART_WAIT_MS: u64 = 8_000;
pub const RESTARTS: u32 = 2;
/// The side that answered waits as long as the offerer tries restarts before it makes the connection anew.
pub const AWAIT_RESTART_MS: u64 = RESTART_AFTER_MS + RESTARTS as u64 * RESTART_WAIT_MS;

/// How long an offer may go unanswered before it is made again (a lost offer or answer).
pub const ANSWER_WAIT_MS: u64 = 20_000;

/// What is known of a participant, beyond their session: what they told, over signaling (`mute`, `unmute`,
/// `nickChanged`, `raiseHand`) or on the status data channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticipantState {
    pub nick: Option<String>,
    /// Their microphone on or off; `None` until they tell (their call flags then say whether they joined with one).
    pub audio_on: Option<bool>,
    /// Their camera, alike.
    pub video_on: Option<bool>,
    pub hand_raised: bool,
    /// When the hand went up, as the raiser's client told it (ms since the epoch; `raiseHand`'s `timestamp`), kept
    /// while it stays up whatever is told again; `None` while lowered or when not told.
    pub hand_raised_at: Option<i64>,
    /// Speaking, as they tell on the status channel (off whenever their microphone is).
    pub speaking: bool,
    /// Whether they told speaking at all: those who do not get it read from the level of their audio.
    pub tells_speaking: bool,
}

pub struct Controller {
    mode: Mode,
    own_session: String,
    publishing: bool,
    sessions: HashMap<String, SignalingSession>,
    peers: HashMap<PeerKey, Peer>,
    /// Mesh: sessions whose offer this client waits for, since when. Media server: requested offers, since when.
    waiting: HashMap<String, u64>,
    participants: HashMap<String, ParticipantState>,
    next_sid: u64,
    /// Whether this client shares its screen.
    sharing_screen: bool,
    /// Connections made anew after they were lost, since [`Controller::take_remade`] was last asked.
    remade: u64,
    /// This session was seen in the call in a list of sessions ([`Controller::ended_for_everyone`]).
    own_seen_in_call: bool,
}

impl Controller {
    pub fn new(mode: Mode, own_session: &str, publishing: bool) -> Self {
        Self {
            mode,
            own_session: own_session.to_string(),
            publishing,
            sessions: HashMap::new(),
            peers: HashMap::new(),
            waiting: HashMap::new(),
            participants: HashMap::new(),
            next_sid: 0,
            sharing_screen: false,
            remade: 0,
            own_seen_in_call: false,
        }
    }

    pub fn own_session(&self) -> &str {
        &self.own_session
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The `sid` of a connection, for its messages.
    pub fn sid(&self, key: &PeerKey) -> Option<&str> {
        self.peers.get(key).map(|peer| peer.sid.as_str())
    }

    pub fn peers(&self) -> Vec<PeerKey> {
        let mut keys: Vec<PeerKey> = self.peers.keys().cloned().collect();
        keys.sort();
        keys
    }

    /// The other sessions in the call, with what is known of them.
    pub fn in_call(&self) -> Vec<(&SignalingSession, ParticipantState)> {
        let mut list: Vec<(&SignalingSession, ParticipantState)> = self
            .sessions
            .values()
            .filter(|session| session.in_call() && session.session_id != self.own_session && !session.internal)
            .map(|session| (session, self.participants.get(&session.session_id).cloned().unwrap_or_default()))
            .collect();
        list.sort_by(|left, right| left.0.session_id.cmp(&right.0.session_id));
        list
    }

    fn new_sid(&mut self, now: u64) -> String {
        // Talk's web client uses the time in milliseconds; a counter keeps two from one millisecond apart.
        self.next_sid += 1;
        format!("{}", now * 1000 + self.next_sid % 1000)
    }

    /// Starts the call: the publisher connection, with the media server.
    pub fn start(&mut self, now: u64) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.mode == Mode::MediaServer && self.publishing {
            let key = PeerKey::video(&self.own_session);
            let sid = self.new_sid(now);
            self.peers.insert(key.clone(), Peer::new(sid.clone(), Role::Offerer, now));
            actions.push(Action::CreateOffer { key, sid });
        }
        actions
    }

    pub fn sharing_screen(&self) -> bool {
        self.sharing_screen
    }

    /// A message on `key`'s connection as it goes out. Those of this client's own screen carry it as the
    /// `broadcaster`, as Talk's web client sends them: without it, the web client takes the offer for a request
    /// to share its own screen, and shows nothing.
    pub fn outgoing(&self, key: &PeerKey, mut message: PeerMessage) -> PeerMessage {
        if key.is_screen_out() {
            message.broadcaster = Some(self.own_session.clone());
        }
        message
    }

    /// Starts sharing the screen: a screen connection to everyone else in the call (mesh), or a screen publisher to
    /// the media server and an offer of it to everyone else (HPB).
    pub fn start_screen_share(&mut self, now: u64) -> Vec<Action> {
        if self.sharing_screen {
            return Vec::new();
        }
        self.sharing_screen = true;
        let mut actions = Vec::new();
        match self.mode {
            Mode::Mesh => {
                for session in self.others_in_call() {
                    actions.extend(self.offer_screen_to(&session, now));
                }
            }
            Mode::MediaServer => {
                let key = PeerKey::screen_out(&self.own_session);
                let sid = self.new_sid(now);
                self.peers.insert(key.clone(), Peer::new(sid.clone(), Role::Offerer, now));
                actions.push(Action::CreateOffer { key, sid });
                for session in self.others_in_call() {
                    actions.push(Action::Send(PeerMessage::send_offer(&session, ROOM_SCREEN)));
                }
            }
        }
        actions
    }

    /// Stops sharing: the screen connections close, and the others are told.
    pub fn stop_screen_share(&mut self) -> Vec<Action> {
        if !self.sharing_screen {
            return Vec::new();
        }
        self.sharing_screen = false;
        let own = self.own_session.clone();
        let screens: Vec<(PeerKey, String)> = self
            .peers
            .iter()
            .filter(|(key, _)| key.is_screen_out())
            .map(|(key, peer)| (key.clone(), peer.sid.clone()))
            .collect();
        let mut actions = Vec::new();
        for (key, sid) in screens {
            self.peers.remove(&key);
            match self.mode {
                Mode::Mesh => actions.push(Action::Send(PeerMessage::unshare_screen(Some(&key.session), Some(&sid), Some(&own)))),
                Mode::MediaServer => {
                    actions.push(Action::Send(PeerMessage::unshare_screen(None, None, None)));
                    actions.push(Action::Send(PeerMessage::unshare_screen(Some(&own), Some(&sid), None)));
                }
            }
            actions.push(Action::Close { key });
        }
        actions
    }

    fn offer_screen_to(&mut self, session: &str, now: u64) -> Vec<Action> {
        let key = PeerKey::screen_out(session);
        let sid = self.new_sid(now);
        self.peers.insert(key.clone(), Peer::new(sid.clone(), Role::Offerer, now));
        vec![Action::CreateOffer { key, sid }]
    }

    /// Everyone in the conversation, as a full list (the internal signaling's `usersInRoom`, the HPB's `users`).
    pub fn set_sessions(&mut self, sessions: Vec<SignalingSession>, now: u64) -> Vec<Action> {
        self.sessions = sessions.into_iter().map(|session| (session.session_id.clone(), session)).collect();
        if self.sessions.get(&self.own_session).is_some_and(SignalingSession::in_call) {
            self.own_seen_in_call = true;
        }
        self.reconcile(now)
    }

    /// Whether the sessions last listed say a moderator ended the call for everyone: this session, seen in the call
    /// before, is listed out of it, and so is everyone else. The internal signaling sends no message for it, but the
    /// poll waiting then answers within about two seconds with every session's call flags cleared; the HPB says it
    /// in an event of its own. A session not seen in the call yet (its join still on its way) ends nothing.
    pub fn ended_for_everyone(&self) -> bool {
        self.own_seen_in_call
            && self.sessions.get(&self.own_session).is_some_and(|own| !own.in_call())
            && !self.sessions.values().any(SignalingSession::in_call)
    }

    /// Some participants changed (the HPB's `changed`).
    pub fn update_sessions(&mut self, changed: Vec<SignalingSession>, now: u64) -> Vec<Action> {
        for session in changed {
            self.sessions.insert(session.session_id.clone(), session);
        }
        self.reconcile(now)
    }

    /// Sessions left the conversation (the HPB's room `leave`): out of the call too. A session that vanished without
    /// leaving the call (its app killed, its machine gone) is taken out of the room by the HPB once it expires, and
    /// Talk's participant list then says nothing of it, so without this it would stay a tile.
    pub fn remove_sessions(&mut self, left: &[String], now: u64) -> Vec<Action> {
        let before = self.sessions.len();
        self.sessions.retain(|session, _| !left.contains(session));
        if self.sessions.len() == before {
            return Vec::new();
        }
        self.reconcile(now)
    }

    /// Whom this client should be connected to now.
    fn wanted(&self) -> HashSet<String> {
        self.sessions
            .values()
            .filter(|session| session.session_id != self.own_session && session.in_call() && !session.internal)
            .filter(|session| match self.mode {
                Mode::Mesh => self.publishing || session.publishes(),
                Mode::MediaServer => session.publishes(),
            })
            .map(|session| session.session_id.clone())
            .collect()
    }

    fn reconcile(&mut self, now: u64) -> Vec<Action> {
        let mut actions = Vec::new();
        let wanted = self.wanted();
        // Gone from the call: close their connections (the own publisher stays).
        let gone: Vec<PeerKey> = self
            .peers
            .keys()
            .filter(|key| key.session != self.own_session && !wanted.contains(&key.session))
            .cloned()
            .collect();
        for key in gone {
            self.peers.remove(&key);
            actions.push(Action::Close { key });
        }
        self.waiting.retain(|session, _| wanted.contains(session));
        let present: HashSet<String> = self.sessions.keys().cloned().collect();
        self.participants.retain(|session, _| present.contains(session));
        if self.sharing_screen {
            let others = self.others_in_call();
            for session in others {
                if self.peers.contains_key(&PeerKey::screen_out(&session)) {
                    continue;
                }
                match self.mode {
                    Mode::Mesh => actions.extend(self.offer_screen_to(&session, now)),
                    Mode::MediaServer => {
                        // Asked once per newcomer: marked with a placeholder connection that closes nothing.
                        self.peers.insert(PeerKey::screen_out(&session), Peer { answered: true, ..Peer::new(String::new(), Role::Answerer, now) });
                        actions.push(Action::Send(PeerMessage::send_offer(&session, ROOM_SCREEN)));
                    }
                }
            }
        }
        let mut new: Vec<String> = wanted.into_iter().filter(|session| !self.peers.contains_key(&PeerKey::video(session))).collect();
        new.sort();
        for session in new {
            if self.waiting.contains_key(&session) {
                continue;
            }
            match self.mode {
                Mode::Mesh if self.own_session.as_str() > session.as_str() => actions.extend(self.offer_to(&session, now)),
                Mode::Mesh => {
                    self.waiting.insert(session, now);
                }
                Mode::MediaServer => {
                    self.waiting.insert(session.clone(), now);
                    actions.push(Action::Send(PeerMessage::request_offer(&session, ROOM_VIDEO)));
                }
            }
        }
        actions
    }

    fn offer_to(&mut self, session: &str, now: u64) -> Vec<Action> {
        let key = PeerKey::video(session);
        let sid = self.new_sid(now);
        self.waiting.remove(session);
        let mut actions = Vec::new();
        if self.peers.remove(&key).is_some() {
            actions.push(Action::Close { key: key.clone() });
        }
        self.peers.insert(key.clone(), Peer::new(sid.clone(), Role::Offerer, now));
        actions.push(Action::CreateOffer { key, sid });
        actions
    }

    /// Time passes: offers waited for too long are made (mesh) or asked for again (media server).
    pub fn tick(&mut self, now: u64) -> Vec<Action> {
        let mut actions = Vec::new();
        // Offers unanswered too long (the offer or the answer was lost): made again.
        let unanswered: Vec<PeerKey> = self
            .peers
            .iter()
            .filter(|(_, peer)| peer.role == Role::Offerer && !peer.answered && now.saturating_sub(peer.since) >= ANSWER_WAIT_MS)
            .map(|(key, _)| key.clone())
            .collect();
        for key in unanswered {
            actions.extend(self.offer_again(&key, now));
        }
        actions.extend(self.recover(now));
        let due: Vec<String> =
            self.waiting.iter().filter(|(_, since)| now.saturating_sub(**since) >= OFFER_WAIT_MS).map(|(session, _)| session.clone()).collect();
        for session in due {
            match self.mode {
                Mode::Mesh => actions.extend(self.offer_to(&session, now)),
                Mode::MediaServer => {
                    self.waiting.insert(session.clone(), now);
                    actions.push(Action::Send(PeerMessage::request_offer(&session, ROOM_VIDEO)));
                }
            }
        }
        actions
    }

    /// A signaling message from another session (or from the media server, as the publisher's own session).
    pub fn handle(&mut self, message: &PeerMessage, now: u64) -> Vec<Action> {
        let Some(from) = message.from.clone() else { return Vec::new() };
        let mut key = PeerKey { session: from.clone(), room_type: message.room_type().to_string() };
        // A screen message belongs to this client's own screen when it answers it, or carries its sid.
        if key.room_type == ROOM_SCREEN {
            let out = PeerKey::screen_out(&from);
            let ours = self.peers.get(&out).is_some_and(|peer| {
                peer.role == Role::Offerer && (message.kind == "answer" || message.sid.as_deref() == Some(peer.sid.as_str()))
            });
            if ours {
                key = out;
            }
        }
        match message.signal() {
            Signal::Offer { sdp, nick } => {
                if let Some(nick) = nick {
                    self.participants.entry(from.clone()).or_default().nick = Some(nick);
                }
                let sid = message.sid.clone().unwrap_or_else(|| self.new_sid(now));
                let mut actions = Vec::new();
                if let Some(existing) = self.peers.get_mut(&key) {
                    if existing.sid == sid && existing.role == Role::Answerer {
                        // The same connection offered again: their ICE restart (or another renegotiation).
                        if existing.lost_since.is_some() {
                            existing.restarted_at = Some(now);
                        }
                        return vec![Action::Renegotiate { key, sid, sdp }];
                    }
                    // A new offer replaces the connection (an ICE restart, or both offered at once: the offer from
                    // the larger session id wins, which is theirs when they offer to us).
                    if existing.role == Role::Offerer && self.mode == Mode::Mesh && self.own_session.as_str() > from.as_str() {
                        return Vec::new();
                    }
                    self.peers.remove(&key);
                    actions.push(Action::Close { key: key.clone() });
                }
                self.waiting.remove(&from);
                self.peers.insert(key.clone(), Peer::new(sid.clone(), Role::Answerer, now));
                actions.push(Action::AcceptOffer { key, sid, sdp });
                actions
            }
            Signal::Answer { sdp, nick } => {
                if let Some(nick) = nick {
                    self.participants.entry(from.clone()).or_default().nick = Some(nick);
                }
                match self.peers.get(&key) {
                    Some(peer) if peer.role == Role::Offerer && message.sid.as_deref().is_none_or(|sid| sid == peer.sid) => {
                        if let Some(peer) = self.peers.get_mut(&key) {
                            peer.answered = true;
                        }
                        vec![Action::ApplyAnswer { key, sdp }]
                    }
                    _ => Vec::new(),
                }
            }
            Signal::Candidate(candidate) => match self.peers.get(&key) {
                Some(peer) if message.sid.as_deref().is_none_or(|sid| sid == peer.sid) => vec![Action::AddCandidate { key, candidate }],
                _ => Vec::new(),
            },
            // The other side's end of the connection failed.
            Signal::ConnectivityError => match self.peers.get_mut(&key) {
                // Offered here: restarted, as when this side notices.
                Some(peer) if peer.role == Role::Offerer && self.mode == Mode::Mesh => {
                    if !peer.answered {
                        return self.offer_to(&from, now);
                    }
                    peer.lost_since.get_or_insert(now);
                    self.restart_or_remake(&key, now)
                }
                // Offered by them: they restart it (Talk's web client sends this as it restarts), and the connection
                // must stay for that, as a restart keeps its DTLS.
                Some(peer) if peer.role == Role::Answerer => {
                    peer.lost_since.get_or_insert(now);
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Signal::Mute(media) | Signal::Unmute(media) => {
                let on = message.kind == "unmute";
                if media == "audio" || media == "video" {
                    self.media_state(&from, media == "audio", on);
                }
                Vec::new()
            }
            Signal::NickChanged(nick) => {
                self.participants.entry(from).or_default().nick = Some(nick);
                Vec::new()
            }
            Signal::RaiseHand { raised, timestamp } => {
                let state = self.participants.entry(from).or_default();
                if !raised {
                    state.hand_raised_at = None;
                } else if !state.hand_raised {
                    state.hand_raised_at = (timestamp > 0).then_some(timestamp);
                }
                state.hand_raised = raised;
                Vec::new()
            }
            Signal::UnshareScreen => {
                let screen = PeerKey::screen(&from);
                if self.peers.remove(&screen).is_some() {
                    vec![Action::Close { key: screen }]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    fn media_state(&mut self, session: &str, audio: bool, on: bool) {
        let state = self.participants.entry(session.to_string()).or_default();
        if audio {
            state.audio_on = Some(on);
            // Talk's web client does the same: a muted microphone does not speak.
            if !on {
                state.speaking = false;
            }
        } else {
            state.video_on = Some(on);
        }
    }

    /// A message on a participant's status data channel. Answers whether what is known of them changed, and their
    /// speaking state when that changed.
    pub fn handle_status(&mut self, session: &str, message: &StatusMessage) -> (bool, Option<bool>) {
        let before = self.participants.get(session).cloned().unwrap_or_default();
        match message {
            StatusMessage::AudioOn | StatusMessage::AudioOff => self.media_state(session, true, *message == StatusMessage::AudioOn),
            StatusMessage::VideoOn | StatusMessage::VideoOff => self.media_state(session, false, *message == StatusMessage::VideoOn),
            StatusMessage::Speaking | StatusMessage::StoppedSpeaking => {
                let state = self.participants.entry(session.to_string()).or_default();
                state.tells_speaking = true;
                state.speaking = *message == StatusMessage::Speaking;
            }
            StatusMessage::NickChanged { name, .. } => self.participants.entry(session.to_string()).or_default().nick = Some(name.clone()),
        }
        let after = self.participants.get(session).cloned().unwrap_or_default();
        let speaking = (after.speaking != before.speaking).then_some(after.speaking);
        (after != before, speaking)
    }

    /// Makes an offer again on a connection this client offers.
    fn offer_again(&mut self, key: &PeerKey, now: u64) -> Vec<Action> {
        if key.is_screen_out() && key.session != self.own_session {
            let mut actions = vec![Action::Close { key: key.clone() }];
            actions.extend(self.offer_screen_to(&key.session, now));
            return actions;
        }
        if key.session == self.own_session {
            let sid = self.new_sid(now);
            self.peers.insert(key.clone(), Peer::new(sid.clone(), Role::Offerer, now));
            return vec![Action::Close { key: key.clone() }, Action::CreateOffer { key: key.clone(), sid }];
        }
        self.offer_to(&key.session, now)
    }

    /// The media engine reports a connection lost for now (ICE disconnected): it may come back by itself, else
    /// [`Controller::tick`] restarts it in time.
    pub fn connection_lost(&mut self, key: &PeerKey, now: u64) {
        if let Some(peer) = self.peers.get_mut(key) {
            peer.lost_since.get_or_insert(now);
        }
    }

    /// The media engine reports a connection up (again).
    pub fn connection_up(&mut self, key: &PeerKey) {
        if let Some(peer) = self.peers.get_mut(key) {
            peer.lost_since = None;
            peer.restarts = 0;
            peer.restarted_at = None;
        }
    }

    /// The media engine reports a connection failed: restarted at once where this client offered it (as Talk's web
    /// client does), made anew where it cannot be; one the other side offered waits for their restart.
    pub fn connection_failed(&mut self, key: &PeerKey, now: u64) -> Vec<Action> {
        let Some(peer) = self.peers.get_mut(key) else { return Vec::new() };
        peer.lost_since.get_or_insert(now);
        let answered = peer.answered;
        match self.recovery(key) {
            Recovery::Restart if answered => self.restart_or_remake(key, now),
            Recovery::Restart | Recovery::Resubscribe => self.remake(key, now),
            Recovery::AwaitRestart => Vec::new(),
        }
    }

    /// How a connection comes back when it is lost.
    fn recovery(&self, key: &PeerKey) -> Recovery {
        match (self.mode, self.peers.get(key).map(|peer| peer.role)) {
            (_, Some(Role::Offerer)) => Recovery::Restart,
            (Mode::MediaServer, _) => Recovery::Resubscribe,
            (Mode::Mesh, _) => Recovery::AwaitRestart,
        }
    }

    /// The lost connections whose time has come: restarted, restarted again, or made anew.
    fn recover(&mut self, now: u64) -> Vec<Action> {
        let mut lost: Vec<(PeerKey, Peer)> =
            self.peers.iter().filter(|(_, peer)| peer.lost_since.is_some()).map(|(key, peer)| (key.clone(), peer.clone())).collect();
        lost.sort_by(|left, right| left.0.cmp(&right.0));
        let mut actions = Vec::new();
        for (key, peer) in lost {
            let since = peer.lost_since.unwrap_or(now);
            let after = |time: u64, wait: u64| now.saturating_sub(time) >= wait;
            match self.recovery(&key) {
                Recovery::Restart if peer.answered => match peer.restarted_at {
                    None if after(since, RESTART_AFTER_MS) => actions.extend(self.restart_or_remake(&key, now)),
                    Some(at) if after(at, RESTART_WAIT_MS) => actions.extend(self.restart_or_remake(&key, now)),
                    _ => {}
                },
                Recovery::Restart | Recovery::Resubscribe if after(since, RESTART_AFTER_MS) => actions.extend(self.remake(&key, now)),
                Recovery::AwaitRestart => {
                    let waited = after(since, AWAIT_RESTART_MS) && peer.restarted_at.is_none_or(|at| after(at, RESTART_WAIT_MS));
                    if waited {
                        actions.extend(self.remake(&key, now));
                    }
                }
                _ => {}
            }
        }
        actions
    }

    /// An ICE restart, unless one is under way, or the connection made anew once the restarts are spent.
    fn restart_or_remake(&mut self, key: &PeerKey, now: u64) -> Vec<Action> {
        let Some(peer) = self.peers.get_mut(key) else { return Vec::new() };
        if peer.restarted_at.is_some_and(|at| now.saturating_sub(at) < RESTART_WAIT_MS) {
            return Vec::new();
        }
        // The media server's publishers are only ever restarted: it keeps them by their sid, and an offer from a
        // new connection to one it has fails (the signaling server answers `processing_failed`).
        let publisher = self.mode == Mode::MediaServer && key.session == self.own_session;
        if peer.restarts >= RESTARTS && !publisher {
            return self.remake(key, now);
        }
        peer.restarts += 1;
        peer.restarted_at = Some(now);
        vec![Action::RestartIce { key: key.clone(), sid: peer.sid.clone() }]
    }

    /// Makes a lost connection anew, as the rules say.
    fn remake(&mut self, key: &PeerKey, now: u64) -> Vec<Action> {
        let Some(peer) = self.peers.get(key).cloned() else { return Vec::new() };
        self.remade += 1;
        match (self.mode, peer.role) {
            (_, Role::Offerer) if key.session == self.own_session || key.is_screen_out() => self.offer_again(key, now),
            (Mode::MediaServer, _) => {
                self.peers.remove(key);
                self.waiting.insert(key.session.clone(), now);
                vec![Action::Close { key: key.clone() }, Action::Send(PeerMessage::request_offer(&key.session, &key.room_type))]
            }
            (Mode::Mesh, Role::Offerer) => {
                let mut actions = vec![Action::Send(PeerMessage::connectivity_error(&key.session, &peer.sid, &key.room_type))];
                actions.extend(self.offer_to(&key.session, now));
                actions
            }
            (Mode::Mesh, Role::Answerer) => {
                self.peers.remove(key);
                self.waiting.insert(key.session.clone(), now);
                vec![Action::Close { key: key.clone() }]
            }
        }
    }

    /// How many lost connections were made anew since this was last asked.
    pub fn take_remade(&mut self) -> u64 {
        std::mem::take(&mut self.remade)
    }

    /// Sessions to tell this client's own state to (mute, nick, hand, reactions): everyone else in the call.
    pub fn others_in_call(&self) -> Vec<String> {
        let mut list: Vec<String> = self
            .sessions
            .values()
            .filter(|session| session.session_id != self.own_session && session.in_call() && !session.internal)
            .map(|session| session.session_id.clone())
            .collect();
        list.sort();
        list
    }

    /// Everyone else in the conversation: typing goes to them all, not only the call.
    pub fn others_in_conversation(&self) -> Vec<String> {
        let mut list: Vec<String> =
            self.sessions.keys().filter(|session| **session != self.own_session).cloned().collect();
        list.sort();
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::signaling::flags;

    fn session(id: &str, in_call: u8) -> SignalingSession {
        SignalingSession { session_id: id.into(), in_call, ..Default::default() }
    }

    const AUDIO: u8 = flags::IN_CALL | flags::WITH_AUDIO;

    fn from(sender: &str, mut message: PeerMessage) -> PeerMessage {
        message.from = Some(sender.into());
        message
    }

    #[test]
    fn a_list_with_everyone_out_of_the_call_after_being_in_it_is_the_end_for_everyone() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        // Not seen in the call yet: its join is on its way, nothing ends.
        controller.set_sessions(vec![session("m", 0), session("a", 0)], 0);
        assert!(!controller.ended_for_everyone());
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        assert!(!controller.ended_for_everyone());
        // Someone else still in the call: not the end for everyone (the list then tells).
        controller.set_sessions(vec![session("m", 0), session("a", AUDIO)], 0);
        assert!(!controller.ended_for_everyone());
        // The internal signaling's answer after a moderator ended it: every flag cleared, the old sessions gone.
        controller.set_sessions(vec![session("m", 0), session("a", 0)], 0);
        assert!(controller.ended_for_everyone());
        // This session not listed: not this rule's to say.
        let mut other = Controller::new(Mode::Mesh, "m", true);
        other.set_sessions(vec![session("m", AUDIO)], 0);
        other.set_sessions(vec![session("a", 0)], 0);
        assert!(!other.ended_for_everyone());
    }

    #[test]
    fn mesh_the_larger_session_offers() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        let actions = controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO), session("z", AUDIO)], 0);
        assert!(matches!(&actions[..], [Action::CreateOffer { key, .. }] if key.session == "a"));
        // z is larger: wait for its offer, and offer after 10 s without one.
        assert!(controller.tick(OFFER_WAIT_MS - 1).is_empty());
        assert!(matches!(&controller.tick(OFFER_WAIT_MS)[..], [Action::CreateOffer { key, .. }] if key.session == "z"));
    }

    #[test]
    fn mesh_answers_an_offer_and_takes_its_candidates() {
        let mut controller = Controller::new(Mode::Mesh, "a", true);
        controller.set_sessions(vec![session("a", AUDIO), session("z", AUDIO)], 0);
        let offer = from("z", PeerMessage::offer("a", "42", ROOM_VIDEO, "v=0", "Zed"));
        let actions = controller.handle(&offer, 1);
        assert!(matches!(&actions[..], [Action::AcceptOffer { sid, .. }] if sid == "42"));
        assert_eq!(controller.in_call()[0].1.nick.as_deref(), Some("Zed"));
        let candidate = talk_api::signaling::Candidate { candidate: "candidate:1".into(), sdp_mid: Some("0".into()), sdp_mline_index: Some(0) };
        let right = from("z", PeerMessage::candidate("a", "42", ROOM_VIDEO, &candidate));
        let stale = from("z", PeerMessage::candidate("a", "41", ROOM_VIDEO, &candidate));
        assert_eq!(controller.handle(&right, 2).len(), 1);
        assert!(controller.handle(&stale, 2).is_empty());
        // No fallback offer once theirs came.
        assert!(controller.tick(OFFER_WAIT_MS * 2).is_empty());
    }

    #[test]
    fn mesh_without_media_on_either_side_makes_no_connection() {
        let mut controller = Controller::new(Mode::Mesh, "m", false);
        assert!(controller.set_sessions(vec![session("m", flags::IN_CALL), session("a", flags::IN_CALL)], 0).is_empty());
        let actions = controller.set_sessions(vec![session("m", flags::IN_CALL), session("a", AUDIO)], 0);
        assert!(matches!(&actions[..], [Action::CreateOffer { .. }]));
    }

    #[test]
    fn leaving_the_call_closes_the_connection() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        let actions = controller.set_sessions(vec![session("m", AUDIO), session("a", 0)], 5);
        assert!(matches!(&actions[..], [Action::Close { key }] if key.session == "a"));
        assert!(controller.peers().is_empty());
    }

    #[test]
    fn a_session_that_left_the_room_leaves_the_call() {
        let mut controller = Controller::new(Mode::MediaServer, "m", true);
        controller.start(0);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO), session("gone", AUDIO)], 0);
        assert!(controller.remove_sessions(&["elsewhere".to_string()], 1).is_empty());
        controller.remove_sessions(&["gone".to_string()], 2);
        let in_call: Vec<&str> = controller.in_call().iter().map(|(session, _)| session.session_id.as_str()).collect();
        assert_eq!(in_call, ["a"]);
        assert_eq!(controller.others_in_call(), ["a"]);
    }

    #[test]
    fn only_the_matching_answer_is_applied() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        let actions = controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        let Action::CreateOffer { sid, .. } = &actions[0] else { panic!() };
        let good = from("a", PeerMessage::answer("m", sid, ROOM_VIDEO, "v=0", "A"));
        let wrong = from("a", PeerMessage::answer("m", "999", ROOM_VIDEO, "v=0", "A"));
        assert!(controller.handle(&wrong, 1).is_empty());
        assert!(matches!(&controller.handle(&good, 1)[..], [Action::ApplyAnswer { .. }]));
    }

    #[test]
    fn media_server_publishes_to_itself_and_requests_offers() {
        let mut controller = Controller::new(Mode::MediaServer, "me", true);
        let started = controller.start(0);
        assert!(matches!(&started[..], [Action::CreateOffer { key, .. }] if key.session == "me"));
        let actions = controller.set_sessions(vec![session("me", AUDIO), session("pub", AUDIO), session("watcher", flags::IN_CALL)], 0);
        assert!(matches!(&actions[..], [Action::Send(message)] if message.kind == "requestoffer" && message.to.as_deref() == Some("pub")));
        // Asked again every 10 s until the offer comes.
        assert_eq!(controller.tick(OFFER_WAIT_MS).len(), 1);
        let offer = from("pub", PeerMessage::offer("me", "7", ROOM_VIDEO, "v=0", "Pub"));
        assert!(matches!(&controller.handle(&offer, 1)[..], [Action::AcceptOffer { .. }]));
        // The publisher's answer comes from its own session.
        let sid = controller.sid(&PeerKey::video("me")).unwrap().to_string();
        let answer = from("me", PeerMessage::answer("me", &sid, ROOM_VIDEO, "v=0", ""));
        assert!(matches!(&controller.handle(&answer, 2)[..], [Action::ApplyAnswer { .. }]));
        // Answered and offered to: nothing more to ask or offer.
        assert!(controller.tick(OFFER_WAIT_MS * 3).is_empty());
    }

    #[test]
    fn participant_state_follows_messages() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        controller.handle(&from("a", PeerMessage::media_state("m", "audio", true)), 1);
        controller.handle(&from("a", PeerMessage::raise_hand("m", true, 1)), 1);
        let state = &controller.in_call()[0].1;
        assert!(state.audio_on == Some(true) && state.hand_raised);
        assert_eq!(state.hand_raised_at, Some(1));
        // Told again while up (to a newcomer), the hand keeps when it went up; lowered, it has none.
        controller.handle(&from("a", PeerMessage::raise_hand("m", true, 9)), 2);
        assert_eq!(controller.in_call()[0].1.hand_raised_at, Some(1));
        controller.handle(&from("a", PeerMessage::raise_hand("m", false, 10)), 2);
        assert_eq!(controller.in_call()[0].1.hand_raised_at, None);
        controller.handle(&from("a", PeerMessage::media_state("m", "audio", false)), 2);
        assert_eq!(controller.in_call()[0].1.audio_on, Some(false));
    }

    #[test]
    fn the_status_channel_tells_speaking_and_media() {
        let mut controller = Controller::new(Mode::MediaServer, "m", true);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        assert_eq!(controller.in_call()[0].1.audio_on, None, "unknown until told");
        assert_eq!(controller.handle_status("a", &StatusMessage::AudioOn), (true, None));
        assert_eq!(controller.handle_status("a", &StatusMessage::Speaking), (true, Some(true)));
        assert_eq!(controller.handle_status("a", &StatusMessage::Speaking), (false, None), "a repeat changes nothing");
        // Muting stops the speaking, as Talk's web client shows it.
        assert_eq!(controller.handle_status("a", &StatusMessage::AudioOff), (true, Some(false)));
        controller.handle_status("a", &StatusMessage::NickChanged { name: "Ann".into(), user_id: Some("a".into()) });
        controller.handle_status("a", &StatusMessage::VideoOff);
        let state = &controller.in_call()[0].1;
        assert_eq!((state.nick.as_deref(), state.audio_on, state.video_on, state.tells_speaking), (Some("Ann"), Some(false), Some(false), true));
    }

    #[test]
    fn mesh_shares_the_screen_with_everyone_and_newcomers() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        let actions = controller.start_screen_share(1);
        assert!(matches!(&actions[..], [Action::CreateOffer { key, .. }] if *key == PeerKey::screen_out("a")));
        let actions = controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO), session("b", AUDIO)], 2);
        assert!(actions.iter().any(|action| matches!(action, Action::CreateOffer { key, .. } if *key == PeerKey::screen_out("b"))));
        let stopped = controller.stop_screen_share();
        assert_eq!(stopped.iter().filter(|action| matches!(action, Action::Close { .. })).count(), 2);
        assert!(stopped.iter().any(|action| matches!(action, Action::Send(message) if message.kind == "unshareScreen" && message.broadcaster.as_deref() == Some("m"))));
    }

    #[test]
    fn the_own_screen_goes_out_with_its_broadcaster() {
        let controller = Controller::new(Mode::Mesh, "m", true);
        let offer = controller.outgoing(&PeerKey::screen_out("a"), PeerMessage::offer("a", "1", ROOM_SCREEN, "v=0", "M"));
        assert_eq!(offer.broadcaster.as_deref(), Some("m"));
        // Answers to the others' screens and the camera's messages carry none, as the web client's.
        let answer = controller.outgoing(&PeerKey::screen("a"), PeerMessage::answer("a", "2", ROOM_SCREEN, "v=0", "M"));
        let camera = controller.outgoing(&PeerKey::video("a"), PeerMessage::offer("a", "3", ROOM_VIDEO, "v=0", "M"));
        assert_eq!((answer.broadcaster, camera.broadcaster), (None, None));
    }

    #[test]
    fn media_server_publishes_the_screen_and_asks_for_offers() {
        let mut controller = Controller::new(Mode::MediaServer, "me", true);
        controller.set_sessions(vec![session("me", AUDIO), session("a", AUDIO)], 0);
        let actions = controller.start_screen_share(1);
        assert!(actions.iter().any(|action| matches!(action, Action::CreateOffer { key, .. } if *key == PeerKey::screen_out("me"))));
        assert!(actions.iter().any(|action| matches!(action, Action::Send(message) if message.kind == "sendoffer" && message.to.as_deref() == Some("a"))));
    }

    #[test]
    fn two_sharing_at_once_keep_both_screens() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        controller.start_screen_share(1);
        let sid = controller.sid(&PeerKey::screen_out("a")).unwrap().to_string();
        // Their screen arrives on its own key; our screen's answer finds ours by kind and sid.
        let offer = from("a", PeerMessage { room_type: Some(ROOM_SCREEN.into()), ..PeerMessage::offer("m", "77", ROOM_SCREEN, "v=0", "A") });
        assert!(matches!(&controller.handle(&offer, 2)[..], [Action::AcceptOffer { key, .. }] if *key == PeerKey::screen("a")));
        let answer = from("a", PeerMessage::answer("m", &sid, ROOM_SCREEN, "v=0", "A"));
        assert!(matches!(&controller.handle(&answer, 3)[..], [Action::ApplyAnswer { key, .. }] if *key == PeerKey::screen_out("a")));
        // Their unshare closes their screen, not ours.
        let unshare = from("a", PeerMessage::unshare_screen(Some("m"), Some("77"), Some("a")));
        assert!(matches!(&controller.handle(&unshare, 4)[..], [Action::Close { key }] if *key == PeerKey::screen("a")));
        assert!(controller.sid(&PeerKey::screen_out("a")).is_some());
    }

    #[test]
    fn an_unanswered_offer_is_made_again() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        let actions = controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        assert!(matches!(&actions[..], [Action::CreateOffer { .. }]));
        assert!(controller.tick(ANSWER_WAIT_MS - 1).is_empty());
        assert!(controller.tick(ANSWER_WAIT_MS).iter().any(|action| matches!(action, Action::CreateOffer { .. })));
    }

    #[test]
    fn a_failed_connection_is_tried_again() {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], 0);
        let actions = controller.connection_failed(&PeerKey::video("a"), 1);
        assert!(matches!(&actions[0], Action::Send(message) if message.kind == "connectivityError"));
        assert!(actions.iter().any(|action| matches!(action, Action::CreateOffer { .. })));
    }

    /// A mesh connection this client offered, answered: what a restart starts from.
    fn answered_offer(now: u64) -> (Controller, String) {
        let mut controller = Controller::new(Mode::Mesh, "m", true);
        let actions = controller.set_sessions(vec![session("m", AUDIO), session("a", AUDIO)], now);
        let Action::CreateOffer { sid, .. } = &actions[0] else { panic!("an offer") };
        let sid = sid.clone();
        controller.handle(&from("a", PeerMessage::answer("m", &sid, ROOM_VIDEO, "v=0", "A")), now);
        (controller, sid)
    }

    #[test]
    fn the_offerer_restarts_a_lost_connection_on_it() {
        let (mut controller, sid) = answered_offer(0);
        let key = PeerKey::video("a");
        controller.connection_lost(&key, 1_000);
        assert!(controller.tick(1_000 + RESTART_AFTER_MS - 1).is_empty());
        let actions = controller.tick(1_000 + RESTART_AFTER_MS);
        assert_eq!(actions, vec![Action::RestartIce { key: key.clone(), sid: sid.clone() }], "the same connection, the same sid");
        // Back: nothing more, and a later loss starts again from the first restart.
        controller.connection_up(&key);
        assert!(controller.tick(60_000).is_empty());
        controller.connection_lost(&key, 70_000);
        assert!(matches!(&controller.tick(70_000 + RESTART_AFTER_MS)[..], [Action::RestartIce { .. }]));
        assert_eq!(controller.take_remade(), 0);
    }

    #[test]
    fn restarts_that_do_not_bring_it_back_end_in_a_new_connection() {
        let (mut controller, sid) = answered_offer(0);
        let key = PeerKey::video("a");
        controller.connection_lost(&key, 0);
        let mut now = RESTART_AFTER_MS;
        for _ in 0..RESTARTS {
            assert!(matches!(&controller.tick(now)[..], [Action::RestartIce { .. }]));
            assert!(controller.tick(now + RESTART_WAIT_MS - 1).is_empty(), "a restart under way is waited for");
            now += RESTART_WAIT_MS;
        }
        let actions = controller.tick(now);
        assert!(matches!(&actions[0], Action::Send(message) if message.kind == "connectivityError"));
        assert!(actions.iter().any(|action| matches!(action, Action::CreateOffer { sid: new, .. } if *new != sid)), "made anew, with a new sid");
        assert_eq!(controller.take_remade(), 1);
        assert_eq!(controller.take_remade(), 0, "counted once");
    }

    #[test]
    fn a_failed_connection_is_restarted_at_once() {
        let (mut controller, _) = answered_offer(0);
        let key = PeerKey::video("a");
        assert!(matches!(&controller.connection_failed(&key, 5)[..], [Action::RestartIce { .. }]));
        assert!(controller.connection_failed(&key, 6).is_empty(), "not twice while one is under way");
        // Their side failing asks for the same, once.
        assert!(controller.handle(&from("a", PeerMessage::connectivity_error("m", "x", ROOM_VIDEO)), 7).is_empty());
    }

    #[test]
    fn their_connectivity_error_restarts_a_connection_offered_here() {
        let (mut controller, sid) = answered_offer(0);
        let actions = controller.handle(&from("a", PeerMessage::connectivity_error("m", &sid, ROOM_VIDEO)), 10);
        assert_eq!(actions, vec![Action::RestartIce { key: PeerKey::video("a"), sid }]);
    }

    #[test]
    fn the_answerer_takes_their_restart_on_the_same_connection_and_waits_for_it() {
        let mut controller = Controller::new(Mode::Mesh, "a", true);
        controller.set_sessions(vec![session("a", AUDIO), session("z", AUDIO)], 0);
        let key = PeerKey::video("z");
        controller.handle(&from("z", PeerMessage::offer("a", "42", ROOM_VIDEO, "v=0 first", "Zed")), 1);
        controller.connection_lost(&key, 1_000);
        // Their connectivity error leaves the connection for their restart.
        assert!(controller.handle(&from("z", PeerMessage::connectivity_error("a", "42", ROOM_VIDEO)), 1_500).is_empty());
        assert!(controller.tick(1_000 + RESTART_AFTER_MS).is_empty(), "the answerer does not restart");
        let restart = from("z", PeerMessage::offer("a", "42", ROOM_VIDEO, "v=0 restart", "Zed"));
        let actions = controller.handle(&restart, 4_000);
        assert!(matches!(&actions[..], [Action::Renegotiate { sid, sdp, .. }] if sid == "42" && sdp == "v=0 restart"));
        // Their restart gets its time; only then is the connection made anew (closed, theirs or ours to offer).
        let deadline = (1_000 + AWAIT_RESTART_MS).max(4_000 + RESTART_WAIT_MS);
        assert!(controller.tick(deadline - 1).is_empty());
        let actions = controller.tick(deadline);
        assert_eq!(actions, vec![Action::Close { key }]);
        assert_eq!(controller.take_remade(), 1);
    }

    #[test]
    fn media_server_restarts_the_publisher_and_asks_subscribers_anew() {
        let mut controller = Controller::new(Mode::MediaServer, "me", true);
        controller.start(0);
        let own = PeerKey::video("me");
        let sid = controller.sid(&own).unwrap().to_string();
        controller.handle(&from("me", PeerMessage::answer("me", &sid, ROOM_VIDEO, "v=0", "")), 1);
        controller.set_sessions(vec![session("me", AUDIO), session("pub", AUDIO)], 1);
        controller.handle(&from("pub", PeerMessage::offer("me", "7", ROOM_VIDEO, "v=0", "Pub")), 2);
        let subscriber = PeerKey::video("pub");
        controller.connection_lost(&own, 100);
        controller.connection_lost(&subscriber, 100);
        let actions = controller.tick(100 + RESTART_AFTER_MS);
        assert!(actions.contains(&Action::RestartIce { key: own, sid }), "the publisher restarts: {actions:?}");
        assert!(actions.contains(&Action::Close { key: subscriber }));
        assert!(actions.iter().any(|action| matches!(action, Action::Send(message) if message.kind == "requestoffer" && message.to.as_deref() == Some("pub"))));
        // The publisher is never made anew: restarted again, however long it takes.
        let mut now = 100 + RESTART_AFTER_MS;
        for _ in 0..RESTARTS + 2 {
            now += RESTART_WAIT_MS;
            let actions = controller.tick(now);
            assert!(actions.iter().any(|action| matches!(action, Action::RestartIce { key, .. } if key.session == "me")), "{actions:?}");
            assert!(!actions.iter().any(|action| matches!(action, Action::Close { key } | Action::CreateOffer { key, .. } if key.session == "me")));
        }
        assert_eq!(controller.take_remade(), 1, "only the subscriber");
    }
}
