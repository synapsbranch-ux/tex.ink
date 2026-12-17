#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The finance back office against the Stripe fake: webhooks fill the local
//! copy (subscriptions, invoices, payments) and the MRR movements; the
//! console's figures follow; an operator refunds, changes plans and seats,
//! cancels, resumes, gives free days, applies a coupon and retries a failed
//! invoice; the import rebuilds history after a fresh start; the sync
//! replays events the webhook missed; the customer's timeline tells it all.

mod common;

use std::process::Stdio;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use texink_config::Config;
use tokio::process::{Child, Command};

const STRIPE_KEY: &str = "sk_test_finance";
const STRIPE_HOOK: &str = "whsec_finance";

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

    async fn post(&self, path: &str, body: Value) -> Value {
        let r = self
            .http
            .post(format!("{}{path}", self.base))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success(), "{path}");
        r.json().await.unwrap()
    }

    async fn act(&self, subscription: &str, action: &str) {
        self.post(
            &format!("/_test/subscriptions/{subscription}/{action}"),
            json!({}),
        )
        .await;
    }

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

fn admin_token(app: &TestApp) -> String {
    let mut claims = TestIssuer::claims("ops-finance", "Operator");
    claims["urn:zitadel:iam:org:project:roles"] = json!({ "admin": { "org": "texink" } });
    claims["amr"] = json!(["pwd", "mfa", "otp"]);
    app.issuer.sign(&claims)
}

async fn workspace_of(app: &TestApp, token: &str) -> String {
    let (_, me) = app.get("/api/v1/me", Some(token)).await;
    let id = me["id"].as_str().unwrap().to_owned();
    let root = admin_token(app);
    let (_, user) = app
        .get(&format!("/api/v1/admin/users/{id}"), Some(&root))
        .await;
    user["workspace_id"].as_str().unwrap().to_owned()
}

