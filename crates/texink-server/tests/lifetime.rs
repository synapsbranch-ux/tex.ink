#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Lifetime deals against the Stripe fake: the public offer, a Solo
//! purchase that sets the plan, the refund window, an upgrade that pays only
//! the difference, team seats that stack and cap, the sale cap, and admin
//! grants and revocations.

mod common;

use std::process::Stdio;
use std::time::Duration;

use axum::http::StatusCode;
use common::TestApp;
use common::collab_client::user_id;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use texink_config::Config;
use tokio::process::{Child, Command};
use uuid::Uuid;

const STRIPE_KEY: &str = "sk_test_lifetime";
const STRIPE_HOOK: &str = "whsec_lifetime";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Stripe {
    base: String,
    http: reqwest::Client,
    _child: Child,
}

impl Stripe {
    async fn start(port: u16, webhook: String) -> Stripe {
        let path = format!(
            "{}/../../tests/e2e/fake-stripe.mjs",
            env!("CARGO_MANIFEST_DIR")
        );
        let child = Command::new("node")
            .arg(path)
            .env("FAKE_STRIPE_PORT", port.to_string())
            .env("FAKE_STRIPE_SECRET_KEY", STRIPE_KEY)
            .env("FAKE_STRIPE_WEBHOOK_SECRET", STRIPE_HOOK)
            .env("FAKE_STRIPE_WEBHOOK_URL", webhook)
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("node runs the fake");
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
                return Stripe {
                    base,
                    http,
                    _child: child,
                };
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the Stripe fake did not start");
    }

    async fn get(&self, path: &str) -> Value {
        let r = self.http.get(format!("{}{path}", self.base)).send().await;
        r.unwrap().json().await.unwrap()
    }

    async fn pay(&self, url: &str) {
        let r = self.http.post(url).send().await.unwrap();
        assert_eq!(r.status(), 303);
    }
}

async fn world(pool: PgPool, cap: u32) -> (TestApp, Stripe) {
    let (server_port, stripe_port) = (free_port(), free_port());
    let server = format!("http://127.0.0.1:{server_port}");
    let stripe = Stripe::start(
        stripe_port,
        format!("{server}/api/v1/integrations/stripe/webhook"),
    )
    .await;
    let mut config = Config::default();
    config.server.public_url = server;
    config.billing.stripe_secret_key = STRIPE_KEY.into();
    config.billing.stripe_webhook_secret = STRIPE_HOOK.into();
    config.billing.stripe_api_url = stripe.base.clone();
    config.billing.lifetime_cap = cap;
    let app = TestApp::with_config(pool, config);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", server_port))
        .await
        .unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (app, stripe)
}

fn admin_token(app: &TestApp, subject: &str) -> String {
    let mut claims = TestIssuer::claims(subject, "Operator");
    claims["urn:zitadel:iam:org:project:roles"] = json!({ "admin": { "org": "texink" } });
    claims["amr"] = json!(["pwd", "mfa", "otp"]);
    app.issuer.sign(&claims)
}

async fn entitlements(app: &TestApp, token: &str) -> Value {
    let (_, e) = app.get("/api/v1/me/entitlements", Some(token)).await;
    e
}

