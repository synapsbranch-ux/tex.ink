#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The admin API: who may use it, the overview and statistics, search,
//! bans that lock an account out at once, bonus credits, plan grants, plan
//! edits and custom contract plans, banners, compile workers and the audit
//! log with its CSV export.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use uuid::Uuid;

/// A session token for a platform admin; `mfa` says whether the sign-in
/// used a second factor.
fn admin_token(app: &TestApp, subject: &str, mfa: bool) -> String {
    let mut claims = TestIssuer::claims(subject, "Operator");
    claims["urn:zitadel:iam:org:project:roles"] = json!({ "admin": { "org": "texink" } });
    claims["amr"] = if mfa {
        json!(["pwd", "mfa", "otp"])
    } else {
        json!(["pwd"])
    };
    app.issuer.sign(&claims)
}

async fn user_id(app: &TestApp, token: &str) -> Uuid {
    let (_, me) = app.get("/api/v1/me", Some(token)).await;
    me["id"].as_str().unwrap().parse().unwrap()
}

async fn put(app: &TestApp, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
    app.call(Method::PUT, uri, Some(token), Some(body)).await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn only_admins_with_a_second_factor_get_in(pool: PgPool) {
    let app = TestApp::new(pool);
    let user = app.login("alice");
    let no_mfa = admin_token(&app, "ops1", false);
    let root = admin_token(&app, "ops2", true);

    for token in [&user, &no_mfa] {
        let (status, body) = app.get("/api/v1/admin/overview", Some(token)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
    let (status, body) = app.get("/api/v1/admin/overview", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let (_, body) = app.get("/api/v1/admin/overview", Some(&no_mfa)).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("second factor"),
        "{body}"
    );

    // /me tells the web app whether to offer the console.
    let (_, me) = app.get("/api/v1/me", Some(&root)).await;
    assert_eq!(me["admin"], true);
    let (_, me) = app.get("/api/v1/me", Some(&no_mfa)).await;
    assert_eq!(me["admin"], false);

    // A personal access token never reaches admin routes, even an admin's.
    let (status, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&root),
            json!({"name": "ops", "scope": "read"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let pat = created["token"].as_str().unwrap();
    let (status, _) = app.get("/api/v1/admin/overview", Some(pat)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, overview) = app.get("/api/v1/admin/overview", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{overview}");
    assert!(overview["users"].as_i64().unwrap() >= 3);
    assert!(overview["active_today"].as_i64().unwrap() >= 3);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn users_search_ban_credits_and_grants(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "root", true);
    let alice = app.login("alice");
    let bob = app.login("bob");
    let alice_id = user_id(&app, &alice).await;
    user_id(&app, &bob).await;
    let (status, project) = app
        .post("/api/v1/projects", Some(&alice), json!({"name": "Thesis"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");

    // Search by email.
    let (status, page) = app.get("/api/v1/admin/users?q=alice", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["email"], "alice@example.com");
    assert_eq!(page["items"][0]["projects"], 1);

    // The detail page explains the plan and shows usage.
    let (status, detail) = app
        .get(&format!("/api/v1/admin/users/{alice_id}"), Some(&root))
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["entitlements"]["plan"], "free");
    assert_eq!(detail["entitlements"]["source"]["kind"], "default");
    assert_eq!(detail["usage"]["projects"], 1);
    assert_eq!(detail["projects"][0]["name"], "Thesis");
    let workspace = detail["workspace_id"].as_str().unwrap().to_owned();

    // Ban: alice is locked out at once; an admin cannot ban themselves.
    let root_id = user_id(&app, &root).await;
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/users/{root_id}/ban"),
            Some(&root),
            json!({"reason": "test"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/users/{alice_id}/ban"),
            Some(&root),
            json!({"reason": ""}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a ban needs a reason");
    let (status, banned) = app
        .post(
            &format!("/api/v1/admin/users/{alice_id}/ban"),
            Some(&root),
            json!({"reason": "Spam projects"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{banned}");
    assert_eq!(banned["ban_reason"], "Spam projects");
    let (status, body) = app.get("/api/v1/projects", Some(&alice)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "account_banned");
    let (_, page) = app
        .get("/api/v1/admin/users?banned=true", Some(&root))
        .await;
    assert_eq!(page["total"], 1);
    let (status, _) = app
        .delete(&format!("/api/v1/admin/users/{alice_id}/ban"), Some(&root))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.get("/api/v1/projects", Some(&alice)).await;
    assert_eq!(status, StatusCode::OK);

    // Bonus credits land in the balance.
    let (status, balance) = app
        .post(
            &format!("/api/v1/admin/workspaces/{workspace}/credits"),
            Some(&root),
            json!({"credits": 250, "reason": "Conference demo"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{balance}");
    assert_eq!(balance["bonus_millicredits"], 250_000);
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/workspaces/{workspace}/credits"),
            Some(&root),
            json!({"credits": 0, "reason": "nothing"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A manual plan grant changes the plan at once, and can be revoked.
    let (status, ent) = app
        .post(
            &format!("/api/v1/admin/workspaces/{workspace}/grants"),
            Some(&root),
            json!({"plan": "pro", "reason": "Ambassador"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ent}");
    assert_eq!(ent["plan"], "pro");
    assert_eq!(ent["source"]["kind"], "grant");
    let (_, me_ent) = app.get("/api/v1/me/entitlements", Some(&alice)).await;
    assert_eq!(me_ent["plan"], "pro");
    let grant = ent["source"]["id"].as_str().unwrap().to_owned();
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/workspaces/{workspace}/grants"),
            Some(&root),
            json!({"plan": "nope", "reason": "x"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, ent) = app
        .delete(
            &format!("/api/v1/admin/workspaces/{workspace}/grants/{grant}"),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{ent}");
    assert_eq!(ent["plan"], "free");

    // Everything above is in the audit log, newest first.
    let (status, audit) = app.get("/api/v1/admin/audit", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{audit}");
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        [
            "plan.revoke",
            "plan.grant",
            "credits.grant",
            "user.unban",
            "user.ban"
        ]
    );
    assert_eq!(audit["items"][4]["actor_email"], "root@example.com");
    assert_eq!(audit["items"][4]["target_label"], "alice@example.com");
    assert_eq!(audit["items"][4]["detail"]["reason"], "Spam projects");
    let (_, filtered) = app
        .get("/api/v1/admin/audit?action=user.ban", Some(&root))
        .await;
    assert_eq!(filtered["total"], 1);
    let (_, searched) = app.get("/api/v1/admin/audit?q=alice", Some(&root)).await;
    assert_eq!(searched["total"], 5);

    // The user page lists the actions on the account.
    let (_, detail) = app
        .get(&format!("/api/v1/admin/users/{alice_id}"), Some(&root))
        .await;
    assert_eq!(detail["audit"].as_array().unwrap().len(), 5);
    assert_eq!(detail["audit"][0]["action"], "plan.revoke");
    assert!(!detail["grants"][0]["revoked_at"].is_null());
    assert_eq!(detail["credit_grants"][0]["credits"], 250.0);

    // CSV export with the same filters.
    let (status, csv) = app
        .get("/api/v1/admin/audit.csv?action=user.ban", Some(&root))
        .await;
    assert_eq!(status, StatusCode::OK);
    let csv = csv.as_str().unwrap();
    assert!(csv.starts_with("time,actor,action,target_kind,target_id,target,detail\n"));
    assert_eq!(csv.lines().count(), 2, "{csv}");
    assert!(csv.contains("user.ban,user"));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn plans_projects_banners_workers_and_stats(pool: PgPool) {
    let app = TestApp::new(pool);
    let root = admin_token(&app, "root", true);
    let alice = app.login("alice");

    // Edit a plan limit; the change shows in every workspace on the plan.
    let (status, plans) = app.get("/api/v1/admin/plans", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{plans}");
    let mut free = plans
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["plan"] == "free")
        .unwrap()
        .clone();
    free["compile_timeout_secs"] = json!(45);
    let (status, saved) = put(&app, "/api/v1/admin/plans/free", &root, free.clone()).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["compile_timeout_secs"], 45);
    let (_, ent) = app.get("/api/v1/me/entitlements", Some(&alice)).await;
    assert_eq!(ent["compile_timeout_secs"], 45);
    free["compile_timeout_secs"] = json!(0);
    let (status, _) = put(&app, "/api/v1/admin/plans/free", &root, free.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A custom contract plan, kept off the pricing page.
    let mut custom = free.clone();
    custom["plan"] = json!("uni-lyon");
    custom["display_name"] = json!("Université de Lyon");
    custom["compile_timeout_secs"] = json!(300);
    custom["per_seat"] = json!(true);
    let (status, created) = app
        .post("/api/v1/admin/plans", Some(&root), custom.clone())
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["custom"], true);
    let (status, _) = app.post("/api/v1/admin/plans", Some(&root), custom).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, public) = app.get("/api/v1/plans", None).await;
    assert!(
        public
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["plan"] != "uni-lyon")
    );

    let (_, audit) = app
        .get("/api/v1/admin/audit?action=plan.update", Some(&root))
        .await;
    assert_eq!(
        audit["items"][0]["detail"]["compile_timeout_secs"],
        json!({"from": 20, "to": 45})
    );

    // Projects: search and detail.
    let (_, project) = app
        .post(
            "/api/v1/projects",
            Some(&alice),
            json!({"name": "Lab report"}),
        )
        .await;
    let id = project["id"].as_str().unwrap();
    let (status, page) = app.get("/api/v1/admin/projects?q=lab", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["owner_email"], "alice@example.com");
    assert_eq!(page["items"][0]["state"], "active");
    let (status, detail) = app
        .get(&format!("/api/v1/admin/projects/{id}"), Some(&root))
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["members"][0]["role"], "owner");
    assert!(detail["docs"].as_i64().unwrap() >= 1);
    let (status, _) = app
        .get(
            &format!("/api/v1/admin/projects/{}", Uuid::now_v7()),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A banner published now is live for everyone; ending it removes it.
    let (status, banner) = app
        .post(
            "/api/v1/admin/banners",
            Some(&root),
            json!({"message": "Maintenance tonight at 22:00 UTC", "level": "warning"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{banner}");
    assert_eq!(banner["status"], "live");
    let (_, live) = app.get("/api/v1/banners", Some(&alice)).await;
    assert_eq!(live[0]["message"], "Maintenance tonight at 22:00 UTC");
    let (status, _) = app
        .post(
            "/api/v1/admin/banners",
            Some(&root),
            json!({"message": "x", "level": "loud"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            "/api/v1/admin/banners",
            Some(&root),
            json!({"message": "x", "level": "info", "link_url": "javascript:alert(1)"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let later = (time::OffsetDateTime::now_utc() + time::Duration::hours(2))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let (status, scheduled) = app
        .post(
            "/api/v1/admin/banners",
            Some(&root),
            json!({"message": "New templates are coming", "level": "info", "starts_at": later}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{scheduled}");
    assert_eq!(scheduled["status"], "scheduled");
    let (_, live) = app.get("/api/v1/banners", Some(&alice)).await;
    assert_eq!(live.as_array().unwrap().len(), 1, "scheduled banners wait");
    let (status, ended) = app
        .delete(
            &format!("/api/v1/admin/banners/{}", banner["id"].as_str().unwrap()),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ended["status"], "ended");
    let (_, live) = app.get("/api/v1/banners", Some(&alice)).await;
    assert!(live.as_array().unwrap().is_empty());

    // Workers reported by any server show with their tier and load.
    app.db
        .admin()
        .worker_seen(&texink_db::admin::WorkerPresence {
            id: Uuid::now_v7(),
            name: "compiler-a",
            server_origin: "http://server-1:8080",
            tier: "gvisor",
            slots: 4,
            running: 1,
            draining: false,
        })
        .await
        .unwrap();
    let (status, workers) = app.get("/api/v1/admin/workers", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{workers}");
    assert_eq!(workers["workers"][0]["tier"], "gvisor");
    assert_eq!(workers["workers"][0]["running"], 1);
    assert_eq!(workers["queue"]["queued"], 0);

    // Statistics: one row per day, today last.
    app.db.admin().snapshot().await.unwrap();
    let (status, stats) = app.get("/api/v1/admin/stats?days=7", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{stats}");
    let days = stats.as_array().unwrap();
    assert_eq!(days.len(), 7);
    let today = &days[6];
    assert_eq!(today["signups"], 2);
    assert_eq!(today["active_users"], 2);
    assert_eq!(today["projects_created"], 1);
    assert_eq!(today["total_users"], 2);

    let (status, ai) = app.get("/api/v1/admin/ai?days=14", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{ai}");
    assert_eq!(ai["by_day"].as_array().unwrap().len(), 14);

    let (status, teams) = app.get("/api/v1/admin/teams", Some(&root)).await;
    assert_eq!(status, StatusCode::OK, "{teams}");
    assert_eq!(teams["total"], 0);
}