async fn subscribe(
    app: &TestApp,
    stripe: &Stripe,
    token: &str,
    plan: &str,
    period: &str,
) -> String {
    let (status, started) = app
        .post(
            "/api/v1/me/billing/checkout",
            Some(token),
            json!({"plan": plan, "period": period}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    stripe.pay(started["url"].as_str().unwrap()).await;
    let subs = stripe.get("/_test/subscriptions").await;
    subs.as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|s| s["metadata"]["texink_plan"] == plan)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn finance(app: &TestApp, root: &str) -> Value {
    let (status, f) = app.get("/api/v1/admin/finance", Some(root)).await;
    assert_eq!(status, StatusCode::OK, "{f}");
    f
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn revenue_follows_stripe_and_operators_act(pool: PgPool) {
    let (app, stripe) = world(pool).await;
    let root = admin_token(&app);
    let ada = app.login("ada");
    let alan = app.login("alan");

    // Only admins see the money.
    let (status, _) = app.get("/api/v1/admin/finance", Some(&ada)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Ada pays Pro monthly (12), Alan Max yearly (max_annual * 12).
    let ada_sub = subscribe(&app, &stripe, &ada, "pro", "monthly").await;
    let alan_sub = subscribe(&app, &stripe, &alan, "max", "annual").await;
    let (_, plans) = app.get("/api/v1/plans", None).await;
    let price = |plan: &str, key: &str| {
        plans
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["plan"] == plan)
            .unwrap()[key]
            .as_i64()
            .unwrap()
    };
    let pro = price("pro", "price_monthly_cents");
    let max_year = price("max", "price_annual_monthly_cents") * 12;

    let f = finance(&app, &root).await;
    assert_eq!(f["configured"], true);
    assert_eq!(f["test_mode"], true);
    assert_eq!(f["mrr"], pro + max_year / 12, "{f}");
    assert_eq!(f["arr"], (pro + max_year / 12) * 12);
    assert_eq!(f["paying_customers"], 2);
    assert_eq!(f["retention_30d"]["new"], pro + max_year / 12);
    let month = f["months"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(month["customers"], 2);
    let cash = f["cash"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(cash["gross"], pro + max_year, "{cash}");
    assert_eq!(cash["payments"], 2);
    let by_plan = f["by_plan"].as_array().unwrap();
    assert_eq!(by_plan.len(), 2);

    // The finance sync brings in Stripe's fees.
    let (status, report) = app
        .post("/api/v1/admin/finance/sync", Some(&root), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["backfilled"], true);
    assert_eq!(report["fees"], 2);
    let f = finance(&app, &root).await;
    let cash = f["cash"].as_array().unwrap().last().unwrap().clone();
    assert!(cash["fees"].as_i64().unwrap() > 0, "{cash}");
    assert_eq!(f["mrr"], pro + max_year / 12, "the import keeps MRR");

    // Ada's money as the console shows it.
    let ws = workspace_of(&app, &ada).await;
    let (status, b) = app
        .get(
            &format!("/api/v1/admin/workspaces/{ws}/billing"),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["mrr"], pro);
    assert_eq!(b["lifetime_paid"], pro);
    assert!(
        b["stripe_url"]
            .as_str()
            .unwrap()
            .starts_with("https://dashboard.stripe.com/test/customers/cus_")
    );
    assert_eq!(b["subscriptions"][0]["id"], ada_sub.as_str());
    assert_eq!(b["invoices"][0]["status"], "paid");
    let charge = b["charges"][0]["id"].as_str().unwrap().to_owned();

    // A partial refund, then the rest; never more than was paid.
    let (status, body) = app
        .post(
            &format!("/api/v1/admin/charges/{charge}/refund"),
            Some(&root),
            json!({"amount": 500, "reason": "Compile outage on Monday"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["amount_refunded"], 500);
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/charges/{charge}/refund"),
            Some(&root),
            json!({"amount": pro, "reason": "too much"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/charges/{charge}/refund"),
            Some(&root),
            json!({"reason": ""}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a reason is needed");
    let (_, refunds) = app.get("/api/v1/admin/finance/refunds", Some(&root)).await;
    assert_eq!(refunds["total"], 1);
    assert_eq!(refunds["items"][0]["amount"], 500);

    // Seats and plan changes reach Stripe and TexInk at once.
    let act = |body: Value| {
        let app = &app;
        let root = &root;
        let id = ada_sub.clone();
        async move {
            app.post(
                &format!("/api/v1/admin/subscriptions/{id}/actions"),
                Some(root),
                body,
            )
            .await
        }
    };
    let (status, s) = act(json!({"action": "change_plan", "plan": "max", "period": "monthly", "reason": "Upgrade by phone"})).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["plan"], "max");
    let max = price("max", "price_monthly_cents");
    assert_eq!(s["mrr"], max);
    let (_, e) = app.get("/api/v1/me/entitlements", Some(&ada)).await;
    assert_eq!(e["plan"], "max", "entitlements follow at once");

    // A coupon lowers MRR: TEST20 is 20 % off in the fake.
    let (status, s) =
        act(json!({"action": "apply_coupon", "coupon": "TEST20", "reason": "Student discount"}))
            .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["mrr"], max * 80 / 100);

    // Free days push the next charge out.
    let (status, s) =
        act(json!({"action": "extend_trial", "days": 14, "reason": "Sorry for the outage"})).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert!(s["trial_end"].is_string());

    // Cancelling at period end, then keeping the plan.
    let (_, s) =
        act(json!({"action": "cancel", "at_period_end": true, "reason": "Asked by email"})).await;
    assert_eq!(s["cancel_at_period_end"], true);
    let (_, ending) = app
        .get(
            "/api/v1/admin/finance/subscriptions?status=ending",
            Some(&root),
        )
        .await;
    assert_eq!(ending["total"], 1);
    let (_, s) = act(json!({"action": "resume", "reason": "Changed their mind"})).await;
    assert_eq!(s["cancel_at_period_end"], false);
    let (status, _) = act(json!({"action": "set_seats", "seats": 0, "reason": "x"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A failed payment shows as at risk; the operator retries and it is
    // recovered.
    stripe.act(&alan_sub, "fail").await;
    let (_, failed) = app
        .get("/api/v1/admin/finance/invoices?failed=true", Some(&root))
        .await;
    assert_eq!(failed["total"], 1, "{failed}");
    let invoice = failed["items"][0]["id"].as_str().unwrap().to_owned();
    let f = finance(&app, &root).await;
    assert_eq!(f["dunning_30d"]["at_risk"], max_year);
    let (status, inv) = app
        .post(
            &format!("/api/v1/admin/invoices/{invoice}/retry"),
            Some(&root),
            json!({"reason": "Card updated"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{inv}");
    assert_eq!(inv["status"], "paid");
    let f = finance(&app, &root).await;
    assert_eq!(f["dunning_30d"]["at_risk"], 0);
    assert_eq!(f["dunning_30d"]["recovered"], max_year);

    // A dispute is counted until answered.
    let (_, alan_charges) = app
        .get(
            "/api/v1/admin/finance/charges?status=succeeded",
            Some(&root),
        )
        .await;
    let any = alan_charges["items"][0]["id"].as_str().unwrap().to_owned();
    stripe
        .post(&format!("/_test/charges/{any}/dispute"), json!({}))
        .await;
    assert_eq!(finance(&app, &root).await["disputes_open"], 1);

    // Ending Alan's plan now is churn.
    let (status, s) = app
        .post(
            &format!("/api/v1/admin/subscriptions/{alan_sub}/actions"),
            Some(&root),
            json!({"action": "cancel", "at_period_end": false, "reason": "Fraud"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["status"], "canceled");
    let f = finance(&app, &root).await;
    assert_eq!(f["paying_customers"], 1);
    assert_eq!(f["retention_30d"]["churn"], -(max_year / 12));
    let (_, e) = app.get("/api/v1/me/entitlements", Some(&alan)).await;
    assert_eq!(e["plan"], "free");

    // Every action is in the audit log, and the timeline tells the story.
    let (_, audit) = app
        .get(
            "/api/v1/admin/audit?action=subscription.change_plan",
            Some(&root),
        )
        .await;
    assert_eq!(audit["total"], 1, "{audit}");
    let (status, timeline) = app
        .get(
            &format!("/api/v1/admin/workspaces/{ws}/timeline"),
            Some(&root),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{timeline}");
    let titles: Vec<&str> = timeline
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    for wanted in [
        "Signed up",
        "Started paying",
        "Upgraded",
        "Refunded",
        "Invoice paid",
    ] {
        assert!(titles.contains(&wanted), "{wanted} in {titles:?}");
    }

    // CSV for accounting.
    let (status, _) = app
        .call(
            Method::GET,
            "/api/v1/admin/finance/export.csv?kind=charges",
            Some(&root),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn import_rebuilds_history_and_sync_replays_missed_events(pool: PgPool) {
    let (app, stripe) = world(pool).await;
    let root = admin_token(&app);
    let day = 86_400;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();

    // History from before TexInk kept a copy: webhooks were off.
    stripe.post("/_test/webhooks/off", json!({})).await;
    let old = stripe
        .post(
            "/_test/subscribe",
            json!({"email": "old@example.com", "name": "Pro", "amount": 1200, "at": now - 120 * day}),
        )
        .await;
    let gone = stripe
        .post(
            "/_test/subscribe",
            json!({"email": "gone@example.com", "name": "Max", "amount": 2400, "at": now - 100 * day}),
        )
        .await;
    let gone_id = gone["id"].as_str().unwrap();
    stripe
        .post(
            &format!("/_test/subscriptions/{gone_id}/end?at={}", now - 40 * day),
            json!({}),
        )
        .await;
    // A trial that never paid adds nothing.
    stripe
        .post(
            "/_test/subscribe",
            json!({"email": "trial@example.com", "name": "Pro", "amount": 1200, "trialDays": 14}),
        )
        .await;

    let (status, report) = app
        .post("/api/v1/admin/finance/sync", Some(&root), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["backfilled"], true);
    let f = finance(&app, &root).await;
    assert_eq!(f["mrr"], 1200, "{f}");
    assert_eq!(f["paying_customers"], 1);
    let months = f["months"].as_array().unwrap();
    let peak = months.iter().map(|m| m["mrr"].as_i64().unwrap()).max();
    assert_eq!(peak, Some(3600), "both paid for a while: {months:?}");
    assert_eq!(f["retention_90d"]["churned_customers"], 1);
    assert!(f["ltv"].as_i64().unwrap() > 0);

    // Missed webhooks are replayed by the next pass.
    let old_id = old["id"].as_str().unwrap();
    stripe.act(old_id, "cancel").await;
    stripe.act(old_id, "end").await;
    let f = finance(&app, &root).await;
    assert_eq!(f["mrr"], 1200, "nothing arrived yet");
    let (_, report) = app
        .post("/api/v1/admin/finance/sync", Some(&root), json!({}))
        .await;
    assert_eq!(report["backfilled"], false);
    assert!(report["events"].as_i64().unwrap() >= 2, "{report}");
    let f = finance(&app, &root).await;
    assert_eq!(f["mrr"], 0);
    assert_eq!(f["paying_customers"], 0);

    // A second import changes nothing.
    app.post(
        "/api/v1/admin/finance/sync",
        Some(&root),
        json!({"full": true}),
    )
    .await;
    let again = finance(&app, &root).await;
    assert_eq!(again["months"], f["months"]);
}
