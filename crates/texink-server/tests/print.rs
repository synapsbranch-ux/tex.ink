#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Print and delivery against fakes of Stripe and Lulu: a quote from the
//! latest PDF, a cover drawn in the sandbox, Stripe Checkout, the job sent
//! to the printer once paid (with files it can download), status webhooks
//! (shipped with tracking, refused with an automatic refund), cancelling
//! with a refund, and orders that only their owner can see.

mod common;

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::StatusCode;
use common::TestApp;
use common::collab_client::{new_doc, new_project, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use texink_db::compiles::{CompileState, Finish};
use texink_storage::OutputKind;
use tokio::process::{Child, Command};

const STRIPE_KEY: &str = "sk_test_print";
const STRIPE_HOOK: &str = "whsec_print";
const LULU_KEY: &str = "lulu-key";
const LULU_SECRET: &str = "lulu-secret";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Fake {
    base: String,
    http: reqwest::Client,
    _child: Child,
}

impl Fake {
    async fn start(script: &str, port: u16, env: &[(&str, String)]) -> Fake {
        let path = format!("{}/../../tests/e2e/{script}", env!("CARGO_MANIFEST_DIR"));
        let mut command = Command::new("node");
        command.arg(path).stdout(Stdio::null()).kill_on_drop(true);
        for (k, v) in env {
            command.env(k, v);
        }
        let child = command.spawn().expect("node runs the fake");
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
                    http,
                    _child: child,
                };
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{script} did not start");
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
            .await;
        r.unwrap().json().await.unwrap()
    }
}

/// A 6 × 9 in PDF (the size of the "trade" book).
fn pdf(pages: u32) -> Bytes {
    Bytes::from(format!(
        "%PDF-1.5\n1 0 obj << /Type /Page /MediaBox [0 0 432 648] >> endobj\n% {pages} pages\n%%EOF\n"
    ))
}

/// Stands in for a compile worker: every compile builds; the project's own
/// compiles have 40 pages, previews (the cover) one. Previews' file lists
/// are kept for the test.
fn fake_worker(app: &TestApp, previews: Arc<Mutex<Vec<Value>>>) {
    let db = app.db.clone();
    let storage = app.state.storage().clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(40)).await;
            let claimed = db
                .compiles()
                .claim("http://fake", |c| c.first().map(|c| (c.id, "fake".into())))
                .await
                .unwrap();
            let Some(compile) = claimed else { continue };
            if compile.trial {
                previews.lock().unwrap().push(compile.manifest.clone());
            }
            let pages = if compile.trial { 1 } else { 40 };
            storage
                .put_output(compile.id, OutputKind::Pdf, pdf(pages))
                .await
                .unwrap();
            db.compiles()
                .finish(
                    compile.id,
                    Finish {
                        state: CompileState::Succeeded,
                        duration_ms: 200,
                        pages: Some(pages as i32),
                        produced: json!({"pdf": true, "log": true}),
                        entries: json!([]),
                        detail: None,
                    },
                )
                .await
                .unwrap();
        }
    });
}

struct World {
    app: TestApp,
    stripe: Fake,
    lulu: Fake,
    token: String,
    project: uuid::Uuid,
    previews: Arc<Mutex<Vec<Value>>>,
}

