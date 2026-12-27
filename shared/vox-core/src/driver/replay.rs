//! The replay harness (docs/store.md, 5): the account's driver fed what it observes, with no intent, against a
//! server that notes every request and a client that notes every write's ticket. `observing_never_writes` runs a
//! fixed trace and seeded random ones through it; each later stage adds its new kinds of event as steps.
//!
//! What the driver observes, as steps: lists (incremental and full), a conversation marked stale and fetched alone,
//! the notifications, Client Push's events (which name nothing, so they are a fetch of the notifications or of the
//! list), the open conversation's timeline (whose new messages mark it stale where they change it: stage 1's targeted
//! refresh), the conversation opened, shown beside a call or left, a view of it opened through the account's open
//! conversations (its driver loading and waiting, and telling the store its timeline and pins, stage 4a) or closed,
//! the window in use or not, the network, the threads' unseen replies, a list feed taken, and the heartbeat's timer. Between steps the server's state moves on
//! as another device and other people would move it: messages, archives, favourites, reads, calls, notifications,
//! conversations made and gone.

use super::*;
use crate::account::MemoryCredentials;
use std::collections::BTreeMap;

/// The server's state as the harness serves it.
#[derive(Default)]
struct World {
    conversations: BTreeMap<String, serde_json::Value>,
    notifications: Vec<serde_json::Value>,
    next_id: i64,
    /// The server refuses every change (403), as it does what the account may no longer do.
    refuses: bool,
    /// The server cannot be reached: each request is heard and the connection closed with no answer.
    unreachable: bool,
    /// The pinned messages, as the shared items' list of pins answers them.
    pinned: Vec<serde_json::Value>,
    /// Each conversation's participants, by token.
    participants: BTreeMap<String, Vec<serde_json::Value>>,
}

impl World {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }

    fn message(&mut self, token: &str, actor: &str) -> serde_json::Value {
        self.system_message(token, actor, "")
    }

    fn system_message(&mut self, token: &str, actor: &str, system: &str) -> serde_json::Value {
        let id = self.id();
        let kind = if system.is_empty() { "comment" } else { "system" };
        serde_json::json!({ "id": id, "token": token, "actorType": "users", "actorId": actor, "actorDisplayName": actor,
            "timestamp": 1000 + id, "message": "Hi", "systemMessage": system, "messageType": kind })
    }

    fn add_conversation(&mut self, token: &str) {
        let last = self.message(token, "ben");
        let conversation = serde_json::json!({ "id": self.next_id, "token": token, "type": 2, "displayName": token, "participantType": 3,
            "lastActivity": last["timestamp"], "unreadMessages": 1, "lastReadMessage": 0, "isArchived": false, "isFavorite": false,
            "hasCall": false, "callStartTime": 0, "notificationLevel": 1, "notificationCalls": 1, "lastMessage": last,
            "permissions": 254 });
        self.conversations.insert(token.to_string(), conversation);
    }

    /// One change another device or another person makes.
    fn apply(&mut self, change: &Change) {
        match change {
            Change::Message { token, actor } => {
                let message = self.message(token, actor);
                if let Some(conversation) = self.conversations.get_mut(token) {
                    conversation["lastActivity"] = message["timestamp"].clone();
                    if *actor == "ann" {
                        conversation["lastReadMessage"] = message["id"].clone();
                        conversation["unreadMessages"] = 0.into();
                    } else {
                        let unread = conversation["unreadMessages"].as_u64().unwrap_or(0) + 1;
                        conversation["unreadMessages"] = unread.into();
                        // Talk unarchives on a new message where the account's unarchive mode says so.
                        conversation["isArchived"] = false.into();
                    }
                    conversation["lastMessage"] = message;
                }
            }
            Change::ReadOnly { token } => {
                let message = self.system_message(token, "ben", "read_only");
                if let Some(conversation) = self.conversations.get_mut(token) {
                    conversation["readOnly"] = 1.into();
                    conversation["lastActivity"] = message["timestamp"].clone();
                    conversation["lastMessage"] = message;
                }
            }
            Change::Archive { token, archived } => self.set(token, "isArchived", (*archived).into()),
            Change::Favourite { token, favourite } => self.set(token, "isFavorite", (*favourite).into()),
            Change::ReadElsewhere { token } => {
                if let Some(conversation) = self.conversations.get_mut(token) {
                    conversation["lastReadMessage"] = conversation["lastMessage"]["id"].clone();
                    conversation["unreadMessages"] = 0.into();
                }
            }
            Change::Call { token, on } => {
                let start = self.message(token, "ben");
                if let Some(conversation) = self.conversations.get_mut(token) {
                    conversation["hasCall"] = (*on).into();
                    if *on {
                        conversation["callStartTime"] = start["timestamp"].clone();
                    }
                }
                // Talk's call notification for the account comes with the call, and goes as it ends unanswered.
                if *on {
                    let id = self.id();
                    self.notifications.push(serde_json::json!({ "notification_id": id, "app": "spreed", "user": "ann",
                        "datetime": "2026-12-25T15:04:19+00:00", "object_type": "call", "object_id": token, "shouldNotify": true }));
                } else {
                    self.notifications.retain(|notification| !(notification["object_type"] == "call" && notification["object_id"] == token.as_str()));
                }
            }
            Change::Notify { token } => {
                let id = self.id();
                let message = self.conversations.get(token).map(|conversation| conversation["lastMessage"]["id"].clone()).unwrap_or(0.into());
                self.notifications.push(serde_json::json!({ "notification_id": id, "app": "spreed", "user": "ann",
                    "datetime": "2026-12-25T15:04:19+00:00", "object_type": "chat", "object_id": format!("{token}/{message}"), "shouldNotify": true }));
            }
            Change::NotificationGone => {
                if !self.notifications.is_empty() {
                    self.notifications.remove(0);
                }
            }
            Change::Gone { token } => {
                self.conversations.remove(token);
            }
            Change::New { token } => self.add_conversation(token),
        }
    }

    fn set(&mut self, token: &str, field: &str, value: serde_json::Value) {
        if let Some(conversation) = self.conversations.get_mut(token) {
            conversation[field] = value;
        }
    }

    /// The answer to a request, by its method and path (the query left out): a status and the OCS data. The
    /// intents' writes change the world as Talk would.
    fn answer(&mut self, line: &str) -> (u16, serde_json::Value) {
        let room = "GET /ocs/v2.php/apps/spreed/api/v4/room";
        let setting = |line: &str, field: &str| -> Option<(String, bool)> {
            let (method, path) = line.split_once(' ')?;
            let token = path.strip_prefix("/ocs/v2.php/apps/spreed/api/v4/room/")?.strip_suffix(&format!("/{field}"))?;
            Some((token.to_string(), method == "POST"))
        };
        for (field, key) in [("archive", "isArchived"), ("favorite", "isFavorite")] {
            if let Some((token, on)) = setting(line, field) {
                if self.refuses {
                    return (403, serde_json::json!({}));
                }
                self.set(&token, key, on.into());
                let answer = if field == "favorite" { serde_json::Value::Null } else { self.conversations.get(&token).cloned().unwrap_or_default() };
                return (200, answer);
            }
        }
        let chat = "/ocs/v2.php/apps/spreed/api/v1/chat/";
        if let Some(path) = line.strip_prefix("GET ").and_then(|path| path.strip_prefix(chat)) {
            return match path.split_once('/') {
                Some((_, "share")) => (200, serde_json::Value::Array(self.pinned.clone())),
                Some(_) => (404, serde_json::json!({})),
                // A conversation's newest messages: its last one.
                None => (200, serde_json::Value::Array(self.conversations.get(path).map(|conversation| conversation["lastMessage"].clone()).into_iter().collect())),
            };
        }
        if line.starts_with("PUT ") && line.contains(chat) && self.refuses {
            return (403, serde_json::json!({}));
        }
        // Marked read, here up to the newest (the request's body is not read).
        if let Some(token) = line.strip_prefix("POST ").and_then(|path| path.strip_prefix(chat)?.strip_suffix("/read")) {
            let token = token.to_string();
            if let Some(conversation) = self.conversations.get_mut(&token) {
                conversation["lastReadMessage"] = conversation["lastMessage"]["id"].clone();
                conversation["unreadMessages"] = 0.into();
                return (200, conversation.clone());
            }
        }
        // A pin hidden for the account.
        if let Some((token, message)) = line.strip_prefix("DELETE ").and_then(|path| path.strip_prefix(chat)?.strip_suffix("/pin/self")?.split_once('/')) {
            let (token, message) = (token.to_string(), message.parse::<i64>().unwrap_or(0));
            self.set(&token, "hiddenPinnedId", message.into());
            return (200, serde_json::json!({}));
        }
        if let Some(token) = line.strip_prefix(&format!("{room}/")).and_then(|path| path.strip_suffix("/participants")) {
            return (200, serde_json::Value::Array(self.participants.get(token).cloned().unwrap_or_default()));
        }
        match line {
            _ if line == room => (200, serde_json::Value::Array(self.conversations.values().cloned().collect())),
            _ if line.starts_with(&format!("{room}/")) => {
                let token = &line[room.len() + 1..];
                self.conversations.get(token).map_or((404, serde_json::json!({})), |conversation| (200, conversation.clone()))
            }
            "GET /ocs/v2.php/apps/notifications/api/v2/notifications" => (200, serde_json::Value::Array(self.notifications.clone())),
            _ if line.ends_with("/notification-state") => (200, serde_json::Value::Null),
            "GET /ocs/v2.php/apps/user_status/api/v1/user_status" => (200, serde_json::json!({ "userId": "ann", "status": "online" })),
            "PUT /ocs/v2.php/apps/user_status/api/v1/heartbeat" => (200, serde_json::json!({ "userId": "ann", "status": "online" })),
            "POST /ocs/v2.php/apps/spreed/api/v1/settings/user" => (200, serde_json::json!([])),
            _ => (404, serde_json::json!({})),
        }
    }
}

