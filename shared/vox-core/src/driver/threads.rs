//! The threads in the store as the account's driver runs them (`store::threads`; docs/store.md, the threads stage):
//! the Threads list a view wants, read from the disk then fetched, a thread's page for the pane, and the views told
//! when either changes (`ConversationEvent::Threads`). Renaming a thread and its level are intents
//! ([`AccountDriver::rename_thread`], [`AccountDriver::set_thread_level`]), run by the intents' queue with the rest.

use super::*;
use crate::store::intents::Gesture;
use crate::store::threads::{ThreadPage, ThreadsView};
use talk_api::conversations::NotificationLevel;
use talk_api::threads::ThreadInfo;

/// How many of a thread's messages a page brings: the newest at first, then older ones as the person scrolls up.
pub const THREAD_PAGE: u32 = 100;

/// How many threads the list asks for: the most Talk gives at once.
const RECENT: u32 = 50;

impl AccountDriver {
    /// A view of `token` wants its threads (the Threads list or popover opened): it draws [`AccountDriver::threads`]
    /// at once, the list kept on disk where nothing is known in this run, and again as each view hears
    /// `ConversationEvent::Threads`: the server's list, and as the timeline changes it.
    pub fn want_threads(&self, token: &str) {
        let (wanted, account) = {
            let mut state = self.state();
            let account = Self::account_now(&state);
            (state.threads.want_list(token), account)
        };
        if let (true, Some(files), Some(account)) = (wanted.read_cache, self.files(), account) {
            let (driver, token) = (self.clone(), token.to_string());
            self.spawn(async move {
                let read = tokio::task::spawn_blocking({
                    let token = token.clone();
                    move || files.cached_threads(&account, &token)
                })
                .await;
                let Ok(infos) = read else { return };
                if driver.state().threads.cached(&token, infos) {
                    driver.threads_changed(&token);
                }
            });
        }
        if wanted.fetch {
            self.fetch_threads(token);
        }
    }

    /// What a view draws of `token`'s threads, with each one's new replies as the read state counts them; none while
    /// no view wanted them.
    pub fn threads(&self, token: &str) -> Option<ThreadsView> {
        let state = self.state();
        let unread = state.list.reads().reading(token).threads;
        state.threads.list(token, &unread)
    }

    /// Thread `root` of `token` as it shows (the list's, or a page's), where it is known.
    pub fn thread(&self, token: &str, root: i64) -> Option<ThreadInfo> {
        self.state().threads.thread(token, root)
    }

    /// A view wants thread `root` of `token` (the pane opened, or shown again): it draws
    /// [`AccountDriver::thread_page`] at once (what the timeline holds of it), and again as it hears
    /// `ConversationEvent::Threads`: the server's newest page and the thread itself.
    pub fn want_thread(&self, token: &str, root: i64) {
        if self.state().threads.want_page(token, root) {
            self.fetch_thread_page(token, root, None);
        }
    }

    /// No view shows thread `root` of `token` any more.
    pub fn unwant_thread(&self, token: &str, root: i64) {
        self.state().threads.unwant_page(token, root);
    }

    /// The page before the oldest message shown of thread `root`, where there are older ones and none is on its way.
    pub fn older_thread(&self, token: &str, root: i64) {
        let before = self.state().threads.older(token, root);
        if let Some(before) = before {
            self.fetch_thread_page(token, root, Some(before));
        }
    }

    /// What a view draws of thread `root` of `token`; none while no view wants it.
    pub fn thread_page(&self, token: &str, root: i64) -> Option<ThreadPage> {
        self.state().threads.page(token, root)
    }

    /// Renames a thread, as the person asked: the title shows at once in every view, and the server's answer (the
    /// thread) or its refusal ends it; the caller says a refusal. Refused before asking where the core refuses the
    /// title (`threads::rename_refusal`).
    pub async fn rename_thread(&self, token: &str, root: i64, title: &str, gesture: Gesture) -> talk_api::Result<Acted> {
        let Some(conversation) = self.key(token) else { return Err(talk_api::Error::SignedOut { what: "renaming a thread" }) };
        self.act_and_wait(Origin::Person(gesture), Action::RenameThread { conversation, thread: root, title: title.trim().to_string() }).await
    }