async fn world(pool: PgPool) -> World {
    let (server_port, stripe_port, lulu_port) = (free_port(), free_port(), free_port());
    let server = format!("http://127.0.0.1:{server_port}");
    let stripe = Fake::start(
        "fake-stripe.mjs",
        stripe_port,
        &[
            ("FAKE_STRIPE_PORT", stripe_port.to_string()),
            ("FAKE_STRIPE_SECRET_KEY", STRIPE_KEY.into()),
            ("FAKE_STRIPE_WEBHOOK_SECRET", STRIPE_HOOK.into()),
            (
                "FAKE_STRIPE_WEBHOOK_URL",
                format!("{server}/api/v1/integrations/stripe/webhook"),
            ),
        ],
    )
    .await;
    let lulu = Fake::start(
        "fake-lulu.mjs",
        lulu_port,
        &[
            ("FAKE_LULU_PORT", lulu_port.to_string()),
            ("FAKE_LULU_CLIENT_KEY", LULU_KEY.into()),
            ("FAKE_LULU_CLIENT_SECRET", LULU_SECRET.into()),
            (
                "FAKE_LULU_WEBHOOK_URL",
                format!("{server}/api/v1/integrations/lulu/webhook"),
            ),
        ],
    )
    .await;

    let mut config = Config::default();
    config.server.public_url = server.clone();
    config.billing.stripe_secret_key = STRIPE_KEY.into();
    config.billing.stripe_webhook_secret = STRIPE_HOOK.into();
    config.billing.stripe_api_url = stripe.base.clone();
    config.print.client_key = LULU_KEY.into();
    config.print.client_secret = LULU_SECRET.into();
    config.print.api_url = lulu.base.clone();
    let app = TestApp::with_config(pool, config);
    // The fakes call back (webhooks, file downloads), so serve for real.
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", server_port))
        .await
        .unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let previews = Arc::new(Mutex::new(Vec::new()));
    fake_worker(&app, previews.clone());

    let token = app.login("ada");
    let project = new_project(&app, &token).await;
    new_doc(
        &app,
        &token,
        project,
        "main.tex",
        "\\documentclass{book}\n\\begin{document}\nHi\n\\end{document}\n",
    )
    .await;
    World {
        app,
        stripe,
        lulu,
        token,
        project,
        previews,
    }
}