/// What another device or another person changes on the server.
#[derive(Clone, Debug)]
enum Change {
    Message { token: String, actor: &'static str },
    /// A moderator made the conversation read-only: a system message that changes it.
    ReadOnly { token: String },
    Archive { token: String, archived: bool },
    Favourite { token: String, favourite: bool },
    ReadElsewhere { token: String },
    Call { token: String, on: bool },
    Notify { token: String },
    NotificationGone,
    Gone { token: String },
    New { token: String },
}

/// What the driver observes, or a change on the server.
#[derive(Clone, Debug)]
enum Step {
    Server(Change),
    List,
    FullList,
    /// A conversation marked stale (what the apps tell the driver after the server refused something there), and
    /// fetched alone.
    Fetched(String),
    Notifications,
    /// Client Push's `notify_notification`: the notifications are fetched.
    PushNotification,
    /// Client Push's `notify_activity`: the list is fetched.
    PushActivity,
    /// The open conversation's timeline with its newest message, as the server gave it: the row follows it, and a
    /// message that changes the conversation, or someone else's in an archived one, fetches it alone.
    Newest(String),
    /// A list feed taken, as an app takes it when woken.
    Feed,
    Open(Option<String>),
    Beside(Option<String>),
    InUse(bool),
    Network(bool),
    /// A thread's own view showed it up to a reply: seen, which writes nothing by itself.
    SawThread(String, i64),
    /// A view of the conversation opened through the account's open conversations (its driver loading, waiting and
    /// telling the store its timeline and pins), or closed (`None`).
    View(Option<String>),
    /// The heartbeat's timer.
    Beat,
}

/// The writes that may happen with no intent: the protocol's, named (ARCHITECTURE.md, "The store").
const ALLOWED: [(&str, ProtocolWrite); 2] = [
    ("PUT /ocs/v2.php/apps/user_status/api/v1/heartbeat", ProtocolWrite::StatusHeartbeat),
    ("POST /ocs/v2.php/apps/spreed/api/v1/settings/user", ProtocolWrite::UnarchiveDefault),
];

/// A platform on which Vox Nubis's Unarchive default is due, so the first list may give it.
struct Platform;

impl AccountPlatform for Platform {
    fn event(&self, _event: AccountEvent) {}
    fn alerting(&self) -> Alerting {
        Alerting::default()
    }
    fn unarchive_default_due(&self, _key: &str, _unarchive: Option<talk_api::settings::Unarchive>) -> bool {
        true
    }
}

struct Replay {
    driver: AccountDriver,
    /// The account's open conversations, and the view a `Step::View` opened.
    open: crate::conversation::OpenConversations,
    view: Mutex<Option<crate::conversation::ConversationDriver>>,
    feed: Arc<crate::store::feed::ListFeed<crate::store::views::Row>>,
    _watcher: Arc<dyn Fn() + Send + Sync>,
    world: Arc<Mutex<World>>,
    requests: Arc<Mutex<Vec<String>>>,
    tickets: Arc<Mutex<Vec<IntentTicket>>>,
}

impl Replay {
    async fn new(tokens: &[&str]) -> Self {
        let mut world = World::default();
        for token in tokens {
            world.add_conversation(token);
        }
        let world = Arc::new(Mutex::new(world));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let server = serve(world.clone(), requests.clone()).await;
        let tickets = Arc::new(Mutex::new(Vec::new()));
        let noted = tickets.clone();
        let driver = AccountDriver::new(Handle::current(), Arc::new(Platform), Arc::new(MemoryCredentials::default()), "test");
        let client = Client::new(&server, "test").unwrap().signed_in(Credentials { login_name: "ann".into(), app_password: "none".into() });
        let client = driver.watching(client).on_tickets(move |ticket| noted.lock().unwrap().push(*ticket));
        let talk = TalkCapabilities {
            version: "21.0.0".into(),
            features: ["call-notification-state-api".to_string()].into(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::json!({}),
        };
        let server_version = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        let user_status = Some(talk_api::capabilities::UserStatusSupport { emoji: true, busy: true });
        let capabilities = Capabilities { server: server_version, talk: Some(talk), reference_api: false, push: None, user_status, notifications: true };
        let account = Account { server, login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        driver.state().session = Some(Session { account, client, capabilities, network: NetworkWatch::default() });
        struct Quiet;
        impl crate::store::feed::Listener for Quiet {
            fn changed(&self) {}
        }
        let feed = Arc::new(crate::store::feed::ListFeed::new(Box::new(Quiet), crate::store::views::ListView::default()));
        let woken = feed.clone();
        let watcher: Arc<dyn Fn() + Send + Sync> = Arc::new(move || woken.wake());
        driver.watch_list(Arc::downgrade(&watcher));
        let open = crate::conversation::OpenConversations::default();
        driver.watch_views(open.clone());
        Self { driver, open, view: Mutex::new(None), feed, _watcher: watcher, world, requests, tickets }
    }

    fn message(&self, token: &str) -> Option<Message> {
        let world = self.world.lock().unwrap();
        let last = world.conversations.get(token)?.get("lastMessage")?.clone();
        serde_json::from_value(last).ok()
    }

    async fn run(&self, step: &Step) {
        let driver = &self.driver;
        match step {
            Step::Server(change) => self.world.lock().unwrap().apply(change),
            Step::List | Step::PushActivity => driver.refresh(),
            Step::FullList => driver.refresh_fully(),
            Step::Fetched(token) => driver.stale(token),
            Step::Notifications | Step::PushNotification => driver.fetch_notifications(),
            Step::Newest(token) => {
                if let Some(message) = self.message(token) {
                    let newest = Some(message.id);
                    driver.timeline_held(token, &[crate::rows::Item::Message(Box::new(message))], newest, false);
                }
            }
            Step::Feed => {
                let app = driver.app();
                self.feed.take(|view, shown| app.rows(view, shown));
            }
            Step::Open(token) => drop(driver.set_open(token.as_deref())),
            Step::Beside(token) => drop(driver.set_beside(token.as_deref())),
            Step::InUse(in_use) => driver.set_in_use(*in_use),
            Step::Network(up) => driver.network_changed(*up),
            Step::SawThread(token, reply) => drop(driver.saw_thread(token, 1, *reply)),
            Step::View(token) => {
                let opened = token.as_ref().map(|token| self.open_view(&self.open, token).0);
                *self.view.lock().unwrap() = opened;
            }
            Step::Beat => driver.beat(),
        }
        self.quiet().await;
    }

    /// Waits until the server has heard nothing for a moment and no stale mark is gathering (`store::refresh`): what
    /// the step started has asked what it asks.
    async fn quiet(&self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut seen = usize::MAX;
        while Instant::now() < deadline {
            let now = self.requests.lock().unwrap().len();
            if now == seen && !self.driver.state().refresh.is_waiting() {
                return;
            }
            seen = now;
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    /// Every write the server heard and every ticket the client gave, checked against [`ALLOWED`]; how many requests
    /// there were, for the caller to see that the trace did something.
    fn check(&self, trace: &str) -> usize {
        let requests = self.requests.lock().unwrap().clone();
        let writes: Vec<&String> = requests.iter().filter(|line| !line.starts_with("GET ")).collect();
        for write in &writes {
            assert!(ALLOWED.iter().any(|(line, _)| line == write), "{trace}: an observation wrote {write}");
        }
        let tickets = self.tickets.lock().unwrap().clone();
        for ticket in &tickets {
            let allowed = ALLOWED.iter().any(|(_, write)| ticket.why() == talk_api::Why::Protocol(*write));
            assert!(allowed, "{trace}: a write with no intent carried {ticket:?}");
        }
        assert_eq!(tickets.len(), writes.len(), "{trace}: each write carried its ticket: {writes:?} {tickets:?}");
        requests.len()
    }
}

/// A server answering from `world`, noting each request's method and path (the query left out) in `requests`.
async fn serve(world: Arc<Mutex<World>>, requests: Arc<Mutex<Vec<String>>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut socket, _)) = listener.accept().await {
            let (world, requests) = (world.clone(), requests.clone());
            tokio::spawn(async move {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&request[..read]);
                let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                if line.contains("lookIntoFuture=1") {
                    // The chat's wait for new messages: nothing new, after a while, as Talk's long poll answers.
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let _ = socket.write_all(b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                }
                let line = line.split('?').next().unwrap_or_default().to_string();
                requests.lock().unwrap().push(line.clone());
                if world.lock().unwrap().unreachable {
                    return;
                }
                let (status, data) = world.lock().unwrap().answer(&line);
                let body = serde_json::json!({ "ocs": { "meta": { "status": "ok", "statuscode": status }, "data": data } }).to_string();
                let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    address
}

/// A fixed trace: a session as it goes, with what another device and other people do between the observations.
fn fixed_trace() -> Vec<Step> {
    use Change::*;
    let token = |token: &str| token.to_string();
    vec![
        Step::List,
        Step::Notifications,
        Step::Open(Some(token("a"))),
        Step::View(Some(token("a"))),
        Step::InUse(true),
        Step::Server(Message { token: token("a"), actor: "ben" }),
        Step::Newest(token("a")),
        Step::Server(Message { token: token("a"), actor: "ann" }),
        Step::Newest(token("a")),
        Step::Server(Archive { token: token("b"), archived: true }),
        Step::PushActivity,
        Step::Feed,
        Step::Server(Message { token: token("b"), actor: "ann" }),
        Step::Fetched(token("b")),
        Step::Open(Some(token("b"))),
        Step::View(Some(token("b"))),
        Step::Newest(token("b")),
        Step::Server(Archive { token: token("b"), archived: true }),
        Step::List,
        Step::Server(Message { token: token("b"), actor: "ben" }),
        Step::Server(Notify { token: token("b") }),
        Step::PushNotification,
        Step::Newest(token("b")),
        Step::List,
        Step::Server(ReadElsewhere { token: token("b") }),
        Step::List,
        Step::Server(Favourite { token: token("c"), favourite: true }),
        Step::Fetched(token("c")),
        Step::Server(ReadOnly { token: token("b") }),
        Step::Newest(token("b")),
        Step::Feed,
        Step::SawThread(token("b"), 2),
        Step::Server(Call { token: token("c"), on: true }),
        Step::List,
        Step::Beside(Some(token("c"))),
        Step::Server(Call { token: token("c"), on: false }),
        Step::FullList,
        Step::Beside(None),
        Step::Server(Gone { token: token("a") }),
        Step::Fetched(token("a")),
        Step::Server(New { token: token("d") }),
        Step::FullList,
        Step::Server(NotificationGone),
        Step::Notifications,
        Step::Network(false),
        Step::Network(true),
        Step::InUse(false),
        Step::Beat,
        Step::InUse(true),
        Step::Open(None),
        Step::View(None),
        Step::List,
    ]
}

/// A small, seeded pseudo-random source (xorshift), so a failing run is run again by its seed.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

fn random_trace(seed: u64, length: usize) -> Vec<Step> {
    let mut random = Seeded(seed);
    let tokens = ["a", "b", "c", "d", "e"];
    (0..length)
        .map(|_| {
            let token = tokens[random.below(tokens.len())].to_string();
            let yes = random.below(2) == 0;
            match random.below(23) {
                22 => Step::View(yes.then_some(token)),
                20 => Step::Server(Change::ReadOnly { token }),
                21 => Step::Feed,
                0 => Step::Server(Change::Message { token, actor: if yes { "ann" } else { "ben" } }),
                1 => Step::Server(Change::Archive { token, archived: yes }),
                2 => Step::Server(Change::Favourite { token, favourite: yes }),
                3 => Step::Server(Change::ReadElsewhere { token }),
                4 => Step::Server(Change::Call { token, on: yes }),
                5 => Step::Server(Change::Notify { token }),
                6 => Step::Server(Change::NotificationGone),
                7 => Step::Server(if yes { Change::Gone { token } } else { Change::New { token } }),
                8 => Step::List,
                9 => Step::FullList,
                10 => Step::Fetched(token),
                11 => Step::Notifications,
                12 => Step::PushNotification,
                13 => Step::PushActivity,
                14 => Step::Newest(token),
                15 => Step::Open(yes.then_some(token)),
                16 => Step::Beside(yes.then_some(token)),
                17 => Step::InUse(yes),
                18 => Step::SawThread(token, random.below(3) as i64),
                _ => {
                    if yes {
                        Step::Beat
                    } else {
                        Step::Network(random.below(2) == 0)
                    }
                }
            }
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn observing_never_writes() {
    let mut traces: Vec<(String, Vec<Step>)> = vec![("the fixed trace".into(), fixed_trace())];
    for seed in [0x5eed_0001_u64, 0x5eed_0002, 0x5eed_0003] {
        traces.push((format!("random trace {seed:#x}"), random_trace(seed, 60)));
    }
    for (name, trace) in traces {
        let replay = Replay::new(&["a", "b", "c"]).await;
        for step in &trace {
            replay.run(step).await;
        }
        let asked = replay.check(&name);
        assert!(asked > 0, "{name}: the driver asked the server nothing");
        if name == "the fixed trace" {
            let requests = replay.requests.lock().unwrap().clone();
            let fetched = |token: &str| requests.contains(&format!("GET /ocs/v2.php/apps/spreed/api/v4/room/{token}"));
            assert!(fetched("b") && fetched("a"), "the new events fetched their conversations alone: {requests:?}");
        }
        // Signing out is the person's: its revocation comes after the check.
        replay.driver.sign_out();
    }
}

#[tokio::test]
async fn the_harness_sees_a_write_and_its_ticket() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::Beat).await;
    replay.run(&Step::List).await;
    let requests = replay.requests.lock().unwrap().clone();
    assert!(requests.contains(&ALLOWED[0].0.to_string()), "the heartbeat's timer beat: {requests:?}");
    assert!(requests.contains(&"GET /ocs/v2.php/apps/spreed/api/v4/room".to_string()));
    let tickets = replay.tickets.lock().unwrap().clone();
    assert!(tickets.contains(&IntentTicket::protocol(ProtocolWrite::StatusHeartbeat)), "{tickets:?}");
    replay.check("a beat and a list");
    // A person's write, which no observation makes, is seen and refused by the check.
    let client = replay.driver.session().unwrap().client;
    let _ = client.set_favorite(&IntentTicket::person(), "a", true).await;
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| replay.check("a favourite")));
    assert!(refused.is_err(), "the check catches a write that is not the protocol's");
    replay.driver.sign_out();
}

// The intents, on the same harness: what the person does goes through `act`, and its outcome is the server's.

impl Replay {
    fn key(&self, token: &str) -> ConversationKey {
        self.driver.key(token).unwrap()
    }

    /// The writes but the protocol's.
    fn writes(&self) -> Vec<String> {
        let protocol = |line: &String| ALLOWED.iter().any(|(allowed, _)| allowed == line);
        self.requests.lock().unwrap().iter().filter(|line| !line.starts_with("GET ") && !protocol(line)).cloned().collect()
    }

    fn asked(&self, line: &str) -> usize {
        self.requests.lock().unwrap().iter().filter(|asked| *asked == line).count()
    }
}

const LIST: &str = "GET /ocs/v2.php/apps/spreed/api/v4/room";

#[tokio::test]
async fn an_archive_refused_shows_the_server_value_and_says_why() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    replay.world.lock().unwrap().refuses = true;
    let origin = Origin::Person(crate::store::Gesture::Menu);
    let archive = Action::SetArchived { conversation: replay.key("a"), archived: true };
    let refused = replay.driver.act_and_wait(origin, archive).await.unwrap_err();
    assert_eq!(refused.status(), Some(403));
    assert!(!replay.driver.conversation("a").unwrap().is_archived, "the server's value shows again");
    let words = crate::failure::say(crate::failure::Action::Archive, &refused);
    assert_eq!(words, "Only moderators can change this.", "the core's words for a refusal");
    replay.driver.sign_out();
}

#[tokio::test]
async fn a_refusal_fetches_the_conversation_not_the_list() {
    let replay = Replay::new(&["a", "b"]).await;
    replay.run(&Step::List).await;
    let lists = replay.asked(LIST);
    replay.world.lock().unwrap().refuses = true;
    let favourite = Action::SetFavorite { conversation: replay.key("a"), favorite: true };
    let _ = replay.driver.act_and_wait(Origin::Person(crate::store::Gesture::Click), favourite).await;
    replay.quiet().await;
    assert_eq!(replay.asked(&format!("{LIST}/a")), 1, "the conversation, alone");
    assert_eq!(replay.asked(LIST), lists, "not the list");
    assert!(!replay.driver.conversation("a").unwrap().is_favorite);
    replay.driver.sign_out();
}

#[tokio::test]
async fn two_archives_before_the_first_left_send_only_the_last() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    let origin = || Origin::Person(crate::store::Gesture::Menu);
    // Archived, and taken back at once, before the first request left (this runtime runs one task at a time).
    replay.driver.act(origin(), Action::SetArchived { conversation: replay.key("a"), archived: true });
    assert!(replay.driver.conversation("a").unwrap().is_archived, "shown at once");
    let undone = replay.driver.act_and_wait(origin(), Action::SetArchived { conversation: replay.key("a"), archived: false }).await;
    assert!(undone.is_ok());
    assert_eq!(replay.writes(), ["DELETE /ocs/v2.php/apps/spreed/api/v4/room/a/archive"], "the first went unsent");
    assert!(!replay.driver.conversation("a").unwrap().is_archived);
    let tickets = replay.tickets.lock().unwrap().clone();
    let whys: Vec<talk_api::Why> = tickets.iter().map(|ticket| ticket.why()).filter(|why| !matches!(why, talk_api::Why::Protocol(_))).collect();
    assert_eq!(whys, [talk_api::Why::Person], "the intent's ticket");
    replay.driver.sign_out();
}

#[tokio::test]
async fn a_message_from_someone_else_in_an_archived_conversation_fetches_it() {
    let replay = Replay::new(&["a"]).await;
    replay.world.lock().unwrap().apply(&Change::Archive { token: "a".into(), archived: true });
    replay.run(&Step::List).await;
    replay.run(&Step::Open(Some("a".into()))).await;
    assert!(replay.driver.conversation("a").unwrap().is_archived);
    // Ben writes; Talk unarchives as it posts it. The open timeline hears it at once, the list not until its poll.
    replay.world.lock().unwrap().apply(&Change::Message { token: "a".into(), actor: "ben" });
    replay.run(&Step::Newest("a".into())).await;
    assert_eq!(replay.asked(&format!("{LIST}/a")), 1);
    assert!(!replay.driver.conversation("a").unwrap().is_archived, "back in Conversations without waiting for the list");
    replay.check("an archived conversation brought back");
    replay.driver.sign_out();
}

#[tokio::test]
async fn a_message_of_ones_own_in_an_archived_conversation_fetches_nothing() {
    let replay = Replay::new(&["a"]).await;
    replay.world.lock().unwrap().apply(&Change::Archive { token: "a".into(), archived: true });
    replay.run(&Step::List).await;
    replay.run(&Step::Open(Some("a".into()))).await;
    // Written in another client of the account's: Talk keeps it archived, and nothing is fetched.
    replay.world.lock().unwrap().apply(&Change::Message { token: "a".into(), actor: "ann" });
    replay.world.lock().unwrap().apply(&Change::Archive { token: "a".into(), archived: true });
    replay.run(&Step::Newest("a".into())).await;
    assert_eq!(replay.asked(&format!("{LIST}/a")), 0);
    assert!(replay.driver.conversation("a").unwrap().is_archived);
    replay.check("one's own message");
    replay.driver.sign_out();
}

// Offline (D5): what shows at once waits for the server; what waits for the answer fails at once.

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_archive_offline_shows_at_once_and_goes_when_the_server_answers() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    replay.world.lock().unwrap().unreachable = true;
    let archive = Action::SetArchived { conversation: replay.key("a"), archived: true };
    let driver = replay.driver.clone();
    let outcome = tokio::spawn(async move { driver.act_and_wait(Origin::Person(crate::store::Gesture::Menu), archive).await });
    replay.quiet().await;
    assert_eq!(replay.writes(), ["POST /ocs/v2.php/apps/spreed/api/v4/room/a/archive"], "tried once");
    assert!(replay.driver.conversation("a").unwrap().is_archived, "shown at once, and kept while the server is out of reach");
    assert!(!outcome.is_finished(), "the caller hears nothing yet: it waits for the server");
    assert!(replay.driver.waiting_for_server().contains("a"), "its row has the waiting look");
    // A list that cannot be fetched changes nothing; neither does the next intent on the same row, which waits behind.
    replay.run(&Step::List).await;
    assert!(replay.driver.conversation("a").unwrap().is_archived);
    // The server answers again: the first list's answer sends what waited, once.
    replay.world.lock().unwrap().unreachable = false;
    replay.run(&Step::List).await;
    let acted = tokio::time::timeout(Duration::from_secs(5), outcome).await.expect("answered").expect("ran");
    assert!(acted.is_ok(), "{acted:?}");
    assert_eq!(replay.writes(), ["POST /ocs/v2.php/apps/spreed/api/v4/room/a/archive"; 2], "sent again once the server answered");
    assert_eq!(replay.world.lock().unwrap().conversations["a"]["isArchived"], true);
    assert!(replay.driver.conversation("a").unwrap().is_archived);
    assert!(replay.driver.waiting_for_server().is_empty(), "sent: the waiting look goes");
    replay.driver.sign_out();
}

/// The account's summary is the list as it shows: a conversation read here leaves the count at once (the server out
/// of reach, even), one muted on another device at the next list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_summary_counts_the_list_as_it_shows() {
    let replay = Replay::new(&["a", "b", "c"]).await;
    replay.run(&Step::List).await;
    let counted = || replay.driver.summary().unread_conversations;
    assert_eq!(counted(), 3, "each has a message on every-message notifications");
    replay.world.lock().unwrap().unreachable = true;
    let up_to = replay.world.lock().unwrap().conversations["a"]["lastMessage"]["id"].as_i64().unwrap();
    let read = Action::MarkRead { conversation: replay.key("a"), up_to };
    let driver = replay.driver.clone();
    let _outcome = tokio::spawn(async move { driver.act_and_wait(Origin::Person(crate::store::Gesture::Seen), read).await });
    replay.quiet().await;
    assert_eq!(counted(), 2, "read here: gone from the count at once");
    replay.world.lock().unwrap().unreachable = false;
    replay.world.lock().unwrap().conversations.get_mut("b").unwrap()["notificationLevel"] = 3.into();
    replay.run(&Step::List).await;
    let summary = replay.driver.summary();
    assert_eq!((summary.unread_conversations, summary.first_unread.as_deref()), (1, Some("c")), "b muted elsewhere");
    assert_eq!(summary.badge, crate::store::summary::Badge::Unread);
    // A call rings, from its call notification: the badge is the ring's, from the store's rings.
    replay.run(&Step::Notifications).await;
    replay.run(&Step::Server(Change::Call { token: "c".into(), on: true })).await;
    replay.run(&Step::List).await;
    replay.run(&Step::Notifications).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while replay.driver.ringing().is_empty() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(replay.driver.summary().badge, crate::store::summary::Badge::Ringing);
    replay.driver.sign_out();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_intent_waiting_for_the_server_past_the_limit_is_dropped_with_its_words() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    replay.world.lock().unwrap().unreachable = true;
    let favourite = Action::SetFavorite { conversation: replay.key("a"), favorite: true };
    let driver = replay.driver.clone();
    let outcome = tokio::spawn(async move { driver.act_and_wait(Origin::Person(crate::store::Gesture::Click), favourite).await });
    replay.quiet().await;
    assert!(replay.driver.conversation("a").unwrap().is_favorite);
    replay.driver.expire_offline_at(Instant::now() + crate::store::intents::OFFLINE_LIMIT - Duration::from_secs(5));
    assert!(replay.driver.conversation("a").unwrap().is_favorite, "not yet");
    replay.driver.expire_offline_at(Instant::now() + crate::store::intents::OFFLINE_LIMIT);
    let failed = tokio::time::timeout(Duration::from_secs(5), outcome).await.expect("answered").expect("ran").unwrap_err();
    assert!(!replay.driver.conversation("a").unwrap().is_favorite, "the server's value shows again");
    assert_eq!(crate::failure::Kind::of(&failed), crate::failure::Kind::Unreachable, "why it failed, for the caller's words");
    // The server back, nothing more goes.
    replay.world.lock().unwrap().unreachable = false;
    replay.run(&Step::List).await;
    assert_eq!(replay.writes(), ["POST /ocs/v2.php/apps/spreed/api/v4/room/a/favorite"], "dropped unsent");
    replay.driver.sign_out();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_intent_out_of_reach_again_after_its_limit_ran_is_dropped_at_once() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    replay.world.lock().unwrap().unreachable = true;
    let favourite = Action::SetFavorite { conversation: replay.key("a"), favorite: true };
    let driver = replay.driver.clone();
    let outcome = tokio::spawn(async move { driver.act_and_wait(Origin::Person(crate::store::Gesture::Click), favourite).await });
    replay.quiet().await;
    // It first found the server out of reach longer ago than the limit, and its timer ran while it went again (the
    // server answered a list in between); now it finds the server out of reach once more.
    let intent = {
        let mut state = replay.driver.state();
        let queued = state.intents.entries().iter().find(|queued| matches!(queued.intent.action, Action::SetFavorite { .. })).expect("queued");
        let intent = queued.intent.clone();
        state.intents.offline_since(intent.id, Instant::now() - crate::store::intents::OFFLINE_LIMIT * 2);
        let sent = state.list.tick();
        state.intents.sent(intent.id, sent);
        intent
    };
    replay.driver.wait_for_server(&intent, talk_api::Error::Status { what: "favouriting", status: 503, message: None });
    let failed = tokio::time::timeout(Duration::from_secs(5), outcome).await.expect("answered").expect("ran").unwrap_err();
    assert_eq!(crate::failure::Kind::of(&failed), crate::failure::Kind::Maintenance, "dropped with its last failure's words (a 503)");
    assert!(!replay.driver.conversation("a").unwrap().is_favorite, "the server's value shows again");
    assert!(replay.driver.waiting_for_server().is_empty());
    replay.driver.sign_out();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_for_the_answer_fails_at_once_offline() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    replay.world.lock().unwrap().unreachable = true;
    let leave = Action::Leave { conversation: replay.key("a") };
    let failed = tokio::time::timeout(Duration::from_secs(10), replay.driver.act_and_wait(Origin::Person(crate::store::Gesture::Menu), leave)).await.expect("at once").unwrap_err();
    assert_eq!(crate::failure::Kind::of(&failed), crate::failure::Kind::Unreachable);
    assert!(replay.driver.conversation("a").is_some(), "still listed");
    replay.world.lock().unwrap().unreachable = false;
    replay.run(&Step::List).await;
    assert_eq!(replay.writes(), ["DELETE /ocs/v2.php/apps/spreed/api/v4/room/a/participants/self"], "not sent again");
    replay.driver.sign_out();
}

// The open conversation's views draw the store (stage 4a): the conversation, what may be done there, its pin.

/// A view of an open conversation, keeping what it hears.
#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl crate::conversation::ConversationPlatform for Heard {
    fn event(&self, event: crate::conversation::ConversationEvent) {
        use crate::conversation::ConversationEvent;
        let name = match event {
            ConversationEvent::Timeline(_) => "timeline".to_string(),
            ConversationEvent::Changed => "changed".into(),
            ConversationEvent::EditFailed { .. } => "edit failed".into(),
            other => format!("{other:?}"),
        };
        self.0.lock().unwrap().push(name);
    }
}

