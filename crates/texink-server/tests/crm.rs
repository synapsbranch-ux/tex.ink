#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Customer relations: email consent (in the account and from a link in an
//! email, with one-click unsubscribe), segments and a campaign that only
//! reaches people who agreed to product news, the automatic lifecycle
//! emails, the health score, the NPS question, and cancelling with a
//! reason and an offer to stay (against the Stripe fake).

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use axum::http::StatusCode;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use texink_config::Config;
use tokio::process::{Child, Command};

const STRIPE_KEY: &str = "sk_test_crm";
const STRIPE_HOOK: &str = "whsec_crm";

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

fn mail_dir() -> PathBuf {
    std::env::temp_dir().join(format!("texink-crm-mail-{}", uuid::Uuid::now_v7()))
}

/// Every email sent to `to`, decoded enough to search.
fn emails_to(dir: &Path, to: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .map(|t| {
            t.replace("=\r\n", "")
                .replace("=\n", "")
                .replace("=3D", "=")
        })
        .filter(|t| t.contains(&format!("To: {to}")))
        .collect()
}

async fn world(pool: PgPool, mail: &Path, stripe: bool) -> (TestApp, Option<Stripe>) {
    let (server_port, stripe_port) = (free_port(), free_port());
    let server = format!("http://127.0.0.1:{server_port}");
    let mut config = Config::default();
    config.server.public_url = server.clone();
    config.mail.file_dir = mail.to_path_buf();
    config.crm.retention_coupon = "SAVE30".into();
    config.crm.retention_offer = "30% off your next 3 months".into();
    let fake = if stripe {
        let fake = Stripe::start(
            stripe_port,
            format!("{server}/api/v1/integrations/stripe/webhook"),
        )
        .await;
        config.billing.stripe_secret_key = STRIPE_KEY.into();
        config.billing.stripe_webhook_secret = STRIPE_HOOK.into();
        config.billing.stripe_api_url = fake.base.clone();
        Some(fake)
    } else {
        None
    };
    let app = TestApp::with_config(pool, config);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", server_port))
        .await
        .unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (app, fake)
}

fn admin_token(app: &TestApp) -> String {
    let mut claims = TestIssuer::claims("ops-crm", "Operator");
    claims["urn:zitadel:iam:org:project:roles"] = json!({ "admin": { "org": "texink" } });
    claims["amr"] = json!(["pwd", "mfa", "otp"]);
    app.issuer.sign(&claims)
}

async fn user_id(app: &TestApp, token: &str) -> uuid::Uuid {
    let (_, me) = app.get("/api/v1/me", Some(token)).await;
    me["id"].as_str().unwrap().parse().unwrap()
}

