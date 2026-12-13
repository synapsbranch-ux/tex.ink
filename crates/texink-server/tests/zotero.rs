#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Zotero against the fake Zotero in `tests/e2e/fake-zotero.mjs` (run with
//! Node): the OAuth 1.0a exchange with signatures checked, the encrypted
//! key, linking a collection, the `.bib` file with keys that stay when
//! items are renamed, not-modified syncs, the scheduled refresh with
//! backoff on 429, citation search that adds entries from outside the
//! collection, roles, and disconnecting.

mod common;

use std::process::Stdio;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::collab_client::{new_doc, new_project, start_with, stored_text, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use texink_db::projects::DbRole;
use tokio::process::{Child, Command};
use uuid::Uuid;

struct Fake {
    base: String,
    _child: Child,
    http: reqwest::Client,
}

impl Fake {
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
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn start_fake(port: u16) -> Fake {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fake-zotero.mjs"
    );
    let child = Command::new("node")
        .arg(script)
        .env("FAKE_ZOTERO_PORT", port.to_string())
        .env("FAKE_ZOTERO_CLIENT_KEY", "zk-test")
        .env("FAKE_ZOTERO_CLIENT_SECRET", "zs-test")
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("node runs the fake Zotero");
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
    panic!("the fake Zotero did not start");
}

fn config(port: u16) -> Config {
    let mut config = Config::default();
    config.zotero.client_key = "zk-test".into();
    config.zotero.client_secret = "zs-test".into();
    config.zotero.api_url = format!("http://127.0.0.1:{port}");
    config.zotero.web_url = format!("http://127.0.0.1:{port}");
    config
}

/// Connects Zotero the way a browser would. Returns where TexInk sent it.
async fn connect(app: &common::TestApp, fake: &Fake, token: &str, decline: bool) -> String {
    let (status, body) = app
        .post(
            "/api/v1/me/zotero/connect",
            Some(token),
            json!({ "return_to": "/account/integrations" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut url = body["url"].as_str().unwrap().to_owned();
    assert!(url.contains("write_access=0"), "read-only: {url}");
    if decline {
        url.push_str("&decline=1");
    }
    let to_callback = fake.http.get(&url).send().await.unwrap();
    assert_eq!(to_callback.status(), 302);
    let callback = to_callback.headers()["location"]
        .to_str()
        .unwrap()
        .to_owned();
    let back = fake.http.get(&callback).send().await.unwrap();
    assert_eq!(back.status(), 303);
    let location = back.headers()["location"].to_str().unwrap().to_owned();
    // A temporary token works once.
    let again = fake.http.get(&callback).send().await.unwrap();
    assert!(
        again.headers()["location"]
            .to_str()
            .unwrap()
            .ends_with("zotero=expired")
    );
    location
}

async fn bib(app: &common::TestApp, token: &str, project: Uuid, name: &str) -> Option<String> {
    let (_, files) = app
        .get(&format!("/api/v1/projects/{project}/files"), Some(token))
        .await;
    let id: Uuid = files
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == name)?["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    Some(stored_text(app, token, project, id).await)
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn connect_link_sync_and_cite(pool: PgPool) {
    let port = free_port();
    let (app, _addr) = start_with(pool.clone(), config(port)).await;
    let fake = start_fake(port).await;

    let owner = app.login("zoe");
    let viewer = app.login("vic");
    let stranger = app.login("sam");
    let project = new_project(&app, &owner).await;
    new_doc(&app, &owner, project, "main.tex", "Hello\n").await;
    let owner_id = user_id(&app, &owner).await;
    let viewer_id = user_id(&app, &viewer).await;
    app.db
        .projects()
        .upsert_member(project, viewer_id, DbRole::Viewer)
        .await
        .unwrap();
    let zp = format!("/api/v1/projects/{project}/zotero");

    let (_, me) = app.get("/api/v1/me/zotero", Some(&owner)).await;
    assert_eq!(me["available"], true);
    assert_eq!(me["connected"], false);
    let (status, _) = app.get("/api/v1/me/zotero/libraries", Some(&owner)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "not connected yet");
    let (status, _) = app.get(&zp, Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Declining on zotero.org stores nothing.
    let declined = connect(&app, &fake, &owner, true).await;
    assert!(declined.ends_with("zotero=declined"), "{declined}");
    let (_, me) = app.get("/api/v1/me/zotero", Some(&owner)).await;
    assert_eq!(me["connected"], false);

    let location = connect(&app, &fake, &owner, false).await;
    assert!(
        location.ends_with("/account/integrations?zotero=connected"),
        "{location}"
    );
    let (_, me) = app.get("/api/v1/me/zotero", Some(&owner)).await;
    assert_eq!(me["connected"], true);
    assert_eq!(me["username"], "ada-reads");
    // The key is stored encrypted.
    let keys = fake.get("/_test/keys").await;
    let key = keys[0].as_str().unwrap().to_owned();
    let stored: Vec<u8> =
        sqlx::query_scalar("SELECT api_key FROM zotero_accounts WHERE user_id = $1")
            .bind(owner_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!stored.windows(key.len()).any(|w| w == key.as_bytes()));

    // Libraries and collections, named by Zotero.
    let (status, libs) = app.get("/api/v1/me/zotero/libraries", Some(&owner)).await;
    assert_eq!(status, StatusCode::OK, "{libs}");
    assert_eq!(libs[0]["name"], "My Library");
    assert_eq!(libs[1]["name"], "Lab Reading Group");
    let (_, cols) = app
        .get(
            "/api/v1/me/zotero/collections?kind=user&id=475425",
            Some(&owner),
        )
        .await;
    assert_eq!(cols.as_array().unwrap().len(), 2);
    let (status, _) = app
        .get(
            "/api/v1/me/zotero/collections?kind=group&id=1",
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not one of their libraries");

    // Viewers cannot link; bad paths and unknown collections are refused.
    let body =
        json!({ "library_kind": "user", "library_id": 475425, "collection_key": "THESIS01" });
    let (status, _) = app
        .call(Method::PUT, &zp, Some(&viewer), Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .call(
            Method::PUT,
            &zp,
            Some(&owner),
            Some(json!({ "library_kind": "user", "library_id": 475425, "path": "../x.bib" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .call(
            Method::PUT,
            &zp,
            Some(&owner),
            Some(json!({ "library_kind": "user", "library_id": 475425, "collection_key": "NOPE" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Link the Thesis collection: the .bib appears with two entries (the
    // note is not a reference).
    let (status, linked) = app.call(Method::PUT, &zp, Some(&owner), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{linked}");
    assert_eq!(linked["link"]["collection_name"], "Thesis");
    assert_eq!(linked["link"]["path"], "zotero.bib");
    assert_eq!(linked["sync"]["items"], 2);
    assert_eq!(linked["sync"]["changed"], true);
    let text = bib(&app, &owner, project, "zotero.bib").await.unwrap();
    assert!(text.starts_with("% Zotero: My Library / Thesis."), "{text}");
    assert!(text.contains("@article{lovelace_notes_1843,"), "{text}");
    assert!(text.contains("@article{turing_computable_1936,"), "{text}");
    assert!(!text.contains("knuth"), "{text}");
    let (_, info) = app.get(&zp, Some(&viewer)).await;
    assert_eq!(info["can_edit"], false);
    assert_eq!(info["link"]["item_count"], 2);
    assert_eq!(info["link"]["linked_by_you"], false);

    // Nothing changed: Zotero answers "not modified" and the file stays.
    let (status, sync) = app
        .post(&format!("{zp}/sync"), Some(&owner), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{sync}");
    assert_eq!(sync["changed"], false);

    // Renaming an item in Zotero changes its title but never its key.
    fake.post(
        "/_test/edit",
        json!({ "key": "LOVE1843", "title": "Sketch of the Analytical Engine" }),
    )
    .await;
    let (_, sync) = app
        .post(&format!("{zp}/sync"), Some(&owner), json!({}))
        .await;
    assert_eq!(sync["changed"], true);
    let text = bib(&app, &owner, project, "zotero.bib").await.unwrap();
    assert!(text.contains("@article{lovelace_notes_1843,"), "{text}");
    assert!(text.contains("Sketch of the Analytical Engine"), "{text}");
    assert!(!text.contains("lovelace_sketch"), "{text}");

    // The scheduled refresh: a new item in the collection arrives when the
    // link is due; Zotero being busy backs off instead.
    fake.post(
        "/_test/add",
        json!({ "collection": "THESIS01", "title": "Computing Machinery and Intelligence", "author": "Turing, Alan", "year": 1950 }),
    )
    .await;
    fake.post("/_test/busy", json!({ "count": 1 })).await;
    sqlx::query("UPDATE zotero_links SET next_sync_at = now() WHERE project_id = $1")
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    let ctx = texink_server::api_context(&app.state);
    texink_api::zotero::sync_due(&ctx, 10).await.unwrap();
    let (failures, wait, error): (i32, f64, Option<String>) = sqlx::query_as(
        "SELECT failures, EXTRACT(EPOCH FROM next_sync_at - now())::float8, last_error
         FROM zotero_links WHERE project_id = $1",
    )
    .bind(project)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(failures, 1);
    assert!(wait > 200.0, "backs off: {wait}");
    assert!(error.unwrap().contains("busy"));
    sqlx::query("UPDATE zotero_links SET next_sync_at = now() WHERE project_id = $1")
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(texink_api::zotero::sync_due(&ctx, 10).await.unwrap(), 1);
    let text = bib(&app, &owner, project, "zotero.bib").await.unwrap();
    assert!(text.contains("@article{turing_computing_1950,"), "{text}");
    let (_, info) = app.get(&zp, Some(&owner)).await;
    assert_eq!(info["link"]["item_count"], 3);
    assert!(info["link"]["last_error"].is_null());
    // Not due again until the refresh interval passes.
    assert_eq!(texink_api::zotero::sync_due(&ctx, 10).await.unwrap(), 0);

    // Citation search covers the whole library; citing an item outside the
    // collection adds it (with its pinned key) and it stays after syncs.
    let (status, found) = app
        .get(&format!("{zp}/search?q=literate"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found[0]["key"], "KNUT1984");
    assert!(found[0]["citekey"].is_null());
    let (status, _) = app
        .get(&format!("{zp}/search?q=literate"), Some(&viewer))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, cited) = app
        .post(
            &format!("{zp}/cite"),
            Some(&owner),
            json!({ "items": ["KNUT1984", "TURI1936"] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{cited}");
    assert_eq!(
        cited["citekeys"],
        json!(["knuth1984", "turing_computable_1936"])
    );
    let (_, sync) = app
        .post(&format!("{zp}/sync"), Some(&owner), json!({}))
        .await;
    assert_eq!(sync["items"], 4);
    let text = bib(&app, &owner, project, "zotero.bib").await.unwrap();
    assert!(text.contains("@article{knuth1984,"), "{text}");
    let (_, found) = app
        .get(&format!("{zp}/search?q=literate"), Some(&owner))
        .await;
    assert_eq!(found[0]["citekey"], "knuth1984");
    let (status, _) = app
        .post(
            &format!("{zp}/cite"),
            Some(&owner),
            json!({ "items": ["ZZZZ9999"] }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A deleted .bib comes back on the next sync.
    let (_, files) = app
        .get(&format!("/api/v1/projects/{project}/files"), Some(&owner))
        .await;
    let id = files
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "zotero.bib")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _) = app
        .delete(
            &format!("/api/v1/projects/{project}/files/{id}"),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    sqlx::query("UPDATE zotero_links SET next_sync_at = now() WHERE project_id = $1")
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    texink_api::zotero::sync_due(&ctx, 10).await.unwrap();
    assert!(
        bib(&app, &owner, project, "zotero.bib")
            .await
            .unwrap()
            .contains("knuth1984")
    );

    // Disconnecting deletes the key on Zotero and pauses the project.
    let (status, _) = app.delete("/api/v1/me/zotero", Some(&owner)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(fake.get("/_test/keys").await, json!([]));
    let (_, info) = app.get(&zp, Some(&owner)).await;
    assert_eq!(info["link"]["state"], "unavailable");
    let (status, _) = app.get(&format!("{zp}/search?q=x"), Some(&owner)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Reconnecting brings it back; unlinking keeps the file.
    connect(&app, &fake, &owner, false).await;
    let (_, info) = app.get(&zp, Some(&owner)).await;
    assert_eq!(info["link"]["state"], "ok");
    let (status, _) = app.delete(&zp, Some(&owner)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(bib(&app, &owner, project, "zotero.bib").await.is_some());
    let (_, info) = app.get(&zp, Some(&owner)).await;
    assert!(info["link"].is_null());
}