impl World {
    async fn compile(&self) {
        let (status, body) = self
            .app
            .post(
                &format!("/api/v1/projects/{}/compile", self.project),
                Some(&self.token),
                json!({}),
            )
            .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
        for _ in 0..100 {
            let (_, c) = self
                .app
                .get(
                    &format!("/api/v1/projects/{}/compile", self.project),
                    Some(&self.token),
                )
                .await;
            if c["status"] == "succeeded" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the compile did not finish");
    }

    /// Places an order and pays it on the fake Stripe page.
    async fn paid_order(&self, title: &str) -> Value {
        let (status, started) = self
            .app
            .post(
                &format!("/api/v1/projects/{}/print/orders", self.project),
                Some(&self.token),
                body(title),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{started}");
        let pay = self
            .stripe
            .http
            .post(started["checkout_url"].as_str().unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(pay.status(), 303);
        self.order(started["order"]["id"].as_str().unwrap()).await
    }

    async fn order(&self, id: &str) -> Value {
        let (status, order) = self
            .app
            .get(&format!("/api/v1/me/print/orders/{id}"), Some(&self.token))
            .await;
        assert_eq!(status, StatusCode::OK, "{order}");
        order
    }

    async fn job_of(&self, order: &Value) -> Value {
        let jobs = self.lulu.get("/_test/jobs").await;
        jobs.as_array()
            .unwrap()
            .iter()
            .find(|j| j["external_id"] == order["id"])
            .cloned()
            .expect("a print job for the order")
    }
}

fn address() -> Value {
    json!({
        "name": "Ada Lovelace",
        "street1": "12 St James's Square",
        "city": "London",
        "country_code": "GB",
        "postcode": "SW1Y 4JH",
        "phone_number": "+44 20 7946 0000",
        "email": "ada@example.com"
    })
}

fn options(title: &str) -> Value {
    json!({
        "binding": "paperback",
        "trim": "trade",
        "ink": "bw",
        "paper": "uncoated",
        "finish": "matte",
        "quantity": 2,
        "shipping": "MAIL",
        "cover": {"theme": "midnight", "title": title, "subtitle": "Notes", "author": "Ada"}
    })
}

fn body(title: &str) -> Value {
    json!({"options": options(title), "address": address()})
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn orders_are_quoted_paid_printed_and_shipped(pool: PgPool) {
    let w = world(pool).await;
    let project = w.project;

    let (status, catalog) = w.app.get("/api/v1/print/catalog", Some(&w.token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(catalog["available"], true);
    assert_eq!(catalog["bindings"].as_array().unwrap().len(), 4);

    // Nothing to print before a compile.
    let quote_url = format!("/api/v1/projects/{project}/print/quote");
    let (status, _) = w.app.post(&quote_url, Some(&w.token), body("Book")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    w.compile().await;

    // 40 pages, paperback 6 × 9: (2.50 + 40 × 0.012) × 2 + 4.99 mail
    // + 0.75 fulfillment = 11.70 at cost, 14.04 with the 20% service.
    let (status, quote) = w.app.post(&quote_url, Some(&w.token), body("Book")).await;
    assert_eq!(status, StatusCode::OK, "{quote}");
    assert_eq!(quote["pages"], 40);
    assert_eq!(quote["pdf_trim"], "trade");
    assert_eq!(quote["pod_package_id"], "0600X0900BWSTDPB060UW444MXX");
    assert_eq!(quote["total"], 1404);
    assert_eq!(quote["printing"], 671);
    assert_eq!(quote["shipping"], 499);
    assert_eq!(
        quote["service"].as_i64().unwrap() + 671 + 499 + quote["tax"].as_i64().unwrap(),
        1404
    );

    // Bad choices are refused before anything is paid.
    let mut bad = body("Book");
    bad["options"]["ink"] = json!("premium");
    let (status, _) = w.app.post(&quote_url, Some(&w.token), bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut bad = body("Book");
    bad["options"]["binding"] = json!("saddle");
    bad["options"]["quantity"] = json!(1);
    let (status, _) = w.app.post(&quote_url, Some(&w.token), bad.clone()).await;
    assert_eq!(status, StatusCode::OK, "40 pages fit a saddle stitch");
    bad["options"]["binding"] = json!("hardcover");
    bad["options"]["quantity"] = json!(51);
    let (status, _) = w.app.post(&quote_url, Some(&w.token), bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut bad = body("Book");
    bad["address"]["country_code"] = json!("ZZ");
    let (status, err) = w.app.post(&quote_url, Some(&w.token), bad).await;
    assert!(status.is_client_error(), "{status} {err}");
    let mut bad = body("Book");
    bad["address"]["extra"] = json!("x");
    let (status, _) = w.app.post(&quote_url, Some(&w.token), bad).await;
    assert!(status.is_client_error());

    // The cover is drawn to the printer's size: two 6 in panels, a spine
    // for 40 pages and the bleed.
    let (status, cover) = w
        .app
        .post(
            &format!("/api/v1/projects/{project}/print/cover"),
            Some(&w.token),
            json!({"options": options("Book")}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{cover}");
    let width = (12.0 + 40.0 / 444.0 + 0.06 + 0.25) * 72.0;
    assert!((cover["width"].as_f64().unwrap() - width).abs() < 0.01);
    assert!(cover["pdf_url"].as_str().unwrap().starts_with("http"));

    // Ordering opens Stripe Checkout for the quoted price.
    let (status, started) = w
        .app
        .post(
            &format!("/api/v1/projects/{project}/print/orders"),
            Some(&w.token),
            body("On Engines"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["order"]["status"], "pending_payment");
    assert_eq!(started["order"]["price"], 1404);
    let sessions = w.stripe.get("/_test/sessions").await;
    let session = &sessions[0];
    assert_eq!(session["amount_total"], 1404);
    assert_eq!(session["metadata"]["texink_kind"], "print_order");
    assert!(
        session["success_url"]
            .as_str()
            .unwrap()
            .contains("/account/orders?order=")
    );
    let id = started["order"]["id"].as_str().unwrap().to_owned();
    assert!(
        w.lulu
            .get("/_test/jobs")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Someone else cannot see or cancel it.
    let eve = w.app.login("eve");
    let (status, _) = w
        .app
        .get(&format!("/api/v1/me/print/orders/{id}"), Some(&eve))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w
        .app
        .post(
            &format!("/api/v1/me/print/orders/{id}/cancel"),
            Some(&eve),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w
        .app
        .post(
            &format!("/api/v1/projects/{project}/print/quote"),
            Some(&eve),
            body("x"),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A forged webhook is refused.
    let forged = w
        .stripe
        .http
        .post(format!(
            "{}/api/v1/integrations/stripe/webhook",
            w.app.state.config().server.public_url
        ))
        .header("stripe-signature", "t=1,v1=00")
        .body(r#"{"id":"evt_x","type":"checkout.session.completed","data":{"object":{}}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(forged.status(), 400);

    // Paying sends the job to the printer with files it could download.
    let pay = w
        .stripe
        .http
        .post(started["checkout_url"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(pay.status(), 303);
    let order = w.order(&id).await;
    assert_eq!(order["status"], "submitted", "{order}");
    assert_eq!(order["printer_status"], "CREATED");
    assert_eq!(order["can_cancel"], true);
    let job = w.job_of(&order).await;
    assert_eq!(job["interiorOk"], true);
    assert_eq!(job["coverOk"], true);
    assert_eq!(job["quantity"], 2);
    assert_eq!(job["pod"], "0600X0900BWSTDPB060UW444MXX");
    assert_eq!(job["address"]["city"], "London");

    // In production, then shipped with tracking and a notification.
    w.lulu
        .post(
            "/_test/advance",
            json!({"id": job["id"], "status": "IN_PRODUCTION"}),
        )
        .await;
    let order = w.order(&id).await;
    assert_eq!(order["status"], "in_production");
    assert_eq!(order["can_cancel"], false);
    let (status, _) = w
        .app
        .post(
            &format!("/api/v1/me/print/orders/{id}/cancel"),
            Some(&w.token),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    w.lulu
        .post(
            "/_test/advance",
            json!({"id": job["id"], "status": "SHIPPED"}),
        )
        .await;
    let order = w.order(&id).await;
    assert_eq!(order["status"], "shipped");
    assert_eq!(order["tracking_urls"][0], "https://track.example/TRK123");
    let (_, notes) = w.app.get("/api/v1/me/notifications", Some(&w.token)).await;
    let titles: Vec<&str> = notes["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "print")
        .map(|n| n["title"].as_str().unwrap())
        .collect();
    assert!(
        titles.iter().any(|t| t.contains("have shipped")),
        "{titles:?}"
    );
    assert!(titles.iter().any(|t| t.contains("is paid")), "{titles:?}");
    assert!(
        w.stripe
            .get("/_test/refunds")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );

    // The list shows it, newest first.
    let (_, list) = w.app.get("/api/v1/me/print/orders", Some(&w.token)).await;
    assert_eq!(list[0]["id"], id.as_str());
    assert_eq!(list[0]["title"], "On Engines");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn orders_can_be_canceled_and_refused_orders_are_refunded(pool: PgPool) {
    let w = world(pool).await;
    w.compile().await;

    // Canceled before paying: no charge, the checkout is closed.
    let (status, started) = w
        .app
        .post(
            &format!("/api/v1/projects/{}/print/orders", w.project),
            Some(&w.token),
            body("Unpaid"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let id = started["order"]["id"].as_str().unwrap();
    let (status, order) = w
        .app
        .post(
            &format!("/api/v1/me/print/orders/{id}/cancel"),
            Some(&w.token),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(order["status"], "canceled");
    let sessions = w.stripe.get("/_test/sessions").await;
    assert_eq!(sessions[0]["status"], "expired");

    // Canceled while the printer still waits: the job is canceled and the
    // payment refunded.
    let order = w.paid_order("Second thoughts").await;
    assert_eq!(order["status"], "submitted");
    let id = order["id"].as_str().unwrap();
    let (status, order) = w
        .app
        .post(
            &format!("/api/v1/me/print/orders/{id}/cancel"),
            Some(&w.token),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(order["status"], "refunded");
    assert_eq!(w.job_of(&order).await["status"], "CANCELED");
    let refunds = w.stripe.get("/_test/refunds").await;
    assert_eq!(refunds.as_array().unwrap().len(), 1);
    assert_eq!(refunds[0]["amount"], 1404);
    // A second cancel changes nothing.
    let (status, _) = w
        .app
        .post(
            &format!("/api/v1/me/print/orders/{id}/cancel"),
            Some(&w.token),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Refused by the printer: refunded automatically, with the reason.
    let order = w.paid_order("Refused").await;
    let job = w.job_of(&order).await;
    w.lulu
        .post(
            "/_test/advance",
            json!({"id": job["id"], "status": "REJECTED", "message": "Interior margins too small"}),
        )
        .await;
    let order = w.order(order["id"].as_str().unwrap()).await;
    assert_eq!(order["status"], "refunded", "{order}");
    assert!(
        order["status_message"]
            .as_str()
            .unwrap()
            .contains("Interior margins too small")
    );
    assert_eq!(
        w.stripe
            .get("/_test/refunds")
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // The poll job catches up with a job whose webhook was missed.
    let order = w.paid_order("Quiet").await;
    let job = w.job_of(&order).await;
    w.lulu
        .post(
            "/_test/advance",
            json!({"id": job["id"], "status": "IN_PRODUCTION"}),
        )
        .await;
    // Forget what the webhook said, as if it never came.
    sqlx::query(
        "UPDATE print_orders SET status = 'submitted', lulu_status = 'CREATED',
                updated_at = now() - interval '2 hours' WHERE id = $1",
    )
    .bind(uuid::Uuid::parse_str(order["id"].as_str().unwrap()).unwrap())
    .execute(w.app.db.pool())
    .await
    .unwrap();
    let ctx = texink_server::api_context(&w.app.state);
    let polled = texink_api::print::poll(&ctx, 1800).await.unwrap();
    assert_eq!(polled, 1);
    let order = w.order(order["id"].as_str().unwrap()).await;
    assert_eq!(order["status"], "in_production");
}

/// Adds a binary file to the project.
async fn add_file(w: &World, name: &str, data: &[u8]) {
    let data = Bytes::copy_from_slice(data);
    let size = data.len() as i64;
    let hash = w.app.state.storage().put(data).await.unwrap();
    let owner = user_id(&w.app, &w.token).await;
    w.app
        .db
        .files()
        .create(
            uuid::Uuid::now_v7(),
            w.project,
            None,
            name,
            owner,
            texink_db::files::NewEntry::File {
                sha256: hash.as_str(),
                size,
            },
        )
        .await
        .unwrap();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn covers_take_a_picture_from_the_project(pool: PgPool) {
    let w = world(pool).await;
    w.compile().await;
    // 900 × 1350 px on a 6 × 9 in front: 150 dpi.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend(900u32.to_be_bytes());
    png.extend(1350u32.to_be_bytes());
    png.extend(b"rest-of-the-picture");
    add_file(&w, "valley.png", &png).await;
    add_file(&w, "anim.gif", b"GIF89a....").await;
    add_file(&w, "fake.png", b"not a picture").await;

    let url = format!("/api/v1/projects/{}/print/cover", w.project);
    let mut options = options("Valleys");
    options["cover"]["image"] = json!("valley.png");
    let (status, cover) = w
        .app
        .post(&url, Some(&w.token), json!({"options": options}))
        .await;
    assert_eq!(status, StatusCode::OK, "{cover}");
    assert_eq!(cover["image_dpi"], 150);
    let manifest = w.previews.lock().unwrap().last().cloned().unwrap();
    let files: Vec<&str> = manifest
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["texink-cover.tex", "cover-image.png"]);

    // Framed above the title, the same picture is smaller, so sharper.
    options["cover"]["layout"] = json!("framed");
    let (_, framed) = w
        .app
        .post(&url, Some(&w.token), json!({"options": options}))
        .await;
    assert!(framed["image_dpi"].as_u64().unwrap() > 150, "{framed}");

    for (path, problem) in [
        ("missing.png", "not in this project"),
        ("anim.gif", "PNG or JPEG"),
        ("fake.png", "PNG or JPEG"),
    ] {
        options["cover"]["image"] = json!(path);
        let (status, err) = w
            .app
            .post(&url, Some(&w.token), json!({"options": options}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert!(err.to_string().contains(problem), "{path}: {err}");
    }

    // An order prints that cover; without a picture there is no extra file.
    options["cover"]["image"] = json!("valley.png");
    let (status, started) = w
        .app
        .post(
            &format!("/api/v1/projects/{}/print/orders", w.project),
            Some(&w.token),
            json!({"options": options, "address": address()}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["order"]["options"]["cover"]["image"], "valley.png");
    options["cover"]["image"] = Value::Null;
    w.app
        .post(&url, Some(&w.token), json!({"options": options}))
        .await;
    let manifest = w.previews.lock().unwrap().last().cloned().unwrap();
    assert_eq!(manifest.as_array().unwrap().len(), 1);
}
