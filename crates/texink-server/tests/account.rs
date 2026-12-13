#![allow(clippy::unwrap_used)]
//! Account routes: profile, entitlements, plans and personal access tokens.

mod common;

use axum::http::StatusCode;
use common::TestApp;
use serde_json::json;
use sqlx::PgPool;
use texink_db::billing::{BillingPeriod, SubscriptionStatus};
use time::{Duration, OffsetDateTime};

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn me_creates_the_account_on_first_call(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.login("ada");
    let (status, me) = app.get("/api/v1/me", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["display_name"], "User ada");
    assert_eq!(me["admin"], false);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn banned_account_is_refused(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.login("mallory");
    let (_, me) = app.get("/api/v1/me", Some(&token)).await;
    let id = me["id"].as_str().unwrap().parse().unwrap();
    app.db.users().set_ban(id, Some("abuse")).await.unwrap();
    let (status, body) = app.get("/api/v1/me", Some(&token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "account_banned");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn plans_are_public(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, plans) = app.get("/api/v1/plans", None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<_> = plans
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["plan"].clone())
        .collect();
    assert_eq!(
        names,
        [json!("free"), json!("pro"), json!("max"), json!("team")]
    );
    assert_eq!(plans[1]["price_monthly_cents"], 3000);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn entitlements_follow_the_subscription(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.login("pro-user");
    let (_, e) = app.get("/api/v1/me/entitlements", Some(&token)).await;
    assert_eq!(e["plan"], "free");
    assert_eq!(e["source"]["kind"], "default");
    assert_eq!(e["compile_timeout_secs"], 20);

    let (_, me) = app.get("/api/v1/me", Some(&token)).await;
    let user_id = me["id"].as_str().unwrap().parse().unwrap();
    let workspace = app.db.users().personal_workspace(user_id).await.unwrap();
    app.db
        .billing()
        .upsert_subscription(
            workspace,
            "pro",
            SubscriptionStatus::Canceled,
            BillingPeriod::Monthly,
            1,
            "cus_test",
            "sub_test",
            OffsetDateTime::now_utc() + Duration::days(5),
            true,
            None,
        )
        .await
        .unwrap();
    let (_, e) = app.get("/api/v1/me/entitlements", Some(&token)).await;
    assert_eq!(e["plan"], "pro");
    assert_eq!(e["source"]["kind"], "subscription");
    assert_eq!(e["source"]["cancel_at_period_end"], true);
    assert_eq!(e["compile_timeout_secs"], 240);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn free_plan_tokens_are_read_only_and_limited_to_two(pool: PgPool) {
    let app = TestApp::new(pool);
    let session = app.login("tok");

    let (status, body) = app
        .post(
            "/api/v1/me/tokens",
            Some(&session),
            json!({"name": "w", "scope": "write"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "feature_not_in_plan");
    assert_eq!(body["error"]["limit"], "mcp_write");

    let mut ids = Vec::new();
    for name in ["one", "two"] {
        let (status, created) = app
            .post(
                "/api/v1/me/tokens",
                Some(&session),
                json!({"name": name, "scope": "read", "expires_in_days": 30}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(created["token"].as_str().unwrap().starts_with("tink_"));
        ids.push(created["id"].as_str().unwrap().to_owned());
    }
    let (status, body) = app
        .post(
            "/api/v1/me/tokens",
            Some(&session),
            json!({"name": "three", "scope": "read"}),
        )
        .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(body["error"]["limit"], "personal_access_tokens");

    // Revoking one frees a slot.
    let (status, _) = app
        .delete(&format!("/api/v1/me/tokens/{}", ids[0]), Some(&session))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = app.get("/api/v1/me/tokens", Some(&session)).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(list[0].get("token").is_none(), "the token is never listed");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_token_authenticates_but_cannot_mint_tokens(pool: PgPool) {
    let app = TestApp::new(pool);
    let session = app.login("mcp");
    let (_, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&session),
            json!({"name": "cli", "scope": "read"}),
        )
        .await;
    let pat = created["token"].as_str().unwrap();

    let (status, me) = app.get("/api/v1/me", Some(pat)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["display_name"], "User mcp");
    let (status, _) = app
        .post(
            "/api/v1/me/tokens",
            Some(pat),
            json!({"name": "x", "scope": "read"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn token_input_is_validated(pool: PgPool) {
    let app = TestApp::new(pool);
    let session = app.login("val");
    for body in [
        json!({"name": "", "scope": "read"}),
        json!({"name": "x", "scope": "read", "expires_in_days": 0}),
        json!({"name": "x", "scope": "read", "expires_in_days": 400}),
    ] {
        let (status, _) = app.post("/api/v1/me/tokens", Some(&session), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn client_config_is_public(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, body) = app.get("/api/v1/client-config", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["issuer"], texink_auth::testing::ISSUER);
    assert_eq!(body["web_client_id"], "texink-web");
    let scopes = body["scopes"].as_array().unwrap();
    assert!(scopes.contains(&json!("openid")));
    assert!(scopes.contains(&json!(format!(
        "urn:zitadel:iam:org:project:id:{}:aud",
        texink_auth::testing::AUDIENCE
    ))));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn preferences_default_save_and_validate(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.login("ada");
    let (status, prefs) = app.get("/api/v1/me/preferences", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(prefs["font_size"], 14);
    assert_eq!(prefs["appearance"], "system");

    let mut changed = prefs.clone();
    changed["keymap"] = json!("vim");
    changed["font_size"] = json!(16);
    changed["appearance"] = json!("dark");
    let (status, _) = app
        .call(
            axum::http::Method::PUT,
            "/api/v1/me/preferences",
            Some(&token),
            Some(changed.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, saved) = app.get("/api/v1/me/preferences", Some(&token)).await;
    assert_eq!(saved, changed);

    let mut bad = changed.clone();
    bad["keymap"] = json!("nano");
    let (status, body) = app
        .call(
            axum::http::Method::PUT,
            "/api/v1/me/preferences",
            Some(&token),
            Some(bad),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("keymap")
    );
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn usage_counts_projects_and_tokens(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.login("ada");
    let (_, usage) = app.get("/api/v1/me/usage", Some(&token)).await;
    assert_eq!(
        usage,
        json!({"projects": 0, "storage_bytes": 0, "personal_access_tokens": 0})
    );
    app.post("/api/v1/projects", Some(&token), json!({"name": "Thesis"}))
        .await;
    app.post(
        "/api/v1/me/tokens",
        Some(&token),
        json!({"name": "cli", "scope": "read"}),
    )
    .await;
    let (_, usage) = app.get("/api/v1/me/usage", Some(&token)).await;
    assert_eq!(usage["projects"], 1);
    assert_eq!(usage["personal_access_tokens"], 1);
    assert!(usage["storage_bytes"].is_i64());
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn deleting_the_account_removes_it_for_good(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let ada = app.login("ada");
    let bob = app.login("bob");
    let (_, project) = app
        .post("/api/v1/projects", Some(&ada), json!({"name": "Thesis"}))
        .await;
    let project_id = project["id"].as_str().unwrap().to_owned();
    let (_, bobs) = app
        .post("/api/v1/projects", Some(&bob), json!({"name": "Paper"}))
        .await;
    let (_, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&ada),
            json!({"name": "cli", "scope": "read"}),
        )
        .await;
    let pat = created["token"].as_str().unwrap().to_owned();

    let confirm = |email: &str| Some(json!({"confirm_email": email}));
    let (status, _) = app
        .call(
            axum::http::Method::DELETE,
            "/api/v1/me",
            Some(&pat),
            confirm("ada@example.com"),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a token cannot delete the account"
    );
    let (status, _) = app
        .call(
            axum::http::Method::DELETE,
            "/api/v1/me",
            Some(&ada),
            confirm("bob@example.com"),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .call(
            axum::http::Method::DELETE,
            "/api/v1/me",
            Some(&ada),
            confirm(" ADA@example.com "),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The old session and the token are refused, and nothing is left.
    let (status, _) = app.get("/api/v1/me", Some(&ada)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app.get("/api/v1/me", Some(&pat)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM projects WHERE id = $1::uuid")
        .bind(&project_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE subject = 'ada'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(users, 0);
    // Other people's projects are untouched.
    let (status, _) = app
        .get(
            &format!("/api/v1/projects/{}", bobs["id"].as_str().unwrap()),
            Some(&bob),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Signing in again later starts a new, empty account.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let again = app.login("ada");
    let (status, me) = app.get("/api/v1/me", Some(&again)).await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = app.get("/api/v1/projects", Some(&again)).await;
    assert!(
        list.as_array().map(Vec::is_empty).unwrap_or(true),
        "{list} {me}"
    );
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn the_personal_dictionary_keeps_words(pool: PgPool) {
    let app = TestApp::new(pool);
    let ada = app.login("ada");
    for word in ["Zitadel", "TexInk", "Zitadel"] {
        let (status, body) = app
            .post("/api/v1/me/dictionary", Some(&ada), json!({"word": word}))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }
    let (status, _) = app
        .post(
            "/api/v1/me/dictionary",
            Some(&ada),
            json!({"word": "two words"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, dict) = app.get("/api/v1/me/dictionary", Some(&ada)).await;
    assert_eq!(dict["words"], json!(["TexInk", "Zitadel"]));
    let (status, _) = app.delete("/api/v1/me/dictionary/TexInk", Some(&ada)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, dict) = app.get("/api/v1/me/dictionary", Some(&ada)).await;
    assert_eq!(dict["words"], json!(["Zitadel"]));
    // Each user has their own.
    let bob = app.login("bob");
    let (_, dict) = app.get("/api/v1/me/dictionary", Some(&bob)).await;
    assert_eq!(dict["words"], json!([]));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn read_only_tokens_cannot_change_the_account(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let (_, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&alice),
            json!({"name": "ro", "scope": "read"}),
        )
        .await;
    let pat = created["token"].as_str().unwrap();
    let id = created["info"]["id"]
        .as_str()
        .or(created["id"].as_str())
        .unwrap()
        .to_string();
    // Routes without their own write check are covered by the backstop.
    let (status, body) = app
        .post(
            "/api/v1/me/dictionary",
            Some(pat),
            json!({"word": "Grothendieck"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _) = app
        .delete(&format!("/api/v1/me/tokens/{id}"), Some(pat))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.get("/api/v1/me", Some(pat)).await;
    assert_eq!(status, StatusCode::OK);
    // The session still revokes it.
    let (status, _) = app
        .delete(&format!("/api/v1/me/tokens/{id}"), Some(&alice))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
