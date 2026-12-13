#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Paid plans against the Stripe fake: Checkout creates a subscription that
//! sets the plan, the Customer Portal opens, a failed payment starts a
//! grace period (with a notice) that a later payment ends, cancelling keeps
//! the plan until the period ends, ending it falls back to Free, and team
//! seats follow membership.

mod common;

use std::process::Stdio;
use std::time::Duration;

use axum::http::StatusCode;
use common::TestApp;
use common::collab_client::user_id;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use tokio::process::{Child, Command};

const STRIPE_KEY: &str = "sk_test_billing";
const STRIPE_HOOK: &str = "whsec_billing";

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

    async fn act(&self, subscription: &str, action: &str) {
        let r = self
            .http
            .post(format!(
                "{}/_test/subscriptions/{subscription}/{action}",
                self.base
            ))
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
    }

    /// Pays a Checkout session through its hosted page.
    async fn pay(&self, url: &str) {
        let r = self.http.post(url).send().await.unwrap();
        assert_eq!(r.status(), 303);
    }
}

async fn world(pool: PgPool) -> (TestApp, Stripe) {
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
    let app = TestApp::with_config(pool, config);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", server_port))
        .await
        .unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (app, stripe)
}

async fn plan(app: &TestApp, token: &str) -> String {
    let (_, e) = app.get("/api/v1/me/entitlements", Some(token)).await;
    e["plan"].as_str().unwrap().to_owned()
}

