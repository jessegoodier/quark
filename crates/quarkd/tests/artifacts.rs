//! Artifacts: the library in the Project repo's `library/`, its /v1 API,
//! and a worker's `artifact` line published from its working tree.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use quark_core::worker::WorkerMessage;
use quark_systems::{EventType, TaskKind, TaskState};
use quarkd::api::{self, AppState};
use quarkd::chat::RecordingInput;
use quarkd::engine::{EngineTask, FleetSnapshot, StubEngine};
use quarkd::harness::{HarnessRegistry, HostEnv};
use quarkd::projector::Projector;
use quarkd::provision::Layout;
use quarkd::store::Store;
use serde_json::{json, Value};
use tower::ServiceExt;

struct Harness {
    home: tempfile::TempDir,
    app: Router,
    store: Arc<Store>,
    engine: Arc<StubEngine>,
    projector: Projector,
}

fn harness() -> Harness {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let engine = Arc::new(StubEngine::new());
    let chat = Arc::new(RecordingInput::new());
    let home = tempfile::tempdir().unwrap();
    let harnesses = Arc::new(HarnessRegistry::new(
        quarkd::harness::builtin(),
        HostEnv::default(),
    ));
    let app = api::router(AppState {
        store: store.clone(),
        engine: engine.clone(),
        harnesses: harnesses.clone(),
        accounts: Arc::new(quarkd::accounts::Accounts::new(
            store.clone(),
            harnesses,
            Arc::new(quarkd::accounts::StubQuota::new()),
            &["CLAUDE_CONFIG_DIR"],
        )),
        sessions: quarkd::sessions::Sessions::disabled("not used in this test"),
        // User-level memory goes where the daemon is told, never `~/.quark`.
        layout: Layout::new(home.path()).with_user_memory(Some(home.path().join("shared"))),
        chat: chat.clone(),
        forge: Arc::new(quarkd::forge::StubForge::new()),
        events: quark_eventlog::SqliteEventLog::open(":memory:").unwrap(),
        triggers: None,
        compaction: Default::default(),
        beads: Default::default(),
        coordinator: None,
    });
    Harness {
        home,
        app,
        projector: Projector::new(store.clone(), engine.clone())
            .with_session_roots(Default::default()),
        store,
        engine,
    }
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

fn git(repo: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

async fn ready_project(h: &Harness) -> String {
    let (status, created) = call(
        &h.app,
        "POST",
        "/v1/projects",
        Some(json!({
            "name": "Quark",
            "repos": [{"url": "https://github.com/quark-systems/quark.git"}],
            "agent_config": {"harness": "claude-code"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    for _ in 0..200 {
        let (_, p) = call(&h.app, "GET", &format!("/v1/projects/{id}"), None).await;
        if p["status"] == "ready" {
            return id;
        }
        assert_ne!(p["status"], "failed", "{p}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("Project {id} still provisioning");
}

/// Sends raw bytes; answers the status, headers and body.
async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    body: &[u8],
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/octet-stream")
        .body(Body::from(body.to_vec()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes().to_vec();
    (parts.status, parts.headers, bytes)
}

fn json_of(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

fn task(worktree: &std::path::Path) -> FleetSnapshot {
    FleetSnapshot {
        tasks: vec![EngineTask {
            id: "plan-7".into(),
            title: "Write the migration plan".into(),
            kind: Some(TaskKind::Ship),
            state: TaskState::Running,
            state_note: None,
            state_source: None,
            harness: Some("claude".into()),
            pull_request_url: None,
            pull_request_urls: Vec::new(),
            worktree: Some(worktree.to_path_buf()),
            worktree_at: None,
            host: None,
            unhealthy: None,
            unanswered_since: None,
            terminal: None,
        }],
    }
}

fn artifact_line(path: &str, title: Option<&str>) -> quarkd::engine::StatusEntry {
    quarkd::engine::native::status_entry(&WorkerMessage::Artifact {
        path: path.into(),
        title: title.map(str::to_string),
        kind: None,
        slug: None,
        summary: Some("How we move the data".into()),
        note: None,
    })
    .unwrap()
}

#[tokio::test]
async fn the_library_api_adds_versions_and_restores() {
    let h = harness();
    let pid = ready_project(&h).await;
    let base = format!("/v1/projects/{pid}/artifacts");

    let (status, _, _) = send(&h.app, "POST", &format!("{base}?name=plan.md"), b"# Plan").await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a new artifact needs a title"
    );

    let (status, _, body2) = send(
        &h.app,
        "POST",
        &format!("{base}?title=Migration%20plan&name=plan.md&by=Matt"),
        b"# Plan\n\nv1",
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body2)
    );
    let a = json_of(&body2);
    assert_eq!(a["slug"], "migration-plan");
    assert_eq!(a["type"], "doc");
    assert_eq!(a["path"], "library/migration-plan/plan.md");
    assert_eq!(a["made_by"], json!({"by": "user", "name": "Matt"}));
    assert_eq!(a["versions"], 1);

    let (status, _, body) = send(
        &h.app,
        "POST",
        &format!("{base}/migration-plan/versions?name=plan.md&note=tightened"),
        b"# Plan\n\nv2",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(json_of(&body)["versions"], 2);

    let (status, headers, body) = send(
        &h.app,
        "GET",
        &format!("{base}/migration-plan/content?version=1"),
        b"",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"# Plan\n\nv1");
    assert_eq!(headers["x-content-type-options"], "nosniff");

    let (status, list) = call(
        &h.app,
        "GET",
        &format!("{base}/migration-plan/versions"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let notes: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["note"].clone())
        .collect();
    assert!(notes.contains(&json!("tightened")), "{list}");

    let (status, a) = call(
        &h.app,
        "POST",
        &format!("{base}/migration-plan:restore"),
        Some(json!({"version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert_eq!(a["versions"], 3);
    let bare = h.home.path().join("projects").join(format!("{pid}.git"));
    let commits = git(
        &bare,
        &["log", "--format=%H", "main", "--", "library/migration-plan"],
    );
    assert_eq!(commits.lines().count(), 3, "one commit per version");
    let (_, _, body) = send(
        &h.app,
        "GET",
        &format!("{base}/migration-plan/content"),
        b"",
    )
    .await;
    assert_eq!(body, b"# Plan\n\nv1");

    let (status, a) = call(
        &h.app,
        "PATCH",
        &format!("{base}/migration-plan"),
        Some(json!({"pinned": true, "archived": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    assert_eq!(a["pinned"], true);
    let (_, list) = call(&h.app, "GET", &base, None).await;
    assert_eq!(list, json!([]), "archived artifacts are hidden");
    let (_, list) = call(
        &h.app,
        "GET",
        &format!("{base}?archived=true&q=MIGRATION"),
        None,
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    let (status, _) = call(&h.app, "GET", &format!("{base}/nope"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let types: Vec<_> = h
        .store
        .events_after(0, 1000)
        .unwrap()
        .into_iter()
        .map(|e| e.event_type)
        .filter(|t| t.as_str().starts_with("artifact."))
        .collect();
    assert_eq!(types[0], EventType::ArtifactPublished);
    assert!(types.contains(&EventType::ArtifactUpdated));
}

#[tokio::test]
async fn html_pages_are_served_sandboxed() {
    let h = harness();
    let pid = ready_project(&h).await;
    let base = format!("/v1/projects/{pid}/artifacts");
    let (status, _, body) = send(
        &h.app,
        "POST",
        &format!("{base}?title=Board&name=board.html"),
        b"<!doctype html><p>hi</p>",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(json_of(&body)["type"], "page");
    let (_, headers, _) = send(&h.app, "GET", &format!("{base}/board/content"), b"").await;
    let csp = headers["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("sandbox"), "{csp}");
}

#[tokio::test]
async fn a_workers_artifact_line_is_published_once() {
    let h = harness();
    let pid = ready_project(&h).await;
    let tree = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tree.path().join("docs")).unwrap();
    std::fs::write(tree.path().join("docs/plan.md"), "# The plan").unwrap();
    std::fs::write(h.home.path().join("secret.md"), "keep out").unwrap();

    h.engine.set_snapshot(task(tree.path()));
    h.engine.push_status(
        "plan-7",
        artifact_line("docs/plan.md", Some("Migration plan")),
    );
    h.engine
        .push_status("plan-7", artifact_line("../../secret.md", None));
    h.projector.refresh_all().await.unwrap();
    h.projector.refresh_all().await.unwrap();

    let (status, list) = call(
        &h.app,
        "GET",
        &format!("/v1/projects/{pid}/artifacts"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list = list.as_array().unwrap();
    assert_eq!(
        list.len(),
        1,
        "a file outside the working tree is refused: {list:?}"
    );
    let a = &list[0];
    assert_eq!(a["title"], "Migration plan");
    assert_eq!(a["summary"], "How we move the data");
    assert_eq!(a["versions"], 1, "published once");
    assert_eq!(a["made_by"]["by"], "worker");
    assert_eq!(a["made_by"]["task_title"], "Write the migration plan");
    assert!(a["task_id"].as_str().unwrap().starts_with("tsk_"));
    assert!(h.store.pending_artifacts(&pid).unwrap().is_empty());
}