    /// How a thread notifies the account, as the person chose: shows at once in every view, and waits for the server
    /// while it cannot be reached (D5).
    pub async fn set_thread_level(&self, token: &str, root: i64, level: NotificationLevel, gesture: Gesture) -> talk_api::Result<Acted> {
        let Some(conversation) = self.key(token) else { return Err(talk_api::Error::SignedOut { what: "a thread's notifications" }) };
        self.act_and_wait(Origin::Person(gesture), Action::SetThreadLevel { conversation, thread: root, level }).await
    }

    /// The account the driver runs for, signed in or connecting: whose files the disk reads.
    pub(super) fn account_now(state: &State) -> Option<String> {
        state.session.as_ref().map(|session| session.account.key()).or_else(|| state.pending.as_ref().map(|(account, _)| account.key()))
    }

    /// The server answers again: what failed of the threads the open conversations' views want is asked for once more
    /// (`Threads::retry_failed`), so a list or a pane that said it could not reach the server fills in by itself.
    pub(super) fn retry_threads(&self) {
        let Some(views) = self.inner.views.get() else { return };
        let open: std::collections::HashSet<String> = views.tokens().into_iter().collect();
        let (lists, pages) = {
            let mut state = self.state();
            if state.session.is_none() {
                return;
            }
            state.threads.retry_failed(&open)
        };
        for token in lists {
            self.fetch_threads(&token);
        }
        for (token, root) in pages {
            self.fetch_thread_page(&token, root, None);
        }
    }

