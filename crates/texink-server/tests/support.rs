#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The support desk: a customer asks from the app, an operator answers
//! (by email and in the app) and keeps internal notes, the customer's
//! emailed reply comes back to the same conversation through the inbound
//! webhook (the Resend fake), a stranger's email opens a new one; notes on
//! customers; and a read-only, time-limited, audited "view as" session.

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use texink_config::Config;
use tokio::process::{Child, Command};

const RESEND_KEY: &str = "re_test_support";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn hook_secret() -> String {
    format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(b"support-signing-key-0123456789ab")
    )
}

struct Resend {
    base: String,
    http: reqwest::Client,
    _child: Child,
}

impl Resend {
    async fn start(port: u16, webhook: String, secret: &str) -> Resend {
        let path = format!(
            "{}/../../tests/e2e/fake-resend.mjs",
            env!("CARGO_MANIFEST_DIR")
        );
        let child = Command::new("node")
            .arg(path)
            .env("FAKE_RESEND_PORT", port.to_string())
            .env("FAKE_RESEND_API_KEY", RESEND_KEY)
            .env("FAKE_RESEND_WEBHOOK_SECRET", secret)
            .env("FAKE_RESEND_WEBHOOK_URL", webhook)
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("node runs the fake");
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://127.0.0.1:{port}");
        for _ in 0..100 {
            if http
                .post(format!("{base}/_test/reset"))
                .send()
                .await
                .is_ok()
            {
                return Resend {
                    base,
                    http,
                    _child: child,
                };
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the Resend fake did not start");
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
}

async fn world(pool: PgPool, mail: &Path) -> (TestApp, Resend) {
    let (server_port, resend_port) = (free_port(), free_port());
    let server = format!("http://127.0.0.1:{server_port}");
    let secret = hook_secret();
    let resend = Resend::start(
        resend_port,
        format!("{server}/api/v1/integrations/support/inbound"),
        &secret,
    )
    .await;
    let mut config = Config::default();
    config.server.public_url = server;
    config.mail.file_dir = mail.to_path_buf();
    config.support.address = "support@example.com".into();
    config.support.notify_email = "team@example.com".into();
    config.support.inbound_secret = secret;
    config.support.resend_api_key = RESEND_KEY.into();
    config.support.resend_api_url = resend.base.clone();
    let app = TestApp::with_config(pool, config);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", server_port))
        .await
        .unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (app, resend)
}

fn admin_token(app: &TestApp) -> String {
    let mut claims = TestIssuer::claims("ops-support", "Operator");
    claims["urn:zitadel:iam:org:project:roles"] = json!({ "admin": { "org": "texink" } });
    claims["amr"] = json!(["pwd", "mfa", "otp"]);
    app.issuer.sign(&claims)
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

fn mail_dir() -> PathBuf {
    std::env::temp_dir().join(format!("texink-support-mail-{}", uuid::Uuid::now_v7()))
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn customers_ask_operators_answer_and_emails_come_back(pool: PgPool) {
    let mail = mail_dir();
    let (app, resend) = world(pool, &mail).await;
    let ada = app.login("ada");
    let bob = app.login("bob");
    let ops = admin_token(&app);

    // Ada asks from the app, with where she was.
    let (status, ticket) = app
        .post(
            "/api/v1/support/tickets",
            Some(&ada),
            json!({
                "subject": "PDF does not update",
                "body": "I compile and the preview stays old.",
                "context": { "page": "/project/123", "browser": "Firefox" }
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ticket}");
    let id = ticket["id"].as_str().unwrap().to_owned();
    let number = ticket["number"].as_i64().unwrap();
    assert_eq!(ticket["status"], "open");
    let (status, _) = app
        .post(
            "/api/v1/support/tickets",
            Some(&ada),
            json!({ "subject": " ", "body": "x" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // The team hears about it.
    assert!(
        emails_to(&mail, "team@example.com")
            .iter()
            .any(|e| e.contains(&format!("#{number}")))
    );

    // Others see none of it; only operators reach the inbox.
    let (status, _) = app
        .get(&format!("/api/v1/me/support/tickets/{id}"), Some(&bob))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app.get("/api/v1/admin/support/tickets", Some(&ada)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, inbox) = app
        .get("/api/v1/admin/support/tickets?status=open", Some(&ops))
        .await;
    assert_eq!(inbox["total"], 1, "{inbox}");
    assert_eq!(
        inbox["items"][0]["preview"],
        "I compile and the preview stays old."
    );
    let (_, counts) = app.get("/api/v1/admin/support/counts", Some(&ops)).await;
    assert_eq!(counts["open"], 1);
    assert_eq!(counts["unassigned"], 1);
    let (_, found) = app
        .get(
            &format!("/api/v1/admin/support/tickets?q=%23{number}"),
            Some(&ops),
        )
        .await;
    assert_eq!(found["total"], 1);

    // An internal note, then an answer.
    let base = format!("/api/v1/admin/support/tickets/{id}");
    let (status, _) = app
        .post(
            &format!("{base}/messages"),
            Some(&ops),
            json!({ "body": "Probably the stale cache bug", "internal": true }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, answer) = app
        .post(
            &format!("{base}/messages"),
            Some(&ops),
            json!({ "body": "Thanks Ada! Please reload the page and compile again." }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    let (_, detail) = app.get(&base, Some(&ops)).await;
    assert_eq!(detail["ticket"]["status"], "pending");
    assert_eq!(detail["messages"].as_array().unwrap().len(), 3);
    assert_eq!(detail["context"]["browser"], "Firefox");
    assert_eq!(detail["customer"]["email"], "ada@example.com");

    // Ada gets the answer by email, with the number for her reply...
    let sent = emails_to(&mail, "ada@example.com");
    let answer_mail = sent
        .iter()
        .find(|e| e.contains("reload the page"))
        .expect("the answer is emailed");
    assert!(
        answer_mail.contains(&format!("[#{number}]")),
        "{answer_mail}"
    );
    assert!(
        answer_mail.contains("Reply-To: support@example.com"),
        "{answer_mail}"
    );
    // ...and in the app, without our internal note.
    let (_, mine) = app.get("/api/v1/me/support/tickets", Some(&ada)).await;
    assert_eq!(mine["unread"], 1);
    let (_, notes) = app.get("/api/v1/me/notifications", Some(&ada)).await;
    assert!(notes.to_string().contains("Support answered"), "{notes}");
    let (_, thread) = app
        .get(&format!("/api/v1/me/support/tickets/{id}"), Some(&ada))
        .await;
    let messages = thread["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "{thread}");
    assert_eq!(messages[1]["author_name"], "TexInk support");
    assert!(messages[1]["author_id"].is_null());
    assert!(!thread.to_string().contains("stale cache"));
    let (_, mine) = app.get("/api/v1/me/support/tickets", Some(&ada)).await;
    assert_eq!(mine["unread"], 0);

    // Her emailed reply (quoting ours) lands in the same conversation, once.
    let received = resend
        .post(
            "/_test/receive",
            json!({
                "from": "Ada@Example.com",
                "name": "Ada",
                "subject": format!("Re: PDF does not update [#{number}]"),
                "text": "It works now, thank you!\n\nOn Tue, 17 Dec 2026, TexInk support wrote:\n> Thanks Ada!"
            }),
        )
        .await;
    assert_eq!(received["status"], 200, "{received}");
    let again = resend
        .post(
            &format!("/_test/redeliver/{}", received["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(again["status"], 200);
    let (_, detail) = app.get(&base, Some(&ops)).await;
    let messages = detail["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 4, "{detail}");
    assert_eq!(messages[3]["body"], "It works now, thank you!");
    assert_eq!(detail["ticket"]["status"], "open");

    // A stranger's email opens a new conversation; a forged one is refused.
    let stranger = resend
        .post(
            "/_test/receive",
            json!({
                "from": "dean@uni.example.org",
                "subject": "Campus licence?",
                "html": "<p>Hello,</p><p>Do you sell <b>campus</b> licences?</p>"
            }),
        )
        .await;
    assert_eq!(stranger["status"], 200);
    let (_, inbox) = app
        .get("/api/v1/admin/support/tickets?q=campus", Some(&ops))
        .await;
    assert_eq!(inbox["total"], 1);
    assert_eq!(inbox["items"][0]["channel"], "email");
    assert!(inbox["items"][0]["user_id"].is_null());
    // A reply naming Ada's conversation from someone else starts a new one.
    let sneaky = resend
        .post(
            "/_test/receive",
            json!({
                "from": "mallory@example.net",
                "subject": format!("Re: PDF does not update [#{number}]"),
                "text": "Let me in"
            }),
        )
        .await;
    assert_eq!(sneaky["status"], 200);
    let (_, detail) = app.get(&base, Some(&ops)).await;
    assert_eq!(detail["messages"].as_array().unwrap().len(), 4);
    let forged = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!(
            "{}/api/v1/integrations/support/inbound",
            app.state.config().server.public_url
        ))
        .header("svix-id", "msg_x")
        .header("svix-timestamp", "1")
        .header("svix-signature", "v1,AAAA")
        .body(r#"{"type":"email.received","data":{"email_id":"x"}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(forged.status(), 400);

    // Take it, raise it, close it.
    let (status, _) = app
        .call(
            Method::PATCH,
            &base,
            Some(&ops),
            Some(json!({ "assignee_id": detail["messages"][1]["author_id"], "priority": "high" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, counts) = app.get("/api/v1/admin/support/counts", Some(&ops)).await;
    assert_eq!(counts["mine"], 1, "{counts}");
    let (status, _) = app
        .call(
            Method::PATCH,
            &base,
            Some(&ops),
            Some(json!({ "status": "closed" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, detail) = app.get(&base, Some(&ops)).await;
    assert_eq!(detail["ticket"]["status"], "closed");
    assert_eq!(detail["ticket"]["priority"], "high");
    assert!(!detail["ticket"]["closed_at"].is_null());

    // Ada writing again opens it again.
    let (status, _) = app
        .post(
            &format!("/api/v1/me/support/tickets/{id}/messages"),
            Some(&ada),
            json!({ "body": "One more question." }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, detail) = app.get(&base, Some(&ops)).await;
    assert_eq!(detail["ticket"]["status"], "open");
    assert!(detail["ticket"]["closed_at"].is_null());
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn notes_and_read_only_views_are_audited(pool: PgPool) {
    let mail = mail_dir();
    let (app, _resend) = world(pool, &mail).await;
    let ada = app.login("ada");
    let ops = admin_token(&app);
    let (_, me) = app.get("/api/v1/me", Some(&ada)).await;
    let user = me["id"].as_str().unwrap().to_owned();
    let (_, ticket) = app
        .post(
            "/api/v1/support/tickets",
            Some(&ada),
            json!({ "subject": "Billing question", "body": "Can I get an invoice?" }),
        )
        .await;
    let ticket_id = ticket["id"].as_str().unwrap().to_owned();

    // Notes on a customer: pinned first, edited, deleted, all audited.
    let notes = format!("/api/v1/admin/users/{user}/notes");
    let (status, _) = app.post(&notes, Some(&ada), json!({ "body": "x" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, first) = app
        .post(
            &notes,
            Some(&ops),
            json!({ "body": "Asked for a discount in May" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let (_, pinned) = app
        .post(
            &notes,
            Some(&ops),
            json!({ "body": "VIP: lab of 40 people", "pinned": true }),
        )
        .await;
    let (_, list) = app.get(&notes, Some(&ops)).await;
    assert_eq!(list[0]["body"], "VIP: lab of 40 people");
    assert_eq!(list.as_array().unwrap().len(), 2);
    let first_id = first["id"].as_str().unwrap();
    let (status, _) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/notes/{first_id}"),
            Some(&ops),
            Some(json!({ "body": "Asked for a discount in May; offered 20%" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .delete(
            &format!("/api/v1/admin/notes/{}", pinned["id"].as_str().unwrap()),
            Some(&ops),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = app.get(&notes, Some(&ops)).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["body"], "Asked for a discount in May; offered 20%");

    // View as Ada: needs a reason, lasts a while, sees what she sees.
    let view = format!("/api/v1/admin/users/{user}/view-as");
    let (status, _) = app.post(&view, Some(&ops), json!({ "reason": " " })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, started) = app
        .post(
            &view,
            Some(&ops),
            json!({ "reason": "Ticket: invoice page looks empty", "minutes": 15 }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let url = started["url"].as_str().unwrap();
    assert!(url.contains("/auth/view-as#token=tview_"), "{url}");
    let token = url
        .split("token=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_owned();
    let (status, seen) = app.get("/api/v1/me", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen["email"], "ada@example.com");
    let (status, _) = app.get("/api/v1/projects", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);

    // Reading her conversation does not mark it read for her.
    app.post(
        &format!("/api/v1/admin/support/tickets/{ticket_id}/messages"),
        Some(&ops),
        json!({ "body": "Here it is." }),
    )
    .await;
    let (_, mine) = app.get("/api/v1/me/support/tickets", Some(&token)).await;
    assert_eq!(mine["unread"], 1);
    app.get(
        &format!("/api/v1/me/support/tickets/{ticket_id}"),
        Some(&token),
    )
    .await;
    let (_, mine) = app.get("/api/v1/me/support/tickets", Some(&ada)).await;
    assert_eq!(mine["unread"], 1);

    // Nothing changes through it, and it opens no console.
    for (method, uri, body) in [
        (Method::POST, "/api/v1/projects", json!({ "name": "Nope" })),
        (
            Method::POST,
            "/api/v1/support/tickets",
            json!({ "subject": "a", "body": "b" }),
        ),
        (Method::DELETE, "/api/v1/me", Value::Null),
        (
            Method::PUT,
            "/api/v1/me/ai-key",
            json!({ "key": "sk-or-v1-x" }),
        ),
    ] {
        let (status, _) = app.call(method, uri, Some(&token), Some(body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }
    let (status, _) = app.get("/api/v1/admin/overview", Some(&token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Listed and audited; ending it shuts it.
    let (_, sessions) = app.get(&view, Some(&ops)).await;
    assert_eq!(sessions[0]["reason"], "Ticket: invoice page looks empty");
    assert!(sessions[0]["ended_at"].is_null());
    let (status, _) = app.delete("/api/v1/view-as", Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.get("/api/v1/me", Some(&token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app.delete("/api/v1/view-as", Some(&ada)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (_, audit) = app.get("/api/v1/admin/audit", Some(&ops)).await;
    let actions = audit.to_string();
    for action in ["user.view_as", "note.add", "note.edit", "note.delete"] {
        assert!(actions.contains(action), "{action} in {audit}");
    }

    // Her timeline shows the conversation and the note.
    let (_, detail) = app
        .get(&format!("/api/v1/admin/users/{user}"), Some(&ops))
        .await;
    let workspace = detail["workspace_id"].as_str().unwrap().to_owned();
    let (status, timeline) = app
        .get(
            &format!("/api/v1/admin/workspaces/{workspace}/timeline"),
            Some(&ops),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{timeline}");
    let text = timeline.to_string();
    assert!(text.contains("Asked support #"), "{text}");
    assert!(text.contains("offered 20%"), "{text}");
}
