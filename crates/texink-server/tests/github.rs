#![allow(clippy::unwrap_used, clippy::expect_used)]
//! GitHub sync against the fake GitHub in `tests/e2e/fake-github.mjs`
//! (run with Node): connecting through the App's OAuth, encrypted tokens and
//! their refresh, linking, the changes view, pull with a version first,
//! push as the person's commit, conflicts settled file by file, webhooks
//! (signed, processed once, TexInk's own pushes ignored), plan and role
//! checks.

mod common;

use std::process::Stdio;
use std::time::Duration;

use axum::http::StatusCode;
use common::collab_client::{new_doc, new_project, start_with, stored_text, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use texink_db::projects::DbRole;
use tokio::process::{Child, Command};
use uuid::Uuid;

const WEBHOOK_SECRET: &str = "test-webhook-secret";

struct Fake {
    base: String,
    _child: Child,
    http: reqwest::Client,
}

impl Fake {
    async fn get(&self, path: &str) -> Value {
        self.http
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn post(&self, path: &str, body: Value) -> Value {
        self.http
            .post(format!("{}{path}", self.base))
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn start_fake(port: u16, server: &str) -> Fake {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fake-github.mjs"
    );
    let child = Command::new("node")
        .arg(script)
        .env("FAKE_GITHUB_PORT", port.to_string())
        .env("FAKE_GITHUB_CLIENT_ID", "Iv1.test")
        .env("FAKE_GITHUB_CLIENT_SECRET", "test-client-secret")
        .env(
            "FAKE_GITHUB_CALLBACK",
            format!("{server}/api/v1/integrations/github/callback"),
        )
        .env(
            "FAKE_GITHUB_WEBHOOK_URL",
            format!("{server}/api/v1/integrations/github/webhook"),
        )
        .env("FAKE_GITHUB_WEBHOOK_SECRET", WEBHOOK_SECRET)
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("node runs the fake GitHub");
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");
    for _ in 0..100 {
        if http
            .post(format!("{base}/_test/reset"))
            .send()
            .await
            .is_ok()
        {
            return Fake {
                base,
                _child: child,
                http,
            };
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the fake GitHub did not start");
}

fn config(port: u16) -> Config {
    let mut config = Config::default();
    config.github.app_slug = "texink-test".into();
    config.github.client_id = "Iv1.test".into();
    config.github.client_secret = "test-client-secret".into();
    config.github.webhook_secret = WEBHOOK_SECRET.into();
    config.github.api_url = format!("http://127.0.0.1:{port}/api");
    config.github.web_url = format!("http://127.0.0.1:{port}");
    config
}

/// Connects the person's GitHub account the way a browser would.
async fn connect(app: &common::TestApp, fake: &Fake, token: &str, return_to: &str) {
    let (status, body) = app
        .post(
            "/api/v1/me/github/connect",
            Some(token),
            json!({ "return_to": return_to }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = body["url"].as_str().unwrap();
    let to_callback = fake.http.get(url).send().await.unwrap();
    assert_eq!(to_callback.status(), 302);
    let callback = to_callback.headers()["location"]
        .to_str()
        .unwrap()
        .to_owned();
    let back = fake.http.get(&callback).send().await.unwrap();
    assert_eq!(back.status(), 303);
    let location = back.headers()["location"].to_str().unwrap();
    assert!(
        location.ends_with(&format!("{return_to}?github=connected")),
        "{location}"
    );
    // A state works once.
    let again = fake.http.get(&callback).send().await.unwrap();
    assert!(
        again.headers()["location"]
            .to_str()
            .unwrap()
            .ends_with("github=expired")
    );
}

async fn set_text(app: &common::TestApp, project: Uuid, doc: Uuid, target: &str) {
    let (ydoc, _) = texink_collab::load_project_doc(&app.db, project)
        .await
        .unwrap();
    let now = texink_collab::text::read(&ydoc, doc);
    let applied = texink_collab::live::apply(&ydoc, doc, &now, target, false);
    app.db
        .collab()
        .append(project, &applied.updates, "test")
        .await
        .unwrap();
}

fn change<'a>(status: &'a Value, path: &str) -> &'a Value {
    status["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["path"] == path)
        .unwrap_or_else(|| panic!("no change for {path} in {status}"))
}

async fn file_id(app: &common::TestApp, token: &str, project: Uuid, name: &str) -> Option<Uuid> {
    let (_, files) = app
        .get(&format!("/api/v1/projects/{project}/files"), Some(token))
        .await;
    files
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == name)
        .map(|f| f["id"].as_str().unwrap().parse().unwrap())
}

async fn wait_behind(app: &common::TestApp, token: &str, project: Uuid, want: bool) {
    for _ in 0..100 {
        let (_, info) = app
            .get(&format!("/api/v1/projects/{project}/github"), Some(token))
            .await;
        if info["link"]["behind"] == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("behind never became {want}");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn link_pull_push_and_conflicts(pool: PgPool) {
    let port = free_port();
    let (app, addr) = start_with(pool.clone(), config(port)).await;
    let server = format!("http://{addr}");
    let fake = start_fake(port, &server).await;

    let owner = app.login("olga");
    let viewer = app.login("vic");
    let stranger = app.login("sam");
    let project = new_project(&app, &owner).await;
    let main = new_doc(&app, &owner, project, "main.tex", "Hello\n").await;
    let owner_id = user_id(&app, &owner).await;
    let viewer_id = user_id(&app, &viewer).await;
    app.db
        .projects()
        .upsert_member(project, viewer_id, DbRole::Viewer)
        .await
        .unwrap();
    let gh = format!("/api/v1/projects/{project}/github");

    // Not connected, and the free plan has no GitHub sync.
    let (status, me) = app.get("/api/v1/me/github", Some(&owner)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["available"], true);
    assert_eq!(me["connected"], false);
    let (_, info) = app.get(&gh, Some(&owner)).await;
    assert_eq!(info["in_plan"], false);
    assert_eq!(info["can_sync"], true);
    assert!(info["link"].is_null());
    let (status, _) = app.get(&gh, Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .get("/api/v1/me/github/repositories", Some(&owner))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "not connected yet");

    connect(&app, &fake, &owner, &format!("/project/{project}")).await;
    let (_, me) = app.get("/api/v1/me/github", Some(&owner)).await;
    assert_eq!(me["connected"], true);
    assert_eq!(me["login"], "octo-writer");
    // Tokens are stored encrypted.
    let stored: Vec<u8> =
        sqlx::query_scalar("SELECT access_token FROM github_accounts WHERE user_id = $1")
            .bind(owner_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!stored.windows(4).any(|w| w == b"ghu_"));

    let (status, repos) = app
        .get("/api/v1/me/github/repositories", Some(&owner))
        .await;
    assert_eq!(status, StatusCode::OK, "{repos}");
    let thesis = repos
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["full_name"] == "octo-writer/thesis")
        .unwrap()
        .clone();
    assert_eq!(thesis["installation_id"], 100);
    let (_, branches) = app
        .get(
            "/api/v1/me/github/branches?owner=octo-writer&repo=thesis",
            Some(&owner),
        )
        .await;
    assert_eq!(branches, json!(["main"]));

    let link = json!({ "installation_id": 100, "repository_id": thesis["id"], "branch": "main" });
    let (status, body) = app
        .call(
            axum::http::Method::PUT,
            &gh,
            Some(&owner),
            Some(link.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["limit"], "github_sync");

    let workspace = app.db.users().personal_workspace(owner_id).await.unwrap();
    app.db
        .billing()
        .grant(texink_db::billing::NewGrant {
            workspace_id: workspace,
            plan: "pro",
            seats: 1,
            reason: "test",
            granted_by: None,
            ends_at: None,
        })
        .await
        .unwrap();

    // A repository the App cannot reach, a missing branch, then the link.
    let (status, _) = app
        .call(
            axum::http::Method::PUT,
            &gh,
            Some(&owner),
            Some(json!({ "installation_id": 100, "repository_id": 1, "branch": "main" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .call(
            axum::http::Method::PUT,
            &gh,
            Some(&owner),
            Some(
                json!({ "installation_id": 100, "repository_id": thesis["id"], "branch": "nope" }),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, info) = app
        .call(axum::http::Method::PUT, &gh, Some(&owner), Some(link))
        .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["repo"], "thesis");
    assert!(info["base_commit"].is_null());

    // First changes view: GitHub has two files, the project one.
    let (status, st) = app.get(&format!("{gh}/status"), Some(&owner)).await;
    assert_eq!(status, StatusCode::OK, "{st}");
    assert_eq!(st["must_pull"], true);
    assert_eq!(st["to_pull"], 2);
    assert_eq!(st["to_push"], 1);
    assert_eq!(change(&st, "main.tex")["local"], "added");
    assert_eq!(change(&st, "chapters/intro.tex")["direction"], "pull");
    // Viewers do not sync.
    let (status, _) = app.get(&format!("{gh}/status"), Some(&viewer)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Pushing first is refused: the branch has commits the project lacks.
    let (status, body) = app
        .post(
            &format!("{gh}/push"),
            Some(&owner),
            json!({ "message": "Add main" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["limit"], "github_behind");

    let (status, pulled) = app
        .post(&format!("{gh}/pull"), Some(&owner), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{pulled}");
    assert_eq!(
        pulled["updated"],
        json!(["README.md", "chapters/intro.tex"])
    );
    assert!(pulled["version"].is_number(), "a version is saved first");
    let (_, versions) = app
        .get(
            &format!("/api/v1/projects/{project}/history/versions"),
            Some(&owner),
        )
        .await;
    assert!(
        versions["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["kind"] == "pull" && v["label"] == "Before pull from octo-writer/thesis")
    );
    let intro = file_id(&app, &owner, project, "intro.tex").await.unwrap();
    assert_eq!(
        stored_text(&app, &owner, project, intro).await,
        "\\section{Introduction}\nOur question.\n"
    );

    let (_, st) = app.get(&format!("{gh}/status"), Some(&owner)).await;
    assert_eq!(st["must_pull"], false);
    assert_eq!(
        (st["to_push"].as_u64(), st["to_pull"].as_u64()),
        (Some(1), Some(0))
    );

    // Push: one commit by the person, and its own webhook does not mark the
    // project behind.
    let (status, pushed) = app
        .post(
            &format!("{gh}/push"),
            Some(&owner),
            json!({ "message": "Add main" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{pushed}");
    assert_eq!(pushed["files"], json!(["main.tex"]));
    let files = fake.get("/_test/files").await;
    assert_eq!(files["main.tex"], "Hello\n");
    let log = fake.get("/_test/log").await;
    assert_eq!(log[0]["message"], "Add main");
    assert_eq!(
        log[0]["author"]["email"],
        "4242+octo-writer@users.noreply.github.com"
    );
    assert_eq!(log[0]["sha"], pushed["commit"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    wait_behind(&app, &owner, project, false).await;
    let (status, body) = app
        .post(
            &format!("{gh}/push"),
            Some(&owner),
            json!({ "message": "Again" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "nothing to push: {body}");

    // Someone pushes on GitHub: the webhook marks the project behind.
    fake.post(
        "/_test/commit",
        json!({ "files": {
            "chapters/intro.tex": "\\section{Introduction}\nA sharper question.\n",
            "refs.bib": "@book{knuth,title={TAOCP}}\n",
            "main.tex": "Hello remote\n",
            "README.md": "# Thesis (remote)\n"
        }}),
    )
    .await;
    wait_behind(&app, &owner, project, true).await;

    // Meanwhile the project changed main.tex and README.md: conflicts.
    set_text(&app, project, main, "Hello local\n").await;
    let readme = file_id(&app, &owner, project, "README.md").await.unwrap();
    set_text(&app, project, readme, "# Thesis (local)\n").await;
    let (_, st) = app.get(&format!("{gh}/status"), Some(&owner)).await;
    assert_eq!(st["conflicts"], 2, "{st}");
    assert_eq!(st["to_pull"], 2);
    assert_eq!(change(&st, "main.tex")["direction"], "conflict");
    let (status, diff) = app
        .get(&format!("{gh}/diff?path=main.tex"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::OK);
    let lines: Vec<String> = diff["hunks"][0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            format!(
                "{}{}",
                l["op"].as_str().unwrap(),
                l["text"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(lines, ["-Hello local", "+Hello remote"]);

    // Nothing is overwritten until every conflict has a choice.
    let (status, body) = app
        .post(&format!("{gh}/pull"), Some(&owner), json!({}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        stored_text(&app, &owner, project, main).await,
        "Hello local\n"
    );
    let (status, pulled) = app
        .post(
            &format!("{gh}/pull"),
            Some(&owner),
            json!({ "resolutions": { "main.tex": "mine", "README.md": "theirs" } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{pulled}");
    assert_eq!(pulled["kept"], json!(["main.tex"]));
    assert_eq!(
        pulled["updated"],
        json!(["README.md", "chapters/intro.tex", "refs.bib"])
    );
    assert_eq!(
        stored_text(&app, &owner, project, main).await,
        "Hello local\n"
    );
    assert_eq!(
        stored_text(&app, &owner, project, readme).await,
        "# Thesis (remote)\n"
    );
    assert!(file_id(&app, &owner, project, "refs.bib").await.is_some());
    wait_behind(&app, &owner, project, false).await;

    // The kept version goes out with the next push.
    let (_, st) = app.get(&format!("{gh}/status"), Some(&owner)).await;
    assert_eq!(st["to_push"], 1);
    assert_eq!(change(&st, "main.tex")["local"], "modified");
    let (status, _) = app
        .post(
            &format!("{gh}/push"),
            Some(&owner),
            json!({ "message": "Keep my greeting" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fake.get("/_test/files").await["main.tex"], "Hello local\n");

    // GitHub deletes a file: the pull removes it; the project deletes one:
    // the push removes it.
    fake.post("/_test/commit", json!({ "files": { "refs.bib": null } }))
        .await;
    let (status, _) = app
        .post(&format!("{gh}/pull"), Some(&owner), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(file_id(&app, &owner, project, "refs.bib").await.is_none());
    let (status, _) = app
        .delete(
            &format!("/api/v1/projects/{project}/files/{readme}"),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .post(
            &format!("{gh}/push"),
            Some(&owner),
            json!({ "message": "Drop README" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(fake.get("/_test/files").await.get("README.md").is_none());

    // An expired token is refreshed with the refresh token.
    sqlx::query(
        "UPDATE github_accounts SET access_expires_at = now() - interval '1 minute' WHERE user_id = $1",
    )
    .bind(owner_id)
    .execute(&pool)
    .await
    .unwrap();
    fake.post("/_test/expire-tokens", json!({})).await;
    let (status, st) = app.get(&format!("{gh}/status"), Some(&owner)).await;
    assert_eq!(status, StatusCode::OK, "{st}");
    let refreshed: Vec<u8> =
        sqlx::query_scalar("SELECT access_token FROM github_accounts WHERE user_id = $1")
            .bind(owner_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_ne!(refreshed, stored);

    // Unlinking leaves GitHub alone.
    let (status, _) = app.delete(&gh, Some(&viewer)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.delete(&gh, Some(&owner)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, info) = app.get(&gh, Some(&owner)).await;
    assert!(info["link"].is_null());
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn webhooks_are_verified_and_processed_once(pool: PgPool) {
    let port = free_port();
    let (app, addr) = start_with(pool.clone(), config(port)).await;
    let url = format!("http://{addr}/api/v1/integrations/github/webhook");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let owner = app.login("olga");
    let owner_id = user_id(&app, &owner).await;
    sqlx::query(
        "INSERT INTO github_accounts (user_id, github_id, login, access_token) VALUES ($1, 77, 'x', '\\x00')",
    )
    .bind(owner_id)
    .execute(&pool)
    .await
    .unwrap();

    let body = json!({ "action": "revoked", "sender": { "id": 77 } }).to_string();
    let send = |signature: String, delivery: &'static str| {
        http.post(&url)
            .header("content-type", "application/json")
            .header("x-github-event", "github_app_authorization")
            .header("x-github-delivery", delivery)
            .header("x-hub-signature-256", signature)
            .body(body.clone())
            .send()
    };
    let forged = send(
        texink_integrations::github::sign("wrong", body.as_bytes()),
        "d1",
    )
    .await
    .unwrap();
    assert_eq!(forged.status(), 401);
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM github_accounts")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(count().await, 1, "a forged webhook changes nothing");

    let signature = texink_integrations::github::sign(WEBHOOK_SECRET, body.as_bytes());
    let ok = send(signature.clone(), "d2").await.unwrap();
    assert_eq!(ok.status(), 204);
    assert_eq!(count().await, 0, "revoking the App forgets the tokens");
    let again = send(signature, "d2").await.unwrap();
    assert_eq!(again.status(), 204);
    let deliveries: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(deliveries, 1);
}