async fn billing(app: &TestApp, token: &str) -> Value {
    let (status, b) = app.get("/api/v1/me/billing", Some(token)).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    b
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn subscriptions_follow_stripe(pool: PgPool) {
    let (app, stripe) = world(pool).await;
    let ada = app.login("ada");

    let b = billing(&app, &ada).await;
    assert_eq!(b["available"], true);
    assert_eq!(b["subscription"], Value::Null);
    assert_eq!(b["can_manage"], false);
    let (status, _) = app
        .post("/api/v1/me/billing/portal", Some(&ada), json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Only paid, personal plans, monthly or annual.
    for bad in [
        json!({"plan": "free", "period": "monthly"}),
        json!({"plan": "team", "period": "monthly"}),
        json!({"plan": "pro", "period": "weekly"}),
        json!({"plan": "gold", "period": "monthly"}),
    ] {
        let (status, body) = app
            .post("/api/v1/me/billing/checkout", Some(&ada), bad.clone())
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }

    // Checkout for Pro, billed yearly.
    let (status, started) = app
        .post(
            "/api/v1/me/billing/checkout",
            Some(&ada),
            json!({"plan": "pro", "period": "annual"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let sessions = stripe.get("/_test/sessions").await;
    let session = &sessions[0];
    assert_eq!(session["mode"], "subscription");
    assert_eq!(session["amount_total"], 2400 * 12);
    assert_eq!(session["interval"], "year");
    assert_eq!(session["subscription_metadata"]["texink_plan"], "pro");
    assert_eq!(plan(&app, &ada).await, "free");
    stripe.pay(started["url"].as_str().unwrap()).await;

    assert_eq!(plan(&app, &ada).await, "pro");
    let b = billing(&app, &ada).await;
    assert_eq!(b["subscription"]["plan"], "pro", "{b}");
    assert_eq!(b["subscription"]["period"], "annual");
    assert_eq!(b["subscription"]["status"], "active");
    assert_eq!(b["can_manage"], true);
    let (_, notes) = app.get("/api/v1/me/notifications", Some(&ada)).await;
    assert_eq!(notes["items"][0]["title"], "Welcome to Pro", "{notes}");

    // One plan at a time; changes go through the portal.
    let (status, _) = app
        .post(
            "/api/v1/me/billing/checkout",
            Some(&ada),
            json!({"plan": "max", "period": "monthly"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, portal) = app
        .post("/api/v1/me/billing/portal", Some(&ada), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{portal}");
    assert!(portal["url"].as_str().unwrap().contains("/portal/"));

    // A failed payment: past due with a grace period, the plan holds, and
    // Ada hears about it.
    let subs = stripe.get("/_test/subscriptions").await;
    let sub = subs[0]["id"].as_str().unwrap().to_owned();
    stripe.act(&sub, "fail").await;
    let b = billing(&app, &ada).await;
    assert_eq!(b["subscription"]["status"], "past_due");
    let grace = b["subscription"]["grace_until"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!grace.is_empty());
    assert_eq!(plan(&app, &ada).await, "pro");
    let (_, notes) = app.get("/api/v1/me/notifications", Some(&ada)).await;
    assert_eq!(
        notes["items"][0]["title"], "A payment for your plan failed",
        "{notes}"
    );
    // A second failure keeps the first deadline.
    stripe.act(&sub, "fail").await;
    assert_eq!(
        billing(&app, &ada).await["subscription"]["grace_until"],
        grace.as_str()
    );

    // Paying ends the grace period.
    stripe.act(&sub, "pay").await;
    let b = billing(&app, &ada).await;
    assert_eq!(b["subscription"]["status"], "active");
    assert_eq!(b["subscription"]["grace_until"], Value::Null);

    // Cancelling keeps the plan until the period ends; ending it drops to
    // Free.
    stripe.act(&sub, "cancel").await;
    let b = billing(&app, &ada).await;
    assert_eq!(b["subscription"]["cancel_at_period_end"], true);
    assert_eq!(plan(&app, &ada).await, "pro");
    stripe.act(&sub, "end").await;
    assert_eq!(plan(&app, &ada).await, "free");
    assert_eq!(
        billing(&app, &ada).await["subscription"]["status"],
        "canceled"
    );
    let (_, notes) = app.get("/api/v1/me/notifications", Some(&ada)).await;
    assert_eq!(notes["items"][0]["title"], "Your Pro plan has ended");

    // After it ended, a new plan can be bought.
    let (status, _) = app
        .post(
            "/api/v1/me/billing/checkout",
            Some(&ada),
            json!({"plan": "max", "period": "monthly"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Webhooks must be signed.
    let forged = stripe
        .http
        .post(format!(
            "{}/api/v1/integrations/stripe/webhook",
            app.state.config().server.public_url
        ))
        .header("stripe-signature", "t=1,v1=00")
        .body(r#"{"id":"evt_x","type":"customer.subscription.deleted","data":{"object":{}}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(forged.status(), 400);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn team_seats_follow_members(pool: PgPool) {
    let (app, stripe) = world(pool).await;
    let ada = app.login("ada");
    let ada_id = user_id(&app, &ada).await;
    let mut members = vec![ada_id];
    for name in ["bo", "cy"] {
        let token = app.login(name);
        members.push(user_id(&app, &token).await);
    }
    let team = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO workspaces (id, kind, name) VALUES ($1, 'team', 'Lab')")
        .bind(team)
        .execute(app.db.pool())
        .await
        .unwrap();
    for (i, user) in members.iter().enumerate() {
        sqlx::query("INSERT INTO workspace_members (workspace_id, user_id, role) VALUES ($1, $2, $3::workspace_role)")
            .bind(team)
            .bind(user)
            .bind(if i == 0 { "admin" } else { "member" })
            .execute(app.db.pool())
            .await
            .unwrap();
    }

    // A team subscription for one seat (as S2's team checkout will make).
    let form = [
        ("mode", "subscription".to_owned()),
        ("success_url", "http://x/ok".into()),
        ("cancel_url", "http://x/no".into()),
        ("line_items[0][quantity]", "1".into()),
        ("line_items[0][price_data][unit_amount]", "8000".into()),
        ("line_items[0][price_data][currency]", "usd".into()),
        (
            "line_items[0][price_data][recurring][interval]",
            "month".into(),
        ),
        (
            "subscription_data[metadata][texink_kind]",
            "subscription".into(),
        ),
        (
            "subscription_data[metadata][texink_workspace]",
            team.to_string(),
        ),
        ("subscription_data[metadata][texink_plan]", "team".into()),
    ];
    let session: Value = stripe
        .http
        .post(format!("{}/v1/checkout/sessions", stripe.base))
        .basic_auth(STRIPE_KEY, Some(""))
        .form(&form)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    stripe.pay(session["url"].as_str().unwrap()).await;
    let subs = app.db.billing().subscriptions_for(team).await.unwrap();
    assert_eq!(subs[0].seats, 1);
    // The change is in the team's audit trail, made by billing.
    let trail = app.db.teams().audit(team, 50).await.unwrap();
    let change = trail
        .iter()
        .find(|r| r.action == "subscription_changed")
        .expect("subscription change recorded");
    assert_eq!(change.actor, None);
    assert_eq!(change.detail.as_deref(), Some("team, active, 1 seat"));

    // The admin hears about it; the seat job brings Stripe to 3 seats.
    let (_, notes) = app.get("/api/v1/me/notifications", Some(&ada)).await;
    assert_eq!(notes["items"][0]["title"], "Welcome to Team", "{notes}");
    let ctx = texink_server::api_context(&app.state);
    assert_eq!(texink_api::billing::sync_seats(&ctx).await.unwrap(), 1);
    let subs = app.db.billing().subscriptions_for(team).await.unwrap();
    assert_eq!(subs[0].seats, 3);
    let fake = stripe.get("/_test/subscriptions").await;
    assert_eq!(fake[0]["items"]["data"][0]["quantity"], 3);
    // Nothing left to change.
    assert_eq!(texink_api::billing::sync_seats(&ctx).await.unwrap(), 0);
}
