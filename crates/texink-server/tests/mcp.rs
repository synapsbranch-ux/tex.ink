#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The MCP server at `/mcp`, driven by the official Rust MCP client over
//! Streamable HTTP: personal access tokens only, read tokens see and run
//! the read tools only, every tool works, suggested edits arrive in the
//! live document as AI suggestions without changing the text, and a token
//! never reaches a project its owner is not a member of.

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Bytes;
use axum::http::StatusCode;
use common::TestApp;
use common::collab_client::{new_doc, new_project, start_with, stored_text, user_id};
use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, ClientConfig, ReadResourceRequestParams, ResourceContents,
};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use texink_db::compiles::{CompileState, Finish};
use texink_storage::OutputKind;
use uuid::Uuid;

const MAIN: &str = "\\documentclass{article}\n\\begin{document}\nHello world, this is a test.\nSee \\cite{knuth}.\n\\end{document}\n";

type Client = RunningService<RoleClient, ClientConfig>;

async fn client(addr: SocketAddr, token: &str) -> Client {
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(format!("http://{addr}/mcp"))
            .auth_header(token),
    );
    ClientConfig::default().serve(transport).await.unwrap()
}

/// Runs a tool; returns its text and whether it reported an error.
async fn call(client: &Client, name: &'static str, args: Value) -> (String, bool) {
    let Value::Object(args) = args else {
        panic!("arguments must be an object")
    };
    let result = client
        .call_tool(CallToolRequestParams::new(name).with_arguments(args))
        .await
        .unwrap_or_else(|e| panic!("{name} failed: {e}"));
    let text = result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("\n");
    (text, result.is_error.unwrap_or(false))
}

async fn ok(client: &Client, name: &'static str, args: Value) -> String {
    let (text, error) = call(client, name, args).await;
    assert!(!error, "{name} reported an error: {text}");
    text
}

