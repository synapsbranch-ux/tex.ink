#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Sharing: email invitations (accept, resend, cancel, decline), the
//! plan's collaborator limit, role changes and removals applied to open
//! sockets, read and edit links, the public view link, email privacy and
//! the sharing audit trail.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::collab_client::{Client, collab_token, new_doc, new_project, start_with, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;

fn mail_dir() -> PathBuf {
    std::env::temp_dir().join(format!("texink-mail-{}", uuid::Uuid::now_v7()))
}

/// The newest token of `kind` (`invite`) in a message to `to`, decoding
/// quoted-printable soft breaks.
fn emailed_token(dir: &Path, to: &str) -> String {
    let mut newest: Option<(std::time::SystemTime, String)> = None;
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let text = std::fs::read_to_string(entry.path()).unwrap();
        let text = text
            .replace("=\r\n", "")
            .replace("=\n", "")
            .replace("=3D", "=");
        if !text.contains(&format!("To: {to}")) {
            continue;
        }
        let modified = entry.metadata().unwrap().modified().unwrap();
        if newest.as_ref().is_none_or(|(t, _)| modified >= *t) {
            newest = Some((modified, text));
        }
    }
    let text = newest.expect("no email to this address").1;
    let re = regex::Regex::new(r"/invite/([0-9a-f]{64})").unwrap();
    re.captures(&text).unwrap()[1].to_owned()
}

fn token_of(url: &str) -> String {
    url.rsplit('/').next().unwrap().to_owned()
}