async fn backdate(app: &TestApp, user: uuid::Uuid, days: i32) {
    sqlx::query("UPDATE users SET created_at = now() - make_interval(days => $2) WHERE id = $1")
        .bind(user)
        .bind(days)
        .execute(app.db.pool())
        .await
        .unwrap();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn segments_and_campaigns_reach_only_people_who_agreed(pool: PgPool) {
    let mail = mail_dir();
    let (app, _) = world(pool, &mail, false).await;
    let ada = app.issuer.token_for("ada", "Ada Lovelace");
    let bob = app.login("bob");
    let ops = admin_token(&app);
    let ada_id = user_id(&app, &ada).await;
    user_id(&app, &bob).await;
    user_id(&app, &ops).await;

    // Nobody gets product news by default; Ada says yes in her account.
    let (_, prefs) = app.get("/api/v1/me/email-preferences", Some(&ada)).await;
    assert_eq!(
        prefs,
        json!({ "product_news": false, "tips": true, "product_news_at": null })
    );
    let (status, prefs) = app
        .put(
            "/api/v1/me/email-preferences",
            Some(&ada),
            json!({ "product_news": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{prefs}");
    assert_eq!(prefs["product_news"], true);
    assert!(prefs["product_news_at"].is_string());

    // Segments are for operators only.
    let (status, _) = app
        .post("/api/v1/admin/segments/preview", Some(&ada), json!({}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, everyone) = app
        .post("/api/v1/admin/segments/preview", Some(&ops), json!({}))
        .await;
    assert_eq!(everyone["members"]["total"], 3, "{everyone}");
    assert_eq!(everyone["reachable"], 1);
    assert_eq!(everyone["members"]["items"][0]["plan"], "free");
    let (_, bobs) = app
        .post(
            "/api/v1/admin/segments/preview",
            Some(&ops),
            json!({ "filter": { "q": "bob", "paying": false } }),
        )
        .await;
    assert_eq!(bobs["members"]["total"], 1);
    let (_, recent) = app
        .post(
            "/api/v1/admin/segments/preview",
            Some(&ops),
            json!({ "filter": { "joined_more_than_days": 30 } }),
        )
        .await;
    assert_eq!(recent["members"]["total"], 0);
    let (status, _) = app
        .post(
            "/api/v1/admin/segments/preview",
            Some(&ops),
            json!({ "filter": { "health": ["sick"] } }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            "/api/v1/admin/segments/preview",
            Some(&ops),
            json!({ "filter": { "nope": 1 } }),
        )
        .await;
    assert!(status.is_client_error());

    // A saved segment and a campaign to it.
    let (status, segment) = app
        .post(
            "/api/v1/admin/segments",
            Some(&ops),
            json!({ "name": "Free users", "filter": { "plans": ["free"] } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{segment}");
    assert_eq!(segment["members"], 3);
    assert_eq!(segment["reachable"], 1);
    let (_, list) = app.get("/api/v1/admin/segments", Some(&ops)).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    let (status, campaign) = app
        .post(
            "/api/v1/admin/campaigns",
            Some(&ops),
            json!({
                "name": "December news",
                "subject": "New in TexInk, {name}",
                "body": "Hi {name},\n\nThe assistant now fixes compile errors for you.",
                "button": "Try it",
                "path": "/projects",
                "segment_id": segment["id"],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{campaign}");
    let id = campaign["id"].as_str().unwrap().to_owned();
    let (_, detail) = app
        .get(&format!("/api/v1/admin/campaigns/{id}"), Some(&ops))
        .await;
    assert_eq!(detail["matching"], 3);
    assert_eq!(detail["reachable"], 1);

    // A test goes to the operator only.
    let (status, _) = app
        .post(
            &format!("/api/v1/admin/campaigns/{id}/test"),
            Some(&ops),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let test = emails_to(&mail, "ops-crm@example.com");
    assert!(
        test[0].contains("[Test] New in TexInk, Operator"),
        "{}",
        test[0]
    );

    // Sending needs the count the operator saw.
    let send = format!("/api/v1/admin/campaigns/{id}/send");
    let (status, _) = app
        .post(&send, Some(&ops), json!({ "expected_recipients": 3 }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, sent) = app
        .post(&send, Some(&ops), json!({ "expected_recipients": 1 }))
        .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert_eq!(sent["status"], "sent");
    assert_eq!(sent["recipients"], 1);
    assert_eq!(sent["sent"], 1);
    let (status, _) = app
        .post(&send, Some(&ops), json!({ "expected_recipients": 1 }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let to_ada = emails_to(&mail, "ada@example.com");
    assert_eq!(to_ada.len(), 1);
    assert!(to_ada[0].contains("Subject: New in TexInk, Ada"));
    assert!(to_ada[0].contains("List-Unsubscribe: <"));
    assert!(to_ada[0].contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click"));
    assert!(to_ada[0].contains("agreed to TexInk product news"));
    assert!(emails_to(&mail, "bob@example.com").is_empty());
    // Sent campaigns can not change any more.
    let (status, _) = app
        .delete(&format!("/api/v1/admin/campaigns/{id}"), Some(&ops))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The link in the email: choices without signing in, and one click
    // to leave.
    let token = app
        .db
        .crm()
        .preferences(ada_id)
        .await
        .unwrap()
        .unsubscribe_token;
    assert!(to_ada[0].contains(&format!("/email/preferences/{token}")));
    let (_, link) = app
        .get(&format!("/api/v1/email/preferences/{token}"), None)
        .await;
    assert_eq!(
        link,
        json!({ "email": "a…@example.com", "product_news": true, "tips": true })
    );
    let (status, _) = app
        .post(
            &format!("/api/v1/email/unsubscribe/{token}"),
            None,
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, link) = app
        .put(
            &format!("/api/v1/email/preferences/{token}"),
            None,
            json!({ "tips": false }),
        )
        .await;
    assert_eq!(link["product_news"], false);
    assert_eq!(link["tips"], false);
    let (status, _) = app
        .get(
            &format!("/api/v1/email/preferences/{}", "0".repeat(64)),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app.get("/api/v1/email/preferences/short", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Nobody is reachable now.
    let (_, detail) = app
        .get(
            &format!("/api/v1/admin/segments/{}", segment["id"].as_str().unwrap()),
            Some(&ops),
        )
        .await;
    assert_eq!(detail["reachable"], 0);

    // The audit log keeps the send.
    let (_, audit) = app
        .get("/api/v1/admin/audit?action=campaign.send", Some(&ops))
        .await;
    assert_eq!(audit["total"], 1, "{audit}");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn lifecycle_health_nps_and_cancelling(pool: PgPool) {
    let mail = mail_dir();
    let (app, stripe) = world(pool, &mail, true).await;
    let stripe = stripe.unwrap();
    let ada = app.issuer.token_for("ada", "Ada Lovelace");
    let bob = app.login("bob");
    let ops = admin_token(&app);
    let ada_id = user_id(&app, &ada).await;
    let bob_id = user_id(&app, &bob).await;
    let ctx = texink_server::api_context(&app.state);

    // Welcome emails wait a few minutes after sign-up.
    assert_eq!(texink_api::crm::run_lifecycle(&ctx).await.unwrap(), 0);
    backdate(&app, ada_id, 0).await;
    sqlx::query("UPDATE users SET created_at = now() - interval '1 hour' WHERE id = $1")
        .bind(ada_id)
        .execute(app.db.pool())
        .await
        .unwrap();
    backdate(&app, bob_id, 3).await;
    // Ada is welcomed; Bob, three days in with nothing compiled, gets the
    // getting-started tips. Once each.
    assert_eq!(texink_api::crm::run_lifecycle(&ctx).await.unwrap(), 2);
    assert_eq!(texink_api::crm::run_lifecycle(&ctx).await.unwrap(), 0);
    let welcome = emails_to(&mail, "ada@example.com");
    assert!(welcome[0].contains("Subject: Welcome to TexInk"));
    assert!(welcome[0].contains("Hi Ada,"));
    assert!(!welcome[0].contains("List-Unsubscribe"));
    assert!(emails_to(&mail, "bob@example.com")[0].contains("Your first PDF"));

    // Operators edit and switch the emails.
    let (_, lifecycle) = app.get("/api/v1/admin/lifecycle", Some(&ops)).await;
    assert_eq!(lifecycle["running"], true);
    let templates = lifecycle["templates"].as_array().unwrap();
    assert_eq!(templates.len(), 6);
    assert_eq!(templates[0]["kind"], "welcome");
    assert_eq!(templates[0]["sent_30d"], 1);
    let (status, changed) = app
        .patch(
            "/api/v1/admin/lifecycle/getting_started",
            Some(&ops),
            json!({ "enabled": false, "subject": "Need a hand, {name}?" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["enabled"], false);
    let (status, _) = app
        .patch(
            "/api/v1/admin/lifecycle/welcome",
            Some(&ops),
            json!({ "path": "javascript:alert(1)" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .patch("/api/v1/admin/lifecycle/nope", Some(&ops), json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Ada pays, then wants to leave.
    let (status, started) = app
        .post(
            "/api/v1/me/billing/checkout",
            Some(&ada),
            json!({ "plan": "pro", "period": "monthly" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    stripe.pay(started["url"].as_str().unwrap()).await;
    let (_, options) = app.get("/api/v1/me/billing/retention", Some(&ada)).await;
    assert_eq!(options["can_cancel"], true, "{options}");
    assert_eq!(options["discount"], "30% off your next 3 months");
    assert_eq!(options["pause_months"], 2);
    let (_, bobs) = app.get("/api/v1/me/billing/retention", Some(&bob)).await;
    assert_eq!(bobs["can_cancel"], false);

    // Too expensive: the discount is offered, a pause is not.
    let (status, _) = app
        .post(
            "/api/v1/me/billing/cancel",
            Some(&ada),
            json!({ "reason": "too_expensive", "choice": "pause" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, billing) = app
        .post(
            "/api/v1/me/billing/cancel",
            Some(&ada),
            json!({ "reason": "too_expensive", "choice": "discount" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{billing}");
    assert_eq!(billing["subscription"]["cancel_at_period_end"], false);
    let subs = stripe.get("/_test/subscriptions").await;
    assert_eq!(subs[0]["discounts"][0]["coupon"]["id"], "SAVE30");

    // Then she cancels for good, and changes her mind.
    let (status, billing) = app
        .post(
            "/api/v1/me/billing/cancel",
            Some(&ada),
            json!({ "reason": "switched", "detail": "Moved to a desktop editor", "choice": "cancel" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{billing}");
    assert_eq!(billing["subscription"]["cancel_at_period_end"], true);
    let subs = stripe.get("/_test/subscriptions").await;
    assert_eq!(
        subs[0]["cancellation_details"]["feedback"],
        "switched_service"
    );
    assert_eq!(
        subs[0]["cancellation_details"]["comment"],
        "Moved to a desktop editor"
    );
    let (status, billing) = app
        .post("/api/v1/me/billing/resume", Some(&ada), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{billing}");
    assert_eq!(billing["subscription"]["cancel_at_period_end"], false);
    let (status, _) = app
        .post(
            "/api/v1/me/billing/cancel",
            Some(&ada),
            json!({ "reason": "bored", "choice": "cancel" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // NPS: asked after two weeks, then not again for 90 days.
    let (_, nps) = app.get("/api/v1/me/nps", Some(&ada)).await;
    assert_eq!(nps["ask"], false);
    backdate(&app, ada_id, 20).await;
    let (_, nps) = app.get("/api/v1/me/nps", Some(&ada)).await;
    assert_eq!(nps["ask"], true);
    let (status, _) = app
        .post("/api/v1/me/nps", Some(&ada), json!({ "score": 11 }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            "/api/v1/me/nps",
            Some(&ada),
            json!({ "score": 4, "comment": "Compiles are slow on big theses" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, nps) = app.get("/api/v1/me/nps", Some(&ada)).await;
    assert_eq!(nps["ask"], false);
    // Closing the question also counts as asked.
    backdate(&app, bob_id, 20).await;
    app.post("/api/v1/me/nps", Some(&bob), json!({})).await;
    let (_, nps) = app.get("/api/v1/me/nps", Some(&bob)).await;
    assert_eq!(nps["ask"], false);

    // A feature request through support.
    let (status, _) = app
        .post(
            "/api/v1/support/tickets",
            Some(&bob),
            json!({ "subject": "Dark PDF preview", "body": "Please add it", "category": "feature" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app
        .post(
            "/api/v1/support/tickets",
            Some(&bob),
            json!({ "subject": "x", "body": "y", "category": "rant" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Feedback in the console.
    let (_, feedback) = app.get("/api/v1/admin/feedback", Some(&ops)).await;
    assert_eq!(feedback["nps"], -100, "{feedback}");
    assert_eq!(feedback["nps_responses_90d"], 1);
    assert_eq!(
        feedback["recent_nps"][0]["comment"],
        "Compiles are slow on big theses"
    );
    assert_eq!(feedback["nps_months"].as_array().unwrap().len(), 12);
    let reasons = feedback["cancel_reasons"].as_array().unwrap();
    assert_eq!(reasons.len(), 2);
    let outcomes: Vec<&str> = feedback["cancel_outcomes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["label"].as_str().unwrap())
        .collect();
    assert!(outcomes.contains(&"discounted") && outcomes.contains(&"canceled"));
    assert_eq!(feedback["feature_requests"]["total"], 1);
    assert_eq!(
        feedback["feature_requests"]["items"][0]["category"],
        "feature"
    );

    // Health, from the hourly job: Ada gave a low score.
    assert!(texink_api::crm::refresh_health(&ctx).await.unwrap() >= 2);
    let (_, crm) = app
        .get(&format!("/api/v1/admin/users/{ada_id}/crm"), Some(&ops))
        .await;
    let health = &crm["health"];
    assert!(health["score"].as_i64().unwrap() < 100, "{crm}");
    assert!(
        health["factors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["factor"] == "Gave a low NPS score")
    );
    assert_eq!(crm["emails"][0]["kind"], "welcome");
    assert_eq!(crm["nps"][0]["score"], 4);
    assert_eq!(crm["cancellations"].as_array().unwrap().len(), 2);
    let (_, at_risk) = app
        .post(
            "/api/v1/admin/segments/preview",
            Some(&ops),
            json!({ "filter": { "paying": true } }),
        )
        .await;
    assert_eq!(at_risk["members"]["total"], 1);
    assert_eq!(at_risk["members"]["items"][0]["plan"], "pro");

    // The customer's timeline tells the story.
    let workspace = app.db.users().personal_workspace(ada_id).await.unwrap();
    let (_, timeline) = app
        .get(
            &format!("/api/v1/admin/workspaces/{workspace}/timeline"),
            Some(&ops),
        )
        .await;
    let kinds: Vec<&str> = timeline
        .as_array()
        .unwrap_or_else(|| timeline["events"].as_array().unwrap())
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    for kind in ["nps", "cancel", "email"] {
        assert!(kinds.contains(&kind), "{kind} in {kinds:?}");
    }
}