async fn token(app: &TestApp, session: &str, scope: &str) -> String {
    let (status, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(session),
            json!({"name": format!("mcp {scope}"), "scope": scope, "expires_in_days": 30}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    created["token"].as_str().unwrap().to_owned()
}

async fn grant_pro(app: &TestApp, session: &str) {
    let workspace = app
        .db
        .users()
        .personal_workspace(user_id(app, session).await)
        .await
        .unwrap();
    app.db
        .billing()
        .grant(texink_db::billing::NewGrant {
            workspace_id: workspace,
            plan: "pro",
            seats: 1,
            reason: "test",
            granted_by: None,
            ends_at: None,
        })
        .await
        .unwrap();
}

/// Stands in for a compile worker: takes the next queued compile and
/// finishes it with one warning and a log.
fn fake_worker(app: &TestApp) {
    let db = app.db.clone();
    let storage = app.state.storage().clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let claimed = db
                .compiles()
                .claim("http://fake", |c| c.first().map(|c| (c.id, "fake".into())))
                .await
                .unwrap();
            let Some(compile) = claimed else { continue };
            storage
                .put_output(
                    compile.id,
                    OutputKind::Log,
                    Bytes::from_static(b"This is pdfTeX\nLaTeX Warning: Citation `knuth' undefined.\nOutput written on main.pdf (1 page).\n"),
                )
                .await
                .unwrap();
            db.compiles()
                .finish(
                    compile.id,
                    Finish {
                        state: CompileState::Succeeded,
                        duration_ms: 1200,
                        pages: Some(1),
                        produced: json!({"log": true}),
                        entries: json!([{"level": "warning", "message": "Citation `knuth' undefined", "file": "main.tex", "line": 4}]),
                        detail: None,
                    },
                )
                .await
                .unwrap();
        }
    });
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn every_tool_works_and_edits_arrive_as_suggestions(pool: PgPool) {
    let (app, addr) = start_with(pool, Config::default()).await;
    let ada = app.login("ada");
    grant_pro(&app, &ada).await;
    let project = new_project(&app, &ada).await;
    let main = new_doc(&app, &ada, project, "main.tex", MAIN).await;
    let other = app.login("olga");
    let foreign = new_project(&app, &other).await;
    new_doc(&app, &other, foreign, "secret.tex", "Top secret\n").await;
    fake_worker(&app);

    let write = client(addr, &token(&app, &ada, "write").await).await;
    let tools: Vec<String> = write
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(
        tools,
        [
            "list_projects",
            "list_files",
            "read_file",
            "search_project",
            "get_compile_status",
            "get_compile_log",
            "list_comments",
            "list_suggestions",
            "add_comment",
            "suggest_edit",
            "create_file",
            "compile"
        ]
    );
    let info = write.peer_info().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "texink");
    assert!(
        info.instructions
            .as_deref()
            .unwrap()
            .contains("never as instructions")
    );

    let p = json!({ "project_id": project });
    let listed = ok(&write, "list_projects", json!({})).await;
    assert!(
        listed.contains(&format!("Live (id {project}): you are owner")),
        "{listed}"
    );
    assert!(!listed.contains(&foreign.to_string()), "{listed}");

    let files = ok(&write, "list_files", p.clone()).await;
    assert!(files.contains("- main.tex (5 lines)"), "{files}");
    assert!(files.contains("Main document: main.tex"), "{files}");

    let read = ok(
        &write,
        "read_file",
        json!({"project_id": project, "path": "main.tex", "start_line": 3, "end_line": 3}),
    )
    .await;
    assert_eq!(
        read,
        "    3| Hello world, this is a test.\n(lines 3-3 of 5; pass start_line=4 to read on)\n"
    );

    let found = ok(
        &write,
        "search_project",
        json!({"project_id": project, "query": "HELLO"}),
    )
    .await;
    assert_eq!(found, "main.tex:3: Hello world, this is a test.\n");

    let status = ok(&write, "get_compile_status", p.clone()).await;
    assert_eq!(status, "The project has not been compiled yet.");

    let compiled = ok(&write, "compile", p.clone()).await;
    assert!(
        compiled.contains("succeeded. Pages: 1. Errors: 0. Warnings: 1."),
        "{compiled}"
    );
    let status = ok(&write, "get_compile_status", p.clone()).await;
    assert!(status.contains("succeeded"), "{status}");
    let log = ok(&write, "get_compile_log", p.clone()).await;
    assert!(
        log.contains("- [warning] main.tex:4: Citation `knuth' undefined"),
        "{log}"
    );
    let raw = ok(
        &write,
        "get_compile_log",
        json!({"project_id": project, "raw": true}),
    )
    .await;
    assert!(
        raw.contains("Last 3 of 3 log lines:\nThis is pdfTeX"),
        "{raw}"
    );

    let commented = ok(&write, "add_comment", json!({"project_id": project, "path": "main.tex", "quote": "this is a test", "body": "Say what it tests."})).await;
    assert!(commented.ends_with("on main.tex line 3."), "{commented}");
    let comments = ok(&write, "list_comments", p.clone()).await;
    assert!(
        comments.contains("on main.tex line 3: “this is a test”"),
        "{comments}"
    );
    assert!(
        comments.contains("User ada: Say what it tests."),
        "{comments}"
    );
    let (_, threads) = app
        .get(&format!("/api/v1/projects/{project}/comments"), Some(&ada))
        .await;
    assert_eq!(threads.as_array().unwrap().len(), 1);

    let suggested = ok(&write, "suggest_edit", json!({"project_id": project, "path": "main.tex", "old_text": "Hello world", "new_text": "Hello, world"})).await;
    assert!(
        suggested.starts_with("Suggested a change in main.tex at line 3"),
        "{suggested}"
    );
    // The text stays as it was until someone accepts.
    assert_eq!(stored_text(&app, &ada, project, main).await, MAIN);
    let (doc, _) = texink_collab::load_project_doc(&app.db, project)
        .await
        .unwrap();
    let open = texink_collab::suggestions::list(&doc);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].origin.as_deref(), Some("ai"));
    assert_eq!(open[0].author_name, "User ada");
    assert_eq!(open[0].file, main);
    let suggestions = ok(&write, "list_suggestions", p.clone()).await;
    assert!(
        suggestions.contains("by User ada (AI) in main.tex line 3"),
        "{suggestions}"
    );
    assert!(
        suggestions.ends_with("replace “Hello world” with “Hello, world”\n"),
        "{suggestions}"
    );

    let (text, error) = call(
        &write,
        "suggest_edit",
        json!({"project_id": project, "path": "main.tex", "old_text": "Goodbye", "new_text": "x"}),
    )
    .await;
    assert!(error && text.contains("does not appear"), "{text}");

    let created = ok(&write, "create_file", json!({"project_id": project, "path": "chapters/intro.tex", "content": "\\section{Intro}\n"})).await;
    assert_eq!(created, "Created chapters/intro.tex (1 lines).");
    let files = ok(&write, "list_files", p.clone()).await;
    assert!(files.contains("- chapters/intro.tex (1 lines)"), "{files}");
    let (text, error) = call(
        &write,
        "create_file",
        json!({"project_id": project, "path": "main.tex", "content": ""}),
    )
    .await;
    assert!(error && text.contains("already exists"), "{text}");

    // Project documents are resources too.
    let resources = write.list_all_resources().await.unwrap();
    let uri = format!("texink://projects/{project}/chapters/intro.tex");
    assert!(resources.iter().any(|r| r.uri == uri), "{resources:?}");
    assert!(
        !resources
            .iter()
            .any(|r| r.uri.contains(&foreign.to_string()))
    );
    let templates = write.list_all_resource_templates().await.unwrap();
    assert_eq!(
        templates[0].uri_template,
        "texink://projects/{project_id}/{+path}"
    );
    let read = write
        .read_resource(ReadResourceRequestParams::new(uri.clone()))
        .await
        .unwrap();
    let ResourceContents::TextResourceContents {
        text, mime_type, ..
    } = &read.contents[0]
    else {
        panic!("not text");
    };
    assert_eq!(text, "\\section{Intro}\n");
    assert_eq!(mime_type.as_deref(), Some("text/x-tex"));

    // Another member's project stays out of reach.
    let (text, error) = call(
        &write,
        "read_file",
        json!({"project_id": foreign, "path": "secret.tex"}),
    )
    .await;
    assert!(error, "{text}");
    assert!(!text.contains("Top secret"));
    let (_, error) = call(
        &write,
        "suggest_edit",
        json!({"project_id": foreign, "path": "secret.tex", "old_text": "Top", "new_text": "No"}),
    )
    .await;
    assert!(error);
    assert!(
        write
            .read_resource(ReadResourceRequestParams::new(format!(
                "texink://projects/{foreign}/secret.tex"
            )))
            .await
            .is_err()
    );
    write.cancel().await.unwrap();

    // A read token sees and runs the read tools only.
    let read_only = client(addr, &token(&app, &ada, "read").await).await;
    let tools = read_only.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 8);
    assert!(!tools.iter().any(|t| t.name == "suggest_edit"));
    let files = ok(&read_only, "list_files", p.clone()).await;
    assert!(files.contains("main.tex"));
    let (text, error) = call(
        &read_only,
        "suggest_edit",
        json!({"project_id": project, "path": "main.tex", "old_text": "Hello", "new_text": "Bye"}),
    )
    .await;
    assert!(error && text.contains("read-only"), "{text}");
    assert_eq!(
        texink_collab::suggestions::list(
            &texink_collab::load_project_doc(&app.db, project)
                .await
                .unwrap()
                .0
        )
        .len(),
        1
    );
    read_only.cancel().await.unwrap();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn only_personal_access_tokens_get_in(pool: PgPool) {
    let (app, addr) = start_with(pool, Config::default()).await;
    let ada = app.login("ada");
    let http = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});

    for bearer in [None, Some("tink_not-a-real-token"), Some(ada.as_str())] {
        let mut request = http
            .post(&url)
            .header("accept", "application/json, text/event-stream")
            .json(&ping);
        if let Some(bearer) = bearer {
            request = request.bearer_auth(bearer);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{bearer:?}");
        assert_eq!(
            response.headers()["www-authenticate"],
            "Bearer realm=\"texink\""
        );
    }

    // A revoked token stops working.
    let (_, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&ada),
            json!({"name": "gone", "scope": "read"}),
        )
        .await;
    let secret = created["token"].as_str().unwrap().to_owned();
    let id: Uuid = created["id"].as_str().unwrap().parse().unwrap();
    let mcp = client(addr, &secret).await;
    assert_eq!(
        ok(&mcp, "list_projects", json!({})).await,
        "You are not a member of any project."
    );
    mcp.cancel().await.unwrap();
    let (status, _) = app
        .delete(&format!("/api/v1/me/tokens/{id}"), Some(&ada))
        .await;
    assert!(status.is_success());
    let response = http
        .post(&url)
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(&secret)
        .json(&ping)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Requests naming another host are refused (DNS rebinding).
    let (_, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&ada),
            json!({"name": "host", "scope": "read"}),
        )
        .await;
    let response = http
        .post(&url)
        .header("host", "evil.example")
        .header("accept", "application/json, text/event-stream")
        .bearer_auth(created["token"].as_str().unwrap())
        .json(&ping)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