impl Heard {
    fn heard(&self, name: &str) -> bool {
        self.0.lock().unwrap().iter().any(|heard| heard == name)
    }
}

impl Replay {
    /// A view of `token` opened as an app opens it, through the account's open conversations.
    fn open_view(&self, open: &crate::conversation::OpenConversations, token: &str) -> (crate::conversation::ConversationDriver, Arc<Heard>) {
        let heard = Arc::new(Heard::default());
        let folder = std::env::temp_dir().join(format!("vox-replay-{}-{}", std::process::id(), self.world.lock().unwrap().id()));
        let files = crate::files::AccountFiles::new(crate::files::Paths::under(&folder));
        let session = self.driver.session().unwrap();
        let opening = crate::conversation::Opening { local_previews: false, shown: true };
        let view = open.open(Handle::current(), heard.clone(), Arc::new(crate::session::PathReferences), files, &session, token, opening);
        (view, heard)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_opens_again_from_its_cache() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    let open = replay.open.clone();
    let (view, heard) = replay.open_view(&open, "a");
    replay.quiet().await;
    assert!(heard.heard("timeline"));
    drop(view);
    replay.quiet().await;
    // The conversation's timeline as kept on the device, from an earlier look.
    let folder = std::env::temp_dir().join(format!("vox-replay-{}-{}", std::process::id(), replay.world.lock().unwrap().id()));
    let paths = crate::files::Paths::under(&folder);
    let session = replay.driver.session().unwrap();
    let kept = replay.message("a").unwrap();
    let file = crate::files::AccountFiles::new(paths.clone()).conversation_file(&paths.cache, "timeline", &session.account.key(), "a");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, crate::files::timeline_cache(&[crate::timeline::CachedRun { from: kept.id, to: i64::MAX, messages: vec![kept] }])).unwrap();
    // Opened again, the cached timeline tells the store as it opens, and the store asks which conversations are open:
    // the opening holds nothing the store waits for.
    let (sender, opened) = std::sync::mpsc::channel();
    let (handle, open_there) = (Handle::current(), open.clone());
    std::thread::spawn(move || {
        let heard = Arc::new(Heard::default());
        let files = crate::files::AccountFiles::new(crate::files::Paths::under(&folder));
        let opening = crate::conversation::Opening { local_previews: false, shown: true };
        let view = open_there.open(handle, heard.clone(), Arc::new(crate::session::PathReferences), files, &session, "a", opening);
        let _ = sender.send((view, heard));
    });
    let (_view, heard) = opened.recv_timeout(Duration::from_secs(10)).expect("the conversation opens");
    assert!(heard.0.lock().unwrap().first().is_some_and(|first| first == "timeline"), "the cached timeline shows first");
    assert!(open.is_open("a"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_action_updates_here_in_every_view() {
    let replay = Replay::new(&["a"]).await;
    replay.run(&Step::List).await;
    let open = replay.open.clone();
    replay.run(&Step::Open(Some("a".into()))).await;
    // The main window's timeline and the call's chat: two views of one conversation.
    let (main, main_heard) = replay.open_view(&open, "a");
    let (panel, panel_heard) = replay.open_view(&open, "a");
    replay.quiet().await;
    assert!(main_heard.heard("timeline") && panel_heard.heard("timeline"));
    assert_eq!(replay.driver.open_view("a").unwrap().here.silence, None, "the account may write");
    // A moderator makes it read-only on another device; an edit here is refused for it.
    let edited = replay.message("a").unwrap().id;
    {
        let mut world = replay.world.lock().unwrap();
        world.apply(&Change::ReadOnly { token: "a".into() });
        world.refuses = true;
    }
    main.send(crate::conversation::Command::Edit { id: edited, text: "Changed".into() });
    replay.quiet().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(main_heard.heard("edit failed") && !panel_heard.heard("edit failed"), "the refusal to the view that asked");
    assert_eq!(replay.asked(&format!("{LIST}/a")), 1, "the store fetched the conversation alone");
    assert_eq!(replay.driver.open_view("a").unwrap().here.silence, Some(crate::allowed::Silence::ReadOnly), "what may be done follows");
    assert!(main_heard.heard("changed") && panel_heard.heard("changed"), "every view heard it changed, to draw it again");
    drop((main, panel));
    replay.driver.sign_out();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_pin_hidden_on_another_device_goes_at_the_next_list() {
    let replay = Replay::new(&["a"]).await;
    {
        let mut world = replay.world.lock().unwrap();
        let pinned = serde_json::json!({ "id": 5, "token": "a", "actorType": "users", "actorId": "ben", "actorDisplayName": "ben",
            "timestamp": 1001, "message": "Pinned", "messageType": "comment",
            "metaData": { "pinnedActorType": "users", "pinnedActorId": "ben", "pinnedAt": 1001 } });
        world.pinned = vec![pinned];
        world.set("a", "lastPinnedId", 5.into());
        world.set("a", "hiddenPinnedId", 0.into());
    }
    replay.run(&Step::List).await;
    let open = replay.open.clone();
    replay.run(&Step::Open(Some("a".into()))).await;
    let (view, heard) = replay.open_view(&open, "a");
    replay.quiet().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(replay.driver.open_view("a").unwrap().pin.map(|pin| pin.id), Some(5), "the pins asked for once the conversation had one");
    assert!(heard.heard("changed"), "the view heard its pin came");
    heard.0.lock().unwrap().clear();
    // Hidden on another device: the next list says so, and the bar goes.
    replay.world.lock().unwrap().set("a", "hiddenPinnedId", 5.into());
    replay.run(&Step::List).await;
    assert_eq!(replay.driver.open_view("a").unwrap().pin, None);
    assert!(heard.heard("changed"));
    replay.check("a pin hidden elsewhere");
    drop(view);
    replay.driver.sign_out();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hiding_the_pin_here_shows_at_once_and_is_the_persons_intent() {
    let replay = Replay::new(&["a"]).await;
    {
        let mut world = replay.world.lock().unwrap();
        world.pinned = vec![serde_json::json!({ "id": 5, "token": "a", "actorType": "users", "actorId": "ben", "timestamp": 1001,
            "message": "Pinned", "messageType": "comment", "metaData": { "pinnedActorType": "users", "pinnedActorId": "ben", "pinnedAt": 1001 } })];
        world.set("a", "lastPinnedId", 5.into());
    }
    replay.run(&Step::List).await;
    let open = replay.open.clone();
    let (view, _heard) = replay.open_view(&open, "a");
    replay.quiet().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(replay.driver.open_view("a").unwrap().pin.is_some());
    replay.driver.act(Origin::Person(crate::store::Gesture::Click), Action::HidePin { conversation: replay.key("a"), message: 5 });
    assert_eq!(replay.driver.open_view("a").unwrap().pin, None, "gone at once");
    replay.quiet().await;
    assert_eq!(replay.writes(), ["DELETE /ocs/v2.php/apps/spreed/api/v1/chat/a/5/pin/self"]);
    // A list from before the server took it does not bring the bar back.
    replay.run(&Step::List).await;
    assert_eq!(replay.driver.open_view("a").unwrap().pin, None, "the pending hide holds");
    drop(view);
    replay.driver.sign_out();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_participant_promoted_elsewhere_reaches_every_view_at_the_next_list() {
    let replay = Replay::new(&["a"]).await;
    let person = |attendee: i64, name: &str, kind: u8| {
        serde_json::json!({ "attendeeId": attendee, "actorType": "users", "actorId": name, "displayName": name, "participantType": kind })
    };
    replay.world.lock().unwrap().participants.insert("a".into(), vec![person(1, "ann", 1), person(2, "ben", 3)]);
    replay.run(&Step::List).await;
    let open = replay.open.clone();
    replay.run(&Step::Open(Some("a".into()))).await;
    let (main, main_heard) = replay.open_view(&open, "a");
    let (panel, panel_heard) = replay.open_view(&open, "a");
    replay.quiet().await;
    let fetched = || replay.asked(&format!("{LIST}/a/participants"));
    assert_eq!(replay.driver.open_view("a").unwrap().people, None, "no view wants them yet");
    // The header and the details both want them: one fetch.
    replay.driver.want_participants("a", false);
    replay.driver.want_participants("a", false);
    replay.quiet().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fetched(), 1);
    let moderators = |replay: &Replay| {
        let people = replay.driver.open_view("a").unwrap().people.unwrap().known.unwrap();
        people.people.iter().filter(|person| person.participant_type.is_moderator()).count()
    };
    assert_eq!(moderators(&replay), 1);
    assert!(main_heard.heard("changed") && panel_heard.heard("changed"), "every view heard they came");
    main_heard.0.lock().unwrap().clear();
    panel_heard.0.lock().unwrap().clear();
    // Ben made a moderator on another device: the list's last message says so, and they are fetched again.
    {
        let mut world = replay.world.lock().unwrap();
        world.participants.insert("a".into(), vec![person(1, "ann", 1), person(2, "ben", 2)]);
        let notice = world.system_message("a", "ann", "moderator_promoted");
        world.set("a", "lastMessage", notice);
    }
    replay.run(&Step::List).await;
    replay.quiet().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fetched(), 2);
    assert_eq!(moderators(&replay), 2, "both views draw the promotion");
    assert!(main_heard.heard("changed") && panel_heard.heard("changed"));
    // A list that says nothing new about who is in fetches nothing.
    replay.run(&Step::List).await;
    replay.quiet().await;
    assert_eq!(fetched(), 2);
    // A change made here fetches them again.
    replay.driver.participants_changed("a");
    replay.quiet().await;
    assert_eq!(fetched(), 3);
    replay.check("participants");
    drop((main, panel));
    replay.driver.sign_out();
}
