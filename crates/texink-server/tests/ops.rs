#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Running the service: feature flags, maintenance mode, refused sign-up
//! domains, personal data exports and erasure (GDPR), the status page with
//! incidents and automatic checks, and the console's product, jobs and
//! abuse reports.

mod common;

use std::io::{Cursor, Read};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use tower::ServiceExt;
use uuid::Uuid;

fn admin_token(app: &TestApp, subject: &str) -> String {
    let mut claims = TestIssuer::claims(subject, "Operator");
    claims["urn:zitadel:iam:org:project:roles"] = json!({ "admin": { "org": "texink" } });
    claims["amr"] = json!(["pwd", "mfa", "otp"]);
    app.issuer.sign(&claims)
}

fn token_with_email(app: &TestApp, subject: &str, email: &str) -> String {
    let mut claims = TestIssuer::claims(subject, "Someone");
    claims["email"] = json!(email);
    app.issuer.sign(&claims)
}

async fn user_id(app: &TestApp, token: &str) -> Uuid {
    let (status, me) = app.get("/api/v1/me", Some(token)).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    me["id"].as_str().unwrap().parse().unwrap()
}

async fn bytes(app: &TestApp, uri: &str, token: &str) -> (StatusCode, Vec<u8>) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn feature_flags_by_rule_and_exception(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "ops1");
    let alice = app.login("alice");
    let bob = app.login("bob");
    user_id(&app, &alice).await;
    user_id(&app, &bob).await;

    let (status, _) = app
        .post(
            "/api/v1/admin/flags",
            Some(&alice),
            json!({"key": "new_editor"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = app
        .post(
            "/api/v1/admin/flags",
            Some(&root),
            json!({"key": "Bad Key!"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, flag) = app
        .post(
            "/api/v1/admin/flags",
            Some(&root),
            json!({"key": "new_editor", "description": "The new editor"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{flag}");
    assert_eq!(flag["everyone"], false);
    let (status, _) = app
        .post(
            "/api/v1/admin/flags",
            Some(&root),
            json!({"key": "new_editor"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Off for everyone; on for alice by exception.
    let (_, features) = app.get("/api/v1/me/features", Some(&alice)).await;
    assert_eq!(features["flags"], json!([]));
    let (status, list) = app
        .post(
            "/api/v1/admin/flags/new_editor/overrides",
            Some(&root),
            json!({"email": "alice@example.com", "enabled": true}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list[0]["email"], "alice@example.com");
    let (_, features) = app.get("/api/v1/me/features", Some(&alice)).await;
    assert_eq!(features["flags"], json!(["new_editor"]));
    let (_, features) = app.get("/api/v1/me/features", Some(&bob)).await;
    assert_eq!(features["flags"], json!([]));

    // The free plan gets it; an exception turns it off for bob.
    let (status, flag) = app
        .put(
            "/api/v1/admin/flags/new_editor",
            Some(&root),
            json!({"description": "The new editor", "plans": ["free"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{flag}");
    assert_eq!(flag["forced_on"], 1);
    app.post(
        "/api/v1/admin/flags/new_editor/overrides",
        Some(&root),
        json!({"email": "bob@example.com", "enabled": false}),
    )
    .await;
    let (_, features) = app.get("/api/v1/me/features", Some(&bob)).await;
    assert_eq!(features["flags"], json!([]));
    let bob_id = user_id(&app, &bob).await;
    let (status, _) = app
        .delete(
            &format!("/api/v1/admin/flags/new_editor/overrides/{bob_id}"),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, features) = app.get("/api/v1/me/features", Some(&bob)).await;
    assert_eq!(features["flags"], json!(["new_editor"]));

    // 100 % rollout reaches everyone.
    app.put(
        "/api/v1/admin/flags/new_editor",
        Some(&root),
        json!({"percent": 100}),
    )
    .await;
    let (_, features) = app.get("/api/v1/me/features", Some(&bob)).await;
    assert_eq!(features["flags"], json!(["new_editor"]));

    let (status, _) = app
        .delete("/api/v1/admin/flags/new_editor", Some(&root))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, features) = app.get("/api/v1/me/features", Some(&alice)).await;
    assert_eq!(features["flags"], json!([]));
    let (_, audit) = app.get("/api/v1/admin/audit", Some(&root)).await;
    assert!(audit.to_string().contains("flag.override"), "{audit}");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn maintenance_mode_pauses_changes_but_not_reading(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "ops1");
    let alice = app.login("alice");
    let (status, project) = app
        .post("/api/v1/projects", Some(&alice), json!({"name": "Before"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");

    let (status, settings) = app
        .put(
            "/api/v1/admin/settings/maintenance",
            Some(&root),
            json!({"enabled": true, "message": "Upgrading the database"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(settings["maintenance"]["enabled"], true);

    let (status, body) = app
        .post("/api/v1/projects", Some(&alice), json!({"name": "During"}))
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["message"], "Upgrading the database");
    let (status, _) = app.get("/api/v1/projects", Some(&alice)).await;
    assert_eq!(status, StatusCode::OK);
    // Everyone sees the banner.
    let (_, banners) = app.get("/api/v1/banners", Some(&alice)).await;
    assert!(
        banners.to_string().contains("Upgrading the database"),
        "{banners}"
    );
    // Operators keep working.
    let (status, body) = app
        .post("/api/v1/projects", Some(&root), json!({"name": "Ops"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, page) = app.get("/api/v1/status", None).await;
    assert_eq!(page["status"], "maintenance");

    let (status, _) = app
        .put(
            "/api/v1/admin/settings/maintenance",
            Some(&root),
            json!({"enabled": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app
        .post("/api/v1/projects", Some(&alice), json!({"name": "After"}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, banners) = app.get("/api/v1/banners", Some(&alice)).await;
    assert!(
        !banners.to_string().contains("Upgrading the database"),
        "{banners}"
    );
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn blocked_and_disposable_domains_cannot_sign_up(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "ops1");
    let early = token_with_email(&app, "early", "early@spam-farm.test");
    let early_id = user_id(&app, &early).await;
    // Signed up a while ago, before the domain was blocked.
    sqlx::query("UPDATE users SET created_at = now() - interval '1 hour' WHERE id = $1")
        .bind(early_id)
        .execute(app.db.pool())
        .await
        .unwrap();

    let (status, body) = app
        .post(
            "/api/v1/admin/abuse/blocked-domains",
            Some(&root),
            json!({"domain": "gmail.com"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, list) = app
        .post(
            "/api/v1/admin/abuse/blocked-domains",
            Some(&root),
            json!({"domain": "@Spam-Farm.test", "reason": "bots"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list[0]["domain"], "spam-farm.test");

    // New accounts from the domain are refused; an older one keeps working.
    let late = token_with_email(&app, "late", "late@spam-farm.test");
    let (status, body) = app.get("/api/v1/me", Some(&late)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _) = app.get("/api/v1/me", Some(&early)).await;
    assert_eq!(status, StatusCode::OK);

    // Disposable providers only when the switch is on.
    let temp = token_with_email(&app, "temp1", "x@mailinator.com");
    let (status, _) = app.get("/api/v1/me", Some(&temp)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app
        .put(
            "/api/v1/admin/settings/signups",
            Some(&root),
            json!({"block_disposable": true}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let temp2 = token_with_email(&app, "temp2", "y@sub.mailinator.com");
    let (status, _) = app.get("/api/v1/me", Some(&temp2)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, report) = app.get("/api/v1/admin/abuse", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["block_disposable"], true);
    let suspects = report["suspect_signups"].as_array().unwrap();
    assert!(
        suspects
            .iter()
            .any(|s| s["email"] == "late@spam-farm.test" && s["banned"] == true),
        "{report}"
    );
    assert!(
        suspects.iter().any(|s| s["email"] == "x@mailinator.com"),
        "{report}"
    );

    let (status, list) = app
        .delete(
            "/api/v1/admin/abuse/blocked-domains/spam-farm.test",
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list, json!([]));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn personal_data_export_and_erasure(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "ops1");
    let alice = app.login("alice");
    let bob = app.login("bob");
    let alice_id = user_id(&app, &alice).await;
    user_id(&app, &bob).await;
    let (status, project) = app
        .post("/api/v1/projects", Some(&alice), json!({"name": "Thesis"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");

    let (status, request) = app
        .post("/api/v1/me/privacy/export", Some(&alice), json!({}))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{request}");
    assert_eq!(request["status"], "open");
    let id = request["id"].as_str().unwrap().to_owned();
    // Asking again while it is built returns the same request.
    let (_, again) = app
        .post("/api/v1/me/privacy/export", Some(&alice), json!({}))
        .await;
    assert_eq!(again["id"], request["id"]);

    let ctx = texink_server::api_context(&app.state);
    assert_eq!(texink_api::ops::build_exports(&ctx).await.unwrap(), 1);
    assert_eq!(texink_api::ops::build_exports(&ctx).await.unwrap(), 0);

    let (_, mine) = app.get("/api/v1/me/privacy", Some(&alice)).await;
    assert_eq!(mine["requests"][0]["status"], "done", "{mine}");
    assert!(mine["requests"][0]["size_bytes"].as_i64().unwrap() > 0);
    assert!(mine["requests"][0].get("blob_sha256").is_none());

    let (status, zip) = bytes(&app, &format!("/api/v1/me/privacy/{id}/download"), &alice).await;
    assert_eq!(status, StatusCode::OK);
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    let mut account = String::new();
    archive
        .by_name("data/account.json")
        .unwrap()
        .read_to_string(&mut account)
        .unwrap();
    assert!(account.contains("alice@example.com"), "{account}");
    let names: Vec<String> = (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("projects/Thesis (") && n.ends_with(".tex")),
        "{names:?}"
    );

    // Nobody else can fetch it; one copy a day.
    let (status, _) = bytes(&app, &format!("/api/v1/me/privacy/{id}/download"), &bob).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .post("/api/v1/me/privacy/export", Some(&alice), json!({}))
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // The console lists it and can fetch the archive.
    let (status, list) = app.get("/api/v1/admin/privacy", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["requests"]["total"], 1);
    let (status, _) = bytes(&app, &format!("/api/v1/admin/privacy/{id}/download"), &root).await;
    assert_eq!(status, StatusCode::OK);

    // A deletion request entered for bob, erased after typing his email.
    let (status, erase) = app
        .post(
            "/api/v1/admin/privacy",
            Some(&root),
            json!({"email": "bob@example.com", "kind": "deletion", "note": "By email"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{erase}");
    let (_, list) = app
        .get("/api/v1/admin/privacy?open=true", Some(&root))
        .await;
    assert_eq!(list["open"], 1);
    assert_eq!(list["overdue"], 0);
    let erase_id = erase["id"].as_str().unwrap();
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/privacy/{erase_id}/erase"),
            Some(&root),
            json!({"confirm_email": "someone@example.com"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, done) = app
        .post(
            &format!("/api/v1/admin/privacy/{erase_id}/erase"),
            Some(&root),
            json!({"confirm_email": "BOB@example.com"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["status"], "done");
    assert!(
        app.db
            .users()
            .by_email("bob@example.com")
            .await
            .unwrap()
            .is_empty()
    );

    // An account deleted by its owner is on record too.
    let (status, _) = app
        .call(
            Method::DELETE,
            "/api/v1/me",
            Some(&alice),
            Some(json!({"confirm_email": "alice@example.com"})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = app.get("/api/v1/admin/privacy", Some(&root)).await;
    let items = list["requests"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|r| r["email"] == "alice@example.com" && r["kind"] == "deletion"),
        "{list}"
    );
    let _ = alice_id;
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn status_page_incidents_and_checks(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "ops1");

    let (status, page) = app.get("/api/v1/status", None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["status"], "operational");
    assert_eq!(page["components"][0]["key"], "app");
    assert_eq!(page["components"][0]["days"].as_array().unwrap().len(), 90);

    let (status, body) = app
        .post(
            "/api/v1/admin/status/incidents",
            Some(&root),
            json!({"title": "Slow compiles", "impact": "major", "status": "investigating",
                   "components": ["compile"], "message": "We are looking into it."}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let incident = body["incidents"][0]["id"].as_str().unwrap().to_owned();
    let (_, page) = app.get("/api/v1/status", None).await;
    assert_eq!(page["status"], "outage");
    assert_eq!(page["active"][0]["title"], "Slow compiles");
    assert_eq!(
        page["active"][0]["updates"][0]["message"],
        "We are looking into it."
    );

    let (status, body) = app
        .post(
            &format!("/api/v1/admin/status/incidents/{incident}/updates"),
            Some(&root),
            json!({"status": "resolved", "message": "Fixed."}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, page) = app.get("/api/v1/status", None).await;
    assert_eq!(page["status"], "operational", "{page}");
    assert_eq!(page["recent"][0]["status"], "resolved");
    assert_eq!(page["recent"][0]["updates"].as_array().unwrap().len(), 2);

    // Automatic checks: the database answers; no compile worker is running.
    let ctx = texink_server::api_context(&app.state);
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    texink_api::ops::run_checks(&ctx, &http).await.unwrap();
    // One failure is not enough to mark a component degraded; two are.
    let (_, page) = app.get("/api/v1/status", None).await;
    assert_eq!(page["status"], "operational", "{page}");
    texink_api::ops::run_checks(&ctx, &http).await.unwrap();
    let (_, page) = app.get("/api/v1/status", None).await;
    let component = |key: &str| {
        page["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["key"] == key)
            .cloned()
            .unwrap()
    };
    assert_eq!(component("app")["status"], "operational");
    assert_eq!(component("app")["uptime"], 1.0);
    assert_eq!(component("compile")["status"], "degraded");

    let (status, _) = app
        .delete(
            &format!("/api/v1/admin/status/incidents/{incident}"),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn product_jobs_fraud_and_summary(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "ops1");
    let alice = app.login("alice");
    app.post("/api/v1/projects", Some(&alice), json!({"name": "A"}))
        .await;

    let (status, report) = app.get("/api/v1/admin/product?days=30", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["funnel"]["signed_up"].as_i64().unwrap() >= 1);
    assert!(report["funnel"]["created_project"].as_i64().unwrap() >= 1);
    assert_eq!(report["active"].as_array().unwrap().len(), 30);
    assert_eq!(report["cohorts"][0]["size"], 2, "{report}");
    assert!(report["active_users"].as_i64().unwrap() >= 1);

    // A job that gave up can be queued again.
    let dead = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, state, attempts, last_error, finished_at)
         VALUES ($1, 'test.kind', '{}', 'dead', 5, 'boom', now())",
    )
    .bind(dead)
    .execute(app.db.pool())
    .await
    .unwrap();
    let (status, jobs) = app.get("/api/v1/admin/jobs", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{jobs}");
    assert_eq!(jobs["dead"][0]["last_error"], "boom");
    let (_, summary) = app.get("/api/v1/admin/ops/summary", Some(&root)).await;
    assert_eq!(summary["dead_jobs"], 1, "{summary}");
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/jobs/{dead}/retry"),
            Some(&root),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, jobs) = app.get("/api/v1/admin/jobs", Some(&root)).await;
    assert_eq!(jobs["dead"], json!([]));

    // A Radar warning shows in the abuse report and on Today.
    app.db
        .ops()
        .save_fraud_warning(
            "issfr_1",
            Some("ch_1"),
            "made_with_stolen_card",
            true,
            None,
            Some(1200),
            Some("eur"),
            time::OffsetDateTime::now_utc(),
        )
        .await
        .unwrap();
    let (_, report) = app.get("/api/v1/admin/abuse", Some(&root)).await;
    assert_eq!(
        report["fraud_warnings"][0]["fraud_type"],
        "made_with_stolen_card"
    );
    let (_, summary) = app.get("/api/v1/admin/ops/summary", Some(&root)).await;
    assert_eq!(summary["fraud_warnings"], 1);
    assert_eq!(summary["maintenance"], false);
    let _: Value = summary;
}