async fn grant_pro(app: &common::TestApp, user: uuid::Uuid) {
    let workspace = app.db.users().personal_workspace(user).await.unwrap();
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

fn actions(events: &Value) -> Vec<String> {
    events
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn invitations_roles_links_and_the_public_page(pool: PgPool) {
    let dir = mail_dir();
    let mut config = Config::default();
    config.mail.file_dir = dir.clone();
    let (app, addr) = start_with(pool, config).await;
    let owner = app.login("olga");
    let bob = app.login("bob");
    let carl = app.login("carl");
    let dave = app.login("dave");
    let stranger = app.login("sam");
    let project = new_project(&app, &owner).await;
    let doc = new_doc(&app, &owner, project, "main.tex", "Hello\n").await;
    let owner_id = user_id(&app, &owner).await;
    let bob_id = user_id(&app, &bob).await;
    user_id(&app, &dave).await;
    let base = format!("/api/v1/projects/{project}");

    // Strangers see nothing; only the owner invites.
    let (status, _) = app.get(&format!("{base}/sharing"), Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "not an address", "role": "editor"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "bob@example.com", "role": "owner"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The free plan allows one collaborator, pending invitations included.
    let (status, invitation) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "bob@example.com", "role": "editor"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{invitation}");
    let (status, body) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "carl@example.com", "role": "viewer"}),
        )
        .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["error"]["limit"], "collaborators");
    let (status, _) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "BOB@example.com", "role": "viewer"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    grant_pro(&app, owner_id).await;

    // The email carries a link; its page says what it is without signing in.
    let token = emailed_token(&dir, "bob@example.com");
    let (status, preview) = app.get(&format!("/api/v1/invitations/{token}"), None).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["role"], "editor");
    assert_eq!(preview["invited_by"], "User olga");
    assert_eq!(preview["email_hint"], "b••@example.com");
    let (status, _) = app
        .get(&format!("/api/v1/invitations/{}", "0".repeat(64)), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Bob sees it on his dashboard and accepts through the link.
    let (_, mine) = app.get("/api/v1/me/invitations", Some(&bob)).await;
    assert_eq!(mine[0]["project_id"], project.to_string());
    let (status, joined) = app
        .post(
            &format!("/api/v1/invitations/{token}/accept"),
            Some(&bob),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(joined["role"], "editor");
    let (status, _) = app
        .post(
            &format!("/api/v1/invitations/{token}/accept"),
            Some(&bob),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "an invitation works once");

    // Members see each other by name; only the owner sees addresses.
    let (_, seen_by_bob) = app.get(&format!("{base}/sharing"), Some(&bob)).await;
    assert_eq!(seen_by_bob["members"].as_array().unwrap().len(), 2);
    assert!(!seen_by_bob.to_string().contains("@example.com"));
    assert_eq!(seen_by_bob["can_manage"], false);
    let (_, seen_by_owner) = app.get(&format!("{base}/sharing"), Some(&owner)).await;
    assert_eq!(seen_by_owner["members"][1]["email"], "bob@example.com");
    assert_eq!(seen_by_owner["collaborators"]["used"], 1);
    let (status, _) = app
        .call(
            Method::PATCH,
            &format!("{base}/members/{owner_id}"),
            Some(&bob),
            Some(json!({"role": "viewer"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A role change reaches Bob's open editor at once; removal closes it.
    let (_, collab) = collab_token(&app, &bob, project).await;
    let mut client = Client::connect(addr, collab["token"].as_str().unwrap()).await;
    client.until(Client::synced_once).await;
    let (status, member) = app
        .call(
            Method::PATCH,
            &format!("{base}/members/{bob_id}"),
            Some(&owner),
            Some(json!({"role": "viewer"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{member}");
    client
        .until(|c| c.last_event("role").is_some_and(|e| e["read_only"] == true))
        .await;
    let (status, _) = app
        .delete(&format!("{base}/members/{bob_id}"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        client.closed().await,
        Some(texink_collab::protocol::close::FORBIDDEN)
    );
    let (status, _) = app.get(&base, Some(&bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Edit link: preview without an account, join, regenerate, turn off.
    let (status, link) = app
        .call(
            Method::PUT,
            &format!("{base}/links/edit"),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{link}");
    let url = link["url"].as_str().unwrap();
    assert!(url.contains("/join/"), "{url}");
    let edit = token_of(url);
    let (status, preview) = app.get(&format!("/api/v1/links/{edit}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["role"], "editor");
    let (status, joined) = app
        .post(
            &format!("/api/v1/links/{edit}/join"),
            Some(&carl),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{joined}");
    assert_eq!(joined["role"], "editor");
    let (_, again) = app
        .call(
            Method::PUT,
            &format!("{base}/links/edit"),
            Some(&owner),
            None,
        )
        .await;
    assert_ne!(token_of(again["url"].as_str().unwrap()), edit);
    let (status, _) = app.get(&format!("/api/v1/links/{edit}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the old link stops working");
    let (status, _) = app
        .delete(&format!("{base}/links/edit"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .post(
            &format!(
                "/api/v1/links/{}/join",
                token_of(again["url"].as_str().unwrap())
            ),
            Some(&stranger),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The public view link shows files and text, never people.
    let (_, public) = app
        .call(
            Method::PUT,
            &format!("{base}/links/public"),
            Some(&owner),
            None,
        )
        .await;
    let url = public["url"].as_str().unwrap();
    assert!(url.contains("/view/"), "{url}");
    let view = token_of(url);
    let (status, page) = app.get(&format!("/api/v1/public/{view}"), None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["files"][0]["name"], "main.tex");
    assert!(!page.to_string().contains("@example.com"));
    let (status, file) = app
        .get(&format!("/api/v1/public/{view}/files/{doc}"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(file["text"], "Hello\n");
    let (status, _) = app
        .post(
            &format!("/api/v1/links/{view}/join"),
            Some(&stranger),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a public link joins nobody");
    let (status, _) = app.get(&format!("/api/v1/public/{edit}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Resend replaces the emailed link; cancel and decline remove it.
    let (status, dave_inv) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "dave@example.com", "role": "reviewer"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let first = emailed_token(&dir, "dave@example.com");
    tokio::time::sleep(Duration::from_millis(20)).await;
    let inv = dave_inv["id"].as_str().unwrap();
    let (status, _) = app
        .post(
            &format!("{base}/invitations/{inv}/resend"),
            Some(&owner),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let second = emailed_token(&dir, "dave@example.com");
    assert_ne!(first, second);
    let (status, _) = app.get(&format!("/api/v1/invitations/{first}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .delete(&format!("/api/v1/me/invitations/{inv}"), Some(&carl))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "only the invited address declines"
    );
    let (status, _) = app
        .delete(&format!("/api/v1/me/invitations/{inv}"), Some(&dave))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .get(&format!("/api/v1/invitations/{second}"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, eve) = app
        .post(
            &format!("{base}/invitations"),
            Some(&owner),
            json!({"email": "eve@example.org", "role": "viewer"}),
        )
        .await;
    let (status, _) = app
        .delete(
            &format!("{base}/invitations/{}", eve["id"].as_str().unwrap()),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Carl leaves; the audit trail has it all, for the owner only.
    let (status, _) = app
        .post(&format!("{base}/leave"), Some(&carl), json!({}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .get(&format!("{base}/sharing/events"), Some(&carl))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, events) = app
        .get(&format!("{base}/sharing/events"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut got = actions(&events);
    got.reverse();
    assert_eq!(
        got,
        [
            "invited",
            "invitation_accepted",
            "role_changed",
            "removed",
            "link_enabled",
            "joined_by_link",
            "link_regenerated",
            "link_disabled",
            "link_enabled",
            "invited",
            "invitation_resent",
            "invitation_declined",
            "invited",
            "invitation_cancelled",
            "left",
        ]
    );
    assert_eq!(events[14]["subject"], "bob@example.com");
    let _ = std::fs::remove_dir_all(dir);
}