async fn buy(app: &TestApp, stripe: &Stripe, token: &str, body: Value) -> Value {
    let (status, started) = app
        .post("/api/v1/me/lifetime/checkout", Some(token), body.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{body}: {started}");
    stripe.pay(started["url"].as_str().unwrap()).await;
    let (_, mine) = app.get("/api/v1/me/lifetime", Some(token)).await;
    mine
}

async fn make_team(app: &TestApp, name: &str, admin: Uuid) -> Uuid {
    let team = Uuid::now_v7();
    sqlx::query("INSERT INTO workspaces (id, kind, name) VALUES ($1, 'team', $2)")
        .bind(team)
        .bind(name)
        .execute(app.db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO workspace_members (workspace_id, user_id, role) VALUES ($1, $2, 'admin')",
    )
    .bind(team)
    .bind(admin)
    .execute(app.db.pool())
    .await
    .unwrap();
    team
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn solo_purchase_refund_and_upgrade(pool: PgPool) {
    let (app, stripe) = world(pool, 600).await;

    // The offer is public.
    let (status, offer) = app.get("/api/v1/lifetime/offer", None).await;
    assert_eq!(status, StatusCode::OK, "{offer}");
    assert_eq!(offer["available"], true);
    assert_eq!(offer["remaining"], 600);
    assert_eq!(offer["refund_days"], 60);
    let prices: Vec<i64> = offer["tiers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["price_cents"].as_i64().unwrap())
        .collect();
    assert_eq!(prices, [6900, 13900, 24900]);
    assert_eq!(offer["tiers"][1]["seats"], 3);
    assert_eq!(offer["tiers"][2]["priority_support"], true);

    let ada = app.login("ada");
    // Duo and Team need a team.
    let (status, body) = app
        .post(
            "/api/v1/me/lifetime/checkout",
            Some(&ada),
            json!({"tier": "duo"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // Solo: one payment, then the plan applies.
    let mine = buy(&app, &stripe, &ada, json!({"tier": "solo"})).await;
    let sessions = stripe.get("/_test/sessions").await;
    assert_eq!(sessions[0]["mode"], "payment");
    assert_eq!(sessions[0]["amount_total"], 6900);
    assert_eq!(sessions[0]["metadata"]["texink_kind"], "lifetime");
    let license = &mine["licenses"][0];
    assert_eq!(license["status"], "active", "{mine}");
    assert_eq!(license["tier"], "solo");
    assert_eq!(license["can_refund"], true);
    assert_eq!(license["upgrades"], json!(["duo", "team"]));
    let e = entitlements(&app, &ada).await;
    assert_eq!(e["plan"], "lifetime_solo", "{e}");
    assert_eq!(e["source"]["kind"], "lifetime");
    assert_eq!(e["storage_bytes"], 5_i64 * 1024 * 1024 * 1024);
    assert_eq!(e["github_sync"], true);
    let (_, notes) = app.get("/api/v1/me/notifications", Some(&ada)).await;
    assert_eq!(notes["items"][0]["title"], "Welcome to Lifetime Solo");
    let (_, offer) = app.get("/api/v1/lifetime/offer", None).await;
    assert_eq!(offer["remaining"], 599);

    // A second Solo on the same account is refused: upgrade instead.
    let (status, _) = app
        .post(
            "/api/v1/me/lifetime/checkout",
            Some(&ada),
            json!({"tier": "solo"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Full refund within 60 days, back to Free.
    let id = license["id"].as_str().unwrap();
    let (status, after) = app
        .post(
            &format!("/api/v1/me/lifetime/{id}/refund"),
            Some(&ada),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["licenses"][0]["status"], "refunded");
    let refunds = stripe.get("/_test/refunds").await;
    assert_eq!(refunds[0]["amount"], 6900);
    assert_eq!(entitlements(&app, &ada).await["plan"], "free");

    // Someone else cannot refund Bo's licence.
    let bo = app.login("bo");
    let bo_id = user_id(&app, &bo).await;
    let mine = buy(&app, &stripe, &bo, json!({"tier": "solo"})).await;
    let solo = mine["licenses"][0]["id"].as_str().unwrap().to_owned();
    let (status, _) = app
        .post(
            &format!("/api/v1/me/lifetime/{solo}/refund"),
            Some(&ada),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Upgrading Solo to Duo for a team: only the difference is paid, the
    // Solo licence ends, and the team gets the plan.
    let lab = make_team(&app, "Lab", bo_id).await;
    let mine = buy(
        &app,
        &stripe,
        &bo,
        json!({"tier": "duo", "team_id": lab, "upgrade_from": solo}),
    )
    .await;
    let sessions = stripe.get("/_test/sessions").await;
    let last = sessions.as_array().unwrap().last().unwrap();
    assert_eq!(last["amount_total"], 13900 - 6900);
    let statuses: Vec<(&str, &str)> = mine["licenses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["tier"].as_str().unwrap(), l["status"].as_str().unwrap()))
        .collect();
    assert_eq!(
        statuses,
        [("duo", "active"), ("solo", "upgraded")],
        "{mine}"
    );
    assert_eq!(mine["licenses"][0]["total_paid_cents"], 13900);
    assert_eq!(entitlements(&app, &bo).await["plan"], "free");
    let team = texink_entitlements::resolve_for_workspace(&app.db, lab)
        .await
        .unwrap();
    assert_eq!(team.plan, "lifetime_duo");
    assert_eq!(team.seats, 3);
    // An upgrade does not count as a new sale.
    let (_, offer) = app.get("/api/v1/lifetime/offer", None).await;
    assert_eq!(offer["remaining"], 599);

    // Refunding the upgrade gives the Solo licence back.
    let duo = mine["licenses"][0]["id"].as_str().unwrap();
    let (status, after) = app
        .post(
            &format!("/api/v1/me/lifetime/{duo}/refund"),
            Some(&bo),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(entitlements(&app, &bo).await["plan"], "lifetime_solo");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn team_seats_stack_and_cap(pool: PgPool) {
    let (app, stripe) = world(pool, 2).await;
    let ada = app.login("ada");
    let ada_id = user_id(&app, &ada).await;
    let lab = make_team(&app, "Lab", ada_id).await;

    // Members can't buy for the team.
    let bo = app.login("bo");
    let (status, _) = app
        .post(
            "/api/v1/me/lifetime/checkout",
            Some(&bo),
            json!({"tier": "duo", "team_id": lab}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Solo is not for teams.
    let (status, _) = app
        .post(
            "/api/v1/me/lifetime/checkout",
            Some(&ada),
            json!({"tier": "solo", "team_id": lab}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    buy(&app, &stripe, &ada, json!({"tier": "duo", "team_id": lab})).await;
    buy(&app, &stripe, &ada, json!({"tier": "duo", "team_id": lab})).await;
    let e = texink_entitlements::resolve_for_workspace(&app.db, lab)
        .await
        .unwrap();
    assert_eq!(e.plan, "lifetime_duo");
    assert_eq!(e.seats, 6);
    assert_eq!(e.storage_bytes, 30 * 1024 * 1024 * 1024);

    // Sold out at the cap of 2.
    let (_, offer) = app.get("/api/v1/lifetime/offer", None).await;
    assert_eq!(offer["remaining"], 0);
    assert_eq!(offer["available"], false);
    let (status, body) = app
        .post(
            "/api/v1/me/lifetime/checkout",
            Some(&bo),
            json!({"tier": "solo"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Seats cap at 10: Team (10) on top of 6 is refused, even for an admin.
    let root = admin_token(&app, "root");
    let (status, body) = app
        .post(
            &format!("/api/v1/admin/workspaces/{lab}/lifetime"),
            Some(&root),
            json!({"tier": "team", "reason": "partner"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Seats are enforced on invitations: 6 seats, 1 member.
    for i in 0..5 {
        let (status, body) = app
            .post(
                &format!("/api/v1/teams/{lab}/invitations"),
                Some(&ada),
                json!({"email": format!("p{i}@example.com"), "role": "member"}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, body) = app
        .post(
            &format!("/api/v1/teams/{lab}/invitations"),
            Some(&ada),
            json!({"email": "p6@example.com", "role": "member"}),
        )
        .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["error"]["limit"], "seats", "{body}");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn admins_grant_and_revoke(pool: PgPool) {
    let (app, stripe) = world(pool, 600).await;
    let root = admin_token(&app, "root");
    let ada = app.login("ada");
    let ada_id = user_id(&app, &ada).await;
    let user = app.login("cy");
    assert_eq!(
        app.get("/api/v1/admin/lifetime", Some(&user)).await.0,
        StatusCode::FORBIDDEN
    );

    let (status, found) = app
        .get(
            &format!("/api/v1/admin/users/{ada_id}/lifetime"),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let personal = found["targets"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(found["targets"][0]["personal"], true);

    // A free Solo licence for Ada.
    let (status, e) = app
        .post(
            &format!("/api/v1/admin/workspaces/{personal}/lifetime"),
            Some(&root),
            json!({"tier": "solo", "user_id": ada_id, "reason": "launch partner"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    assert_eq!(e["plan"], "lifetime_solo");
    assert_eq!(entitlements(&app, &ada).await["plan"], "lifetime_solo");
    let (_, mine) = app.get("/api/v1/me/lifetime", Some(&ada)).await;
    assert_eq!(mine["licenses"][0]["source"], "admin");
    assert_eq!(mine["licenses"][0]["can_refund"], false);

    let (_, report) = app.get("/api/v1/admin/lifetime", Some(&root)).await;
    assert_eq!(report["granted"], 1, "{report}");
    assert_eq!(report["sold"], 0);
    let license = report["licenses"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(report["licenses"][0]["buyer_email"], "ada@example.com");

    // Revoked: back to Free, and the audit log says so.
    let (status, e) = app
        .post(
            &format!("/api/v1/admin/lifetime/{license}/revoke"),
            Some(&root),
            json!({"reason": "test over"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["plan"], "free");
    let (_, audit) = app.get("/api/v1/admin/audit", Some(&root)).await;
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"lifetime.grant"), "{actions:?}");
    assert!(actions.contains(&"lifetime.revoke"));

    // A bought licence revoked with a partial (prorated) refund.
    let bo = app.login("bo");
    let mine = buy(&app, &stripe, &bo, json!({"tier": "solo"})).await;
    let id = mine["licenses"][0]["id"].as_str().unwrap();
    let (status, body) = app
        .post(
            &format!("/api/v1/admin/lifetime/{id}/revoke"),
            Some(&root),
            json!({"reason": "abuse", "refund_cents": 99_999}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/lifetime/{id}/revoke"),
            Some(&root),
            json!({"reason": "abuse", "refund_cents": 3450}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let refunds = stripe.get("/_test/refunds").await;
    assert_eq!(refunds[0]["amount"], 3450);
    let (_, report) = app.get("/api/v1/admin/lifetime", Some(&root)).await;
    assert_eq!(report["refunded_cents"], 3450, "{report}");
    assert_eq!(entitlements(&app, &bo).await["plan"], "free");
}