    /// Fetches `token`'s threads; once in, its views draw them. Another wanted meanwhile is made after it, and only its
    /// answer shows.
    fn fetch_threads(&self, token: &str) {
        let (client, sent) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else {
                state.threads.not_asked(token);
                return;
            };
            (client, state.list.tick())
        };
        let (driver, signin, token) = (self.clone(), self.signin(), token.to_string());
        self.spawn(async move {
            let answer = client.recent_threads(&token, RECENT).await.map_err(|error| crate::failure::say(crate::failure::Action::ShowThreads, &error));
            if !driver.current(signin) {
                return;
            }
            let (changed, again) = driver.state().threads.list_fetched(&token, answer, sent);
            if again {
                driver.fetch_threads(&token);
            }
            if changed {
                driver.keep_list_soon();
                driver.threads_changed(&token);
            }
        });
    }

    /// Fetches a page of thread `root` (the newest, or the one before `before`), and with the newest the thread
    /// itself; once in, its views draw them.
    fn fetch_thread_page(&self, token: &str, root: i64, before: Option<i64>) {
        let (client, sent) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else {
                if before.is_none() {
                    state.threads.page_fetched(token, root, None, Err(crate::failure::say(crate::failure::Action::ShowThread, &talk_api::Error::SignedOut { what: "a thread" })));
                }
                return;
            };
            (client, state.list.tick())
        };
        let (driver, signin, token) = (self.clone(), self.signin(), token.to_string());
        self.spawn(async move {
            let page = client.thread_history(&token, root, before, THREAD_PAGE).await;
            let info = if before.is_none() { client.thread(&token, root).await.ok() } else { None };
            if !driver.current(signin) {
                return;
            }
            let answer = page.map(|page| {
                let more = page.messages.len() as u32 >= THREAD_PAGE;
                (page.messages, more)
            });
            let answer = answer.map_err(|error| crate::failure::say(crate::failure::Action::ShowThread, &error));
            let (changed, again) = {
                let mut state = driver.state();
                let (mut changed, again) = state.threads.page_fetched(&token, root, before, answer);
                if let Some(info) = info {
                    changed |= state.threads.thread_fetched(&token, info, sent);
                }
                (changed, again)
            };
            if again {
                driver.fetch_thread_page(&token, root, None);
            }
            if changed {
                driver.threads_changed(&token);
            }
        });
    }

    /// The open timeline of `token` holds these messages now: the threads' list and pages follow it, and the pages
    /// whose thread changed are fetched again (`store::threads::Threads::timeline`).
    pub(super) fn threads_timeline(&self, token: &str, held: &[&Message], cached: bool) {
        let (changed, fetch) = self.state().threads.timeline(token, held, cached);
        for root in fetch {
            self.fetch_thread_page(token, root, None);
        }
        if changed {
            self.threads_changed(token);
        }
    }

    /// The views of `token` hear that its threads changed (`ConversationEvent::Threads`).
    pub(super) fn threads_changed(&self, token: &str) {
        if let Some(views) = self.inner.views.get() {
            views.threads_changed(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::MemoryCredentials;
    use crate::driver::{AccountEvent, AccountPlatform};
    use serde_json::{json, Value};
    use std::sync::Mutex as StdMutex;

    struct Quiet;

    impl AccountPlatform for Quiet {
        fn event(&self, _event: AccountEvent) {}
        fn alerting(&self) -> crate::notifications::Alerting {
            crate::notifications::Alerting::default()
        }
    }

    fn info(id: i64, title: &str, level: u8) -> Value {
        json!({ "thread": { "id": id, "roomToken": "design", "title": title, "lastMessageId": id, "lastActivity": id, "numReplies": 1 },
            "attendee": { "notificationLevel": level }, "first": null, "last": null })
    }

    /// A server with threads 10 ("Budget") and 11 ("Rota") in Design review: renaming 10 and its level are taken
    /// after `delay`, renaming 11 is refused. Each request's method and path noted.
    async fn serve(noted: Arc<StdMutex<Vec<String>>>, delay: Duration) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let noted = noted.clone();
                tokio::spawn(async move {
                    let mut request = [0u8; 8192];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&request[..read]).to_string();
                    let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                    let line = line.split('?').next().unwrap_or_default().to_owned();
                    noted.lock().unwrap().push(line.clone());
                    let threads = "/ocs/v2.php/apps/spreed/api/v1/chat/design/threads";
                    let (code, data) = match line.as_str() {
                        _ if line == format!("GET {threads}/recent") => (200, json!([info(10, "Budget", 0), info(11, "Rota", 0)])),
                        _ if line == format!("PUT {threads}/10") => {
                            tokio::time::sleep(delay).await;
                            let title = head.split("\"threadTitle\":\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or("Budget").to_string();
                            (200, info(10, &title, 0))
                        }
                        _ if line == format!("POST {threads}/10/notify") => {
                            tokio::time::sleep(delay).await;
                            (200, info(10, "Budget", 3))
                        }
                        _ if line == format!("PUT {threads}/11") => (403, json!(null)),
                        _ => (404, json!({})),
                    };
                    let body = json!({ "ocs": { "meta": { "status": if code == 200 { "ok" } else { "failure" }, "statuscode": code }, "data": data } }).to_string();
                    let answer = format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = socket.write_all(answer.as_bytes()).await;
                });
            }
        });
        address
    }

    fn account(server: &str) -> Account {
        Account { server: server.into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() }
    }

    fn signed_in(server: &str) -> AccountDriver {
        let driver = AccountDriver::new(Handle::current(), Arc::new(Quiet), Arc::new(MemoryCredentials::default()), "test");
        let client = Client::new(server, "test").unwrap().signed_in(Credentials { login_name: "ann".into(), app_password: "none".into() });
        let talk = TalkCapabilities {
            version: "22.0.0".into(),
            features: ["threads".to_string()].into(),
            chat: talk_api::capabilities::ChatConfig { max_length: 40, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: json!({}),
        };
        let server_version = talk_api::capabilities::ServerVersion { major: 32, minor: 0, micro: 0, string: "32.0.0".into() };
        let capabilities = Capabilities { server: server_version, talk: Some(talk), reference_api: false, push: None, user_status: None, notifications: false };
        let conversation: Conversation = serde_json::from_value(json!({ "id": 1, "token": "design", "type": 2, "displayName": "Design review", "participantType": 3, "lastActivity": 10 })).unwrap();
        driver.signed_in_for_test(Session { account: account(server), client, capabilities, network: Default::default() }, vec![conversation]);
        driver
    }

    async fn until(what: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !what() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(what(), "in time");
    }

    fn titles(driver: &AccountDriver) -> Vec<String> {
        driver.threads("design").and_then(|view| view.threads).unwrap_or_default().into_iter().map(|row| row.info.thread.title).collect()
    }

    #[tokio::test]
    async fn a_rename_and_a_level_show_at_once_and_a_refusal_shows_the_servers_title_again() {
        let noted = Arc::new(StdMutex::new(Vec::new()));
        let server = serve(noted.clone(), Duration::from_millis(300)).await;
        let driver = signed_in(&server);
        driver.want_threads("design");
        until(|| titles(&driver) == ["Rota", "Budget"]).await;
        // Renamed: the title shows at once, before the server answers, and stays with its answer.
        let renaming = tokio::spawn({
            let driver = driver.clone();
            async move { driver.rename_thread("design", 10, " Budget 2027 ", Gesture::Menu).await }
        });
        until(|| titles(&driver).contains(&"Budget 2027".to_string())).await;
        assert!(driver.threads("design").unwrap().threads.unwrap().iter().any(|row| row.pending), "waits for the server");
        let acted = renaming.await.unwrap().unwrap();
        assert_eq!(acted.thread.map(|info| info.thread.title).as_deref(), Some("Budget 2027"));
        assert!(!driver.threads("design").unwrap().threads.unwrap().iter().any(|row| row.pending));
        // The level too.
        let level = tokio::spawn({
            let driver = driver.clone();
            async move { driver.set_thread_level("design", 10, NotificationLevel::Never, Gesture::Menu).await }
        });
        until(|| driver.thread("design", 10).is_some_and(|info| info.attendee.notification_level == NotificationLevel::Never)).await;
        level.await.unwrap().unwrap();
        assert_eq!(driver.thread("design", 10).unwrap().attendee.notification_level, NotificationLevel::Never);
        // Refused: the server's title again, and the caller hears why.
        let refused = driver.rename_thread("design", 11, "Mine", Gesture::Menu).await;
        assert_eq!(refused.unwrap_err().status(), Some(403));
        assert_eq!(driver.thread("design", 11).unwrap().thread.title, "Rota");
        assert!(noted.lock().unwrap().iter().filter(|line| line.starts_with("PUT")).count() == 2);
    }

    #[tokio::test]
    async fn a_start_without_the_server_shows_the_threads_as_last_kept() {
        // A port nothing listens on: the server cannot be reached.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let account = account(&server);
        let credentials = Arc::new(MemoryCredentials::default());
        credentials.save(&account.key(), &Credentials { login_name: "ann".into(), app_password: "not-a-real-one".into() }).await.unwrap();
        let root = std::env::temp_dir().join(format!("vox-threads-{}", crate::new_reference_id()));
        let files = crate::files::AccountFiles::with_disk(crate::files::Paths::under(&root), Arc::new(crate::store::MemoryDisk::default()));
        files.save_account(&account).unwrap();
        let kept: Vec<ThreadInfo> = vec![serde_json::from_value(info(10, "Budget", 0)).unwrap()];
        files.keep_threads(&account.key(), &[("design".into(), kept)]).unwrap();
        let driver = AccountDriver::new(Handle::current(), Arc::new(Quiet), credentials, "test");
        driver.keep_with(files);
        driver.start(account);
        until(|| driver.state().pending.is_some()).await;
        driver.want_threads("design");
        until(|| titles(&driver) == ["Budget"]).await;
        assert!(driver.threads("design").unwrap().cached, "the list as last kept");
        driver.sign_out();
        let _ = std::fs::remove_dir_all(root);
    }
}
