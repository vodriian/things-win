//! End-to-end sync against a local mock of the Things Cloud endpoints.

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use things_cloud::{Client, HistoryKey};
use things_core::{
    Replica,
    mutations::{Mutation, NewTodo, Placement},
    sync::{self, Command, Credentials, Phase, SyncConfig, SyncEvent, WriteDone},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const KEY: &str = "KEY123";
const PAGE: usize = 2;

fn history() -> Vec<Value> {
    vec![
        json!({"AAAAAAAAAAAAAAAAAAAAA1": {"t":0,"e":"Area3","p":{"tt":"Home"}}}),
        json!({"AAAAAAAAAAAAAAAAAAAAA2": {"t":0,"e":"Task7","p":{"tt":"One","st":0,"cd":1.0}}}),
        json!({"AAAAAAAAAAAAAAAAAAAAA3": {"t":0,"e":"Task7","p":{"tt":"Two","st":1,"ar":["AAAAAAAAAAAAAAAAAAAAA1"]}}}),
        json!({"AAAAAAAAAAAAAAAAAAAAA2": {"t":1,"e":"Task7","p":{"tt":"One (edited)"}}}),
        json!({"AAAAAAAAAAAAAAAAAAAAA3": {"t":2,"e":"Task7","p":{}}}),
    ]
}

/// Server-side state: the history log, plus every commit received.
#[derive(Default)]
struct Mock {
    history: std::sync::Mutex<Vec<Value>>,
    /// (ancestor index, body) of each commit.
    commits: std::sync::Mutex<Vec<(i64, Value)>>,
    fail_commits: std::sync::atomic::AtomicBool,
}

/// Serves `/account/{email}`, `/history/{key}/items` and `/commit` like Things Cloud.
async fn mock_server() -> String {
    mock_server_with(Arc::new(Mock { history: std::sync::Mutex::new(history()), ..Default::default() })).await
}

async fn mock_server_with(mock: Arc<Mock>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let mock = mock.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let header = |name: &str| {
                    head.lines()
                        .find(|l| l.to_ascii_lowercase().starts_with(&format!("{name}:")))
                        .map(|l| l.split_once(':').unwrap().1.trim().to_string())
                };
                let length: usize = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
                while buf.len() < header_end + length {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body) = respond(&mock, &path, header("authorization").as_deref(), &body);
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/version/1")
}

fn respond(mock: &Mock, path: &str, auth: Option<&str>, body: &str) -> (&'static str, String) {
    if let Some(email) = path.strip_prefix("/version/1/account/") {
        return if email == "me%40example.com" && auth == Some("Password secret") {
            ("200 OK", json!({"history-key": KEY}).to_string())
        } else {
            ("401 Unauthorized", "{}".into())
        };
    }
    if let Some(rest) = path.strip_prefix(&format!("/version/1/history/{KEY}/commit?ancestor-index=")) {
        if mock.fail_commits.load(std::sync::atomic::Ordering::SeqCst) {
            return ("409 Conflict", "{}".into());
        }
        let ancestor: i64 = rest.split('&').next().unwrap().parse().unwrap();
        let item: Value = serde_json::from_str(body).unwrap();
        mock.commits.lock().unwrap().push((ancestor, item.clone()));
        let mut history = mock.history.lock().unwrap();
        history.push(item);
        return ("200 OK", json!({"server-head-index": 100 + history.len()}).to_string());
    }
    let Some(rest) = path.strip_prefix(&format!("/version/1/history/{KEY}/items?start-index=")) else {
        return ("401 Unauthorized", "{}".into());
    };
    let start: usize = rest.parse().unwrap();
    let all = mock.history.lock().unwrap().clone();
    let items: Vec<Value> = all.iter().skip(start).take(PAGE).cloned().collect();
    let end = (start + items.len()).min(all.len());
    (
        "200 OK",
        json!({
            "items": items,
            "current-item-index": 100 + end,
            "end-total-content-size": end,
            "latest-total-content-size": all.len(),
        })
        .to_string(),
    )
}

fn task_title(replica: &Replica, id: &str) -> Option<String> {
    replica.state().get(id).and_then(|o| o.props.get("tt")).and_then(Value::as_str).map(str::to_owned)
}

#[tokio::test]
async fn pulls_all_pages_then_resumes() {
    let base = mock_server().await;
    let client = Client::with_base_url(base, "test-instance").unwrap();
    let key = client.login("me@example.com", "secret").await.unwrap();
    assert_eq!(key.expose(), KEY);

    let mut replica = Replica::open_in_memory().unwrap();
    let mut progress = Vec::new();
    let outcome = sync::pull(&client, &key, &mut replica, |n| progress.push(n)).await.unwrap();
    assert_eq!(outcome.items, 5);
    assert_eq!(outcome.pages, 3);
    assert_eq!(progress, [2, 4, 5]);
    assert_eq!(replica.cursor().next_start_index, 5);
    assert_eq!(replica.cursor().head_index, Some(105));
    assert_eq!(task_title(&replica, "AAAAAAAAAAAAAAAAAAAAA2").as_deref(), Some("One (edited)"));
    assert!(!replica.state().contains_key("AAAAAAAAAAAAAAAAAAAAA3"), "deleted");

    let again = sync::pull(&client, &key, &mut replica, |_| {}).await.unwrap();
    assert_eq!(again.items, 0);
    assert_eq!(replica.log_len().unwrap(), 5);
}

#[tokio::test]
async fn bad_credentials_and_keys_are_auth_errors() {
    let base = mock_server().await;
    let client = Client::with_base_url(base, "test-instance").unwrap();
    assert!(client.login("me@example.com", "wrong").await.unwrap_err().is_auth());

    let mut replica = Replica::open_in_memory().unwrap();
    let err = sync::pull(&client, &HistoryKey::new("stale"), &mut replica, |_| {}).await.unwrap_err();
    assert!(err.is_auth());
    assert_eq!(replica.cursor().next_start_index, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn actor_relogs_in_with_a_stale_key_and_publishes_snapshots() {
    let base = mock_server().await;
    let client = Client::with_base_url(base, "test-instance").unwrap();
    let creds = Credentials {
        email: "me@example.com".into(),
        password: Some("secret".into()),
        history_key: Some(HistoryKey::new("stale")),
    };
    let (handle, events) = sync::spawn(
        &tokio::runtime::Handle::current(),
        Replica::open_in_memory().unwrap(),
        client,
        creds,
        SyncConfig::default(),
    );

    let mut new_key = None;
    let mut last_snapshot = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv()).await.expect("timed out").unwrap();
        match event {
            SyncEvent::HistoryKey(k) => new_key = Some(k),
            SyncEvent::Snapshot(s) => last_snapshot = Some(s),
            SyncEvent::Status(s) if s.phase == Phase::Idle && s.last_success.is_some() => break,
            SyncEvent::Status(s) => assert_ne!(s.phase, Phase::AuthFailed, "{:?}", s.last_error),
        }
    }
    assert_eq!(new_key.map(|k| k.expose().to_owned()).as_deref(), Some(KEY));
    let snap = last_snapshot.expect("snapshot after sync");
    assert_eq!(snap.task("AAAAAAAAAAAAAAAAAAAAA2").map(|t| t.title.as_str()), Some("One (edited)"));
    assert_eq!(snap.areas.len(), 1);
    let _: &Arc<_> = &snap;
    handle.send(Command::Shutdown);
}

/// Starts an actor against `mock`, waits for its first sync, returns the
/// handle and an event receiver.
async fn started_actor(mock: Arc<Mock>) -> (sync::SyncHandle, async_channel::Receiver<SyncEvent>) {
    test_data_dir();
    let base = mock_server_with(mock).await;
    let client = Client::with_base_url(base, "test-instance").unwrap();
    let creds = Credentials {
        email: "me@example.com".into(),
        password: Some("secret".into()),
        history_key: Some(HistoryKey::new(KEY)),
    };
    let (handle, events) = sync::spawn(
        &tokio::runtime::Handle::current(),
        Replica::open_in_memory().unwrap(),
        client,
        creds,
        SyncConfig::default(),
    );
    loop {
        if let SyncEvent::Status(s) = events.recv().await.unwrap()
            && s.phase == Phase::Idle
            && s.last_success.is_some()
        {
            break;
        }
    }
    (handle, events)
}

async fn write(handle: &sync::SyncHandle, mutation: Mutation) -> Result<WriteDone, String> {
    let (tx, rx) = async_channel::bounded(1);
    handle.send(Command::Write { mutation, reply: tx });
    tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.expect("write timed out").unwrap()
}

fn last_snapshot(events: &async_channel::Receiver<SyncEvent>) -> Arc<things_core::Snapshot> {
    let mut last = None;
    while let Ok(e) = events.try_recv() {
        if let SyncEvent::Snapshot(s) = e {
            last = Some(s);
        }
    }
    last.expect("a snapshot after the write")
}

fn new_mock() -> Arc<Mock> {
    Arc::new(Mock { history: std::sync::Mutex::new(history()), ..Default::default() })
}

#[tokio::test(flavor = "multi_thread")]
async fn complete_commits_on_the_current_head_and_round_trips() {
    let mock = new_mock();
    let (handle, events) = started_actor(mock.clone()).await;

    let done = write(&handle, Mutation::Complete("AAAAAAAAAAAAAAAAAAAAA2".into())).await.unwrap();
    assert_eq!(done.summary, "Completed \"One (edited)\"");
    assert_eq!(done.undo, Some(Mutation::Reopen("AAAAAAAAAAAAAAAAAAAAA2".into())));

    let commits = mock.commits.lock().unwrap().clone();
    assert_eq!(commits.len(), 1);
    let (ancestor, body) = &commits[0];
    assert_eq!(*ancestor, 105, "ancestor is the head from the last sync");
    let obj = &body["AAAAAAAAAAAAAAAAAAAAA2"];
    assert_eq!(obj["t"], 1);
    assert_eq!(obj["e"], "Task7");
    assert_eq!(obj["p"]["ss"], 3);

    let snap = last_snapshot(&events);
    let task = snap.task("AAAAAAAAAAAAAAAAAAAAA2").unwrap();
    assert_eq!(task.status, things_core::model::Status::Completed);
    handle.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_in_today_round_trips() {
    let mock = new_mock();
    let (handle, events) = started_actor(mock.clone()).await;
    let new = NewTodo { title: "From Windows".into(), notes: None, placement: Placement::Today };
    let done = write(&handle, Mutation::Create(new)).await.unwrap();
    let id = done.created.clone().unwrap();
    assert_eq!(done.undo, Some(Mutation::Trash(id.clone())));

    let snap = last_snapshot(&events);
    let task = snap.task(&id).expect("created task is in the snapshot");
    assert_eq!(task.title, "From Windows");
    assert!(task.is_due_today(things_core::dates::local_today()));
    assert_eq!(mock.history.lock().unwrap().len(), 6, "server log grew by one");
    handle.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_commit_is_rolled_back_locally() {
    let mock = new_mock();
    let (handle, events) = started_actor(mock.clone()).await;
    mock.fail_commits.store(true, std::sync::atomic::Ordering::SeqCst);

    let err = write(&handle, Mutation::Complete("AAAAAAAAAAAAAAAAAAAAA2".into())).await.unwrap_err();
    assert!(err.contains("409"), "{err}");
    let snap = last_snapshot(&events);
    assert_eq!(snap.task("AAAAAAAAAAAAAAAAAAAAA2").unwrap().status, things_core::model::Status::Open);
    assert!(mock.commits.lock().unwrap().is_empty());
    handle.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_edits_never_reach_the_server() {
    let mock = new_mock();
    let (handle, _events) = started_actor(mock.clone()).await;
    let err = write(&handle, Mutation::Complete("AAAAAAAAAAAAAAAAAAAAA9".into())).await.unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    assert!(mock.commits.lock().unwrap().is_empty());
    handle.send(Command::Shutdown);
}

/// Keeps the audit log and other app files out of the real data folder.
fn test_data_dir() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("things-win-test-{}", std::process::id()));
        // SAFETY: set once, before any test thread reads it.
        unsafe { std::env::set_var("THINGS_WIN_DATA_DIR", &dir) };
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_are_audited_in_the_data_dir() {
    let mock = new_mock();
    let (handle, _events) = started_actor(mock).await;
    write(&handle, Mutation::Reopen("AAAAAAAAAAAAAAAAAAAAA2".into())).await.unwrap();
    write(&handle, Mutation::Complete("AAAAAAAAAAAAAAAAAAAAA2".into())).await.unwrap();
    let log = std::fs::read_to_string(things_core::paths::data_dir().unwrap().join("writes.log")).unwrap();
    let complete_lines = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("every line is valid JSON"))
        .filter(|v| v["action"] == "Completed \"One (edited)\"")
        .count();
    assert!(complete_lines >= 1);
    handle.send(Command::Shutdown);
}
