#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Yjs, the library the browser editor uses, against the Rust server: live
//! edits both ways, concurrent edits, offline edits with reconnect, and
//! text outside ASCII.
//!
//! Runs when `TEST_YJS_CLIENT` names `tests/interop/yjs-client.mjs` with
//! its dependencies installed (`pnpm install`); CI sets it.

mod common;

use std::process::Stdio;
use std::time::Duration;

use common::collab_client::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use uuid::Uuid;

struct YjsClient {
    _child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
}

impl YjsClient {
    fn spawn(script: &str, doc: Uuid) -> Self {
        let mut child = Command::new("node")
            .arg(script)
            .arg(texink_collab::text::text_name(doc))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("node must be installed");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            _child: child,
            stdin,
            stdout,
        }
    }

    /// Sends a command and returns its reply, skipping event lines.
    async fn call(&mut self, command: Value) -> Value {
        let line = format!("{command}\n");
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        loop {
            let line = tokio::time::timeout(WAIT, self.stdout.next_line())
                .await
                .unwrap_or_else(|_| panic!("Yjs client timed out on {command}"))
                .unwrap()
                .expect("Yjs client exited");
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply.get("event").is_none() && reply.get("closed").is_none() {
                return reply;
            }
        }
    }

    async fn connect(&mut self, addr: std::net::SocketAddr, token: &str) {
        let url = format!("ws://{addr}/collab?token={token}");
        let reply = self.call(json!({"op": "connect", "url": url})).await;
        assert_eq!(reply["ok"], "connected");
    }

    async fn text(&mut self) -> String {
        self.call(json!({"op": "text"})).await["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn insert(&mut self, index: usize, text: &str) {
        self.call(json!({"op": "insert", "index": index, "text": text}))
            .await;
    }

    async fn wait_for(&mut self, text: &str) {
        self.call(json!({"op": "wait", "text": text})).await;
    }
}

async fn socket_token(app: &common::TestApp, bearer: &str, project: Uuid) -> String {
    let (_, token) = collab_token(app, bearer, project).await;
    token["token"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn yjs_and_the_server_agree(pool: PgPool) {
    let Ok(script) = std::env::var("TEST_YJS_CLIENT") else {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI must set TEST_YJS_CLIENT"
        );
        eprintln!("TEST_YJS_CLIENT is not set: skipping the Yjs interoperability test");
        return;
    };
    let (app, addr) = start(pool).await;
    let alice = app.login("alice");
    let project = new_project(&app, &alice).await;
    let doc = new_doc(&app, &alice, project, "main.tex", "Start").await;

    let mut yjs = YjsClient::spawn(&script, doc);
    yjs.connect(addr, &socket_token(&app, &alice, project).await)
        .await;
    assert_eq!(yjs.text().await, "Start");
    let mut rust = Client::connect(addr, &socket_token(&app, &alice, project).await).await;

    // Live edits both ways, including text that is not ASCII (Yjs counts
    // UTF-16 units, yrs bytes; the update format hides the difference).
    yjs.insert(5, " ∑ é 😀").await;
    rust.until(|c| c.text(doc) == "Start ∑ é 😀").await;
    let end = rust.text(doc).len() as u32;
    rust.insert(doc, end, " — done").await;
    yjs.wait_for("Start ∑ é 😀 — done").await;

    // Concurrent edits at the same place converge to the same text.
    for i in 0..10 {
        yjs.insert(0, &format!("y{i}")).await;
        rust.insert(doc, 0, &format!("r{i}")).await;
    }
    let mut converged = String::new();
    for _ in 0..100 {
        let mut pending = true;
        while pending {
            tokio::select! {
                seen = rust.next() => match seen {
                    Seen::Messages(messages) => rust.apply(messages).await,
                    Seen::Closed(code) => panic!("closed with {code:?}"),
                },
                () = tokio::time::sleep(Duration::from_millis(50)) => pending = false,
            }
        }
        let theirs = yjs.text().await;
        if theirs == rust.text(doc) {
            converged = theirs;
            break;
        }
    }
    assert!(!converged.is_empty(), "Yjs and yrs did not converge");
    for i in 0..10 {
        assert!(converged.contains(&format!("y{i}")) && converged.contains(&format!("r{i}")));
    }

    // Offline edits on the Yjs side are uploaded on reconnect.
    yjs.call(json!({"op": "disconnect"})).await;
    yjs.insert(0, "[offline] ").await;
    rust.insert(doc, 0, "[online] ").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    yjs.connect(addr, &socket_token(&app, &alice, project).await)
        .await;
    let theirs = yjs.text().await;
    assert!(theirs.contains("[offline] ") && theirs.contains("[online] "));
    rust.until(|c| c.text(doc) == theirs).await;

    // And the saved text is the same.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(stored_text(&app, &alice, project, doc).await, theirs);
}
