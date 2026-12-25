//! The replay harness (docs/store.md, 5): the account's driver fed what it observes, with no intent, against a
//! server that notes every request and a client that notes every write's ticket. `observing_never_writes` runs a
//! fixed trace and seeded random ones through it; each later stage adds its new kinds of event as steps.
//!
//! What the driver observes, as steps: lists (incremental and full), a conversation fetched again, the
//! notifications, Client Push's events (which name nothing, so they are a fetch of the notifications or of the list),
//! the open conversation's newest messages, the conversation opened, shown beside a call or left, the window in use or
//! not, the network, the threads' unseen replies, and the heartbeat's timer. Between steps the server's state moves on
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
}

impl World {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }

    fn message(&mut self, token: &str, actor: &str) -> serde_json::Value {
        let id = self.id();
        serde_json::json!({ "id": id, "token": token, "actorType": "users", "actorId": actor, "actorDisplayName": actor,
            "timestamp": 1000 + id, "message": "Hi", "systemMessage": "", "messageType": "comment" })
    }

    fn add_conversation(&mut self, token: &str) {
        let last = self.message(token, "ben");
        let conversation = serde_json::json!({ "id": self.next_id, "token": token, "type": 2, "displayName": token, "participantType": 3,
            "lastActivity": last["timestamp"], "unreadMessages": 1, "lastReadMessage": 0, "isArchived": false, "isFavorite": false,
            "hasCall": false, "callStartTime": 0, "notificationLevel": 1, "notificationCalls": 1, "lastMessage": last });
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

    /// The answer to a request, by its method and path (the query left out): a status and the OCS data.
    fn answer(&self, line: &str) -> (u16, serde_json::Value) {
        let room = "GET /ocs/v2.php/apps/spreed/api/v4/room";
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
    /// A conversation fetched again (what the apps hand the driver after a system message that changes it).
    Fetched(String),
    Notifications,
    /// Client Push's `notify_notification`: the notifications are fetched.
    PushNotification,
    /// Client Push's `notify_activity`: the list is fetched.
    PushActivity,
    /// The open conversation's newest message, as its timeline has it.
    Newest(String),
    Open(Option<String>),
    Beside(Option<String>),
    InUse(bool),
    Network(bool),
    ThreadsUnread(String, u32),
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
        let capabilities = Capabilities { server: server_version, talk: Some(talk), reference_api: false, push: None, user_status };
        let account = Account { server, login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        driver.state().session = Some(Session { account, client, capabilities, network: NetworkWatch::default() });
        Self { driver, world, requests, tickets }
    }

    fn message(&self, token: &str) -> Option<Message> {
        let world = self.world.lock().unwrap();
        let last = world.conversations.get(token)?.get("lastMessage")?.clone();
        serde_json::from_value(last).ok()
    }

    fn conversation(&self, token: &str) -> Option<Conversation> {
        let world = self.world.lock().unwrap();
        serde_json::from_value(world.conversations.get(token)?.clone()).ok()
    }

    async fn run(&self, step: &Step) {
        let driver = &self.driver;
        match step {
            Step::Server(change) => self.world.lock().unwrap().apply(change),
            Step::List | Step::PushActivity => driver.refresh(),
            Step::FullList => driver.refresh_fully(),
            Step::Fetched(token) => {
                if let Some(conversation) = self.conversation(token) {
                    driver.hold_change(conversation);
                }
            }
            Step::Notifications | Step::PushNotification => driver.fetch_notifications(),
            Step::Newest(token) => {
                if let Some(message) = self.message(token) {
                    driver.timeline_newest(token, &message);
                }
            }
            Step::Open(token) => drop(driver.set_open(token.as_deref())),
            Step::Beside(token) => drop(driver.set_beside(token.as_deref())),
            Step::InUse(in_use) => driver.set_in_use(*in_use),
            Step::Network(up) => driver.network_changed(*up),
            Step::ThreadsUnread(token, replies) => drop(driver.threads_unread(token, *replies)),
            Step::Beat => driver.beat(),
        }
        self.quiet().await;
    }

    /// Waits until the server has heard nothing for a moment: what the step started has asked what it asks.
    async fn quiet(&self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut seen = usize::MAX;
        while Instant::now() < deadline {
            let now = self.requests.lock().unwrap().len();
            if now == seen {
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
                let line = line.split('?').next().unwrap_or_default().to_string();
                requests.lock().unwrap().push(line.clone());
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
        Step::InUse(true),
        Step::Server(Message { token: token("a"), actor: "ben" }),
        Step::Newest(token("a")),
        Step::Server(Message { token: token("a"), actor: "ann" }),
        Step::Newest(token("a")),
        Step::Server(Archive { token: token("b"), archived: true }),
        Step::PushActivity,
        Step::Server(Message { token: token("b"), actor: "ann" }),
        Step::Fetched(token("b")),
        Step::Open(Some(token("b"))),
        Step::Newest(token("b")),
        Step::Server(Message { token: token("b"), actor: "ben" }),
        Step::Server(Notify { token: token("b") }),
        Step::PushNotification,
        Step::Newest(token("b")),
        Step::List,
        Step::Server(ReadElsewhere { token: token("b") }),
        Step::List,
        Step::Server(Favourite { token: token("c"), favourite: true }),
        Step::Fetched(token("c")),
        Step::ThreadsUnread(token("b"), 2),
        Step::Server(Call { token: token("c"), on: true }),
        Step::List,
        Step::Beside(Some(token("c"))),
        Step::Server(Call { token: token("c"), on: false }),
        Step::FullList,
        Step::Beside(None),
        Step::Server(Gone { token: token("a") }),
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
            match random.below(20) {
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
                18 => Step::ThreadsUnread(token, random.below(3) as u32),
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
