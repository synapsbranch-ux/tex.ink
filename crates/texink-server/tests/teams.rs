#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Teams: creating one (with a Zitadel organization), the team plan gate,
//! email invitations, team-wide project access that follows members and the
//! setting, team templates, usage and the console for admins only, the audit
//! export, roles, leaving with projects passing to an admin, and removal.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use common::collab_client::{start_with, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;

fn mail_dir() -> PathBuf {
    std::env::temp_dir().join(format!("texink-mail-{}", uuid::Uuid::now_v7()))
}

/// The newest team invitation token emailed to `to`.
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
    let re = regex::Regex::new(r"/team-invite/([0-9a-f]{64})").unwrap();
    re.captures(&text).unwrap()[1].to_owned()
}

/// A stand-in for Zitadel's organization API that records what it gets.
async fn fake_zitadel() -> (String, Arc<Mutex<Vec<(String, Value)>>>) {
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let log = seen.clone();
    let app = axum::Router::new().route(
        "/v2/organizations",
        axum::routing::post(
            move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
                let log = log.clone();
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned();
                    log.lock().unwrap().push((auth, body));
                    axum::Json(json!({"organizationId": "org-123", "details": {}}))
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

async fn role_in(app: &common::TestApp, token: &str, project: &str) -> Option<String> {
    let (status, body) = app
        .get(&format!("/api/v1/projects/{project}"), Some(token))
        .await;
    (status == StatusCode::OK).then(|| body["role"].as_str().unwrap().to_owned())
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn teams_members_access_templates_and_audit(pool: PgPool) {
    let dir = mail_dir();
    let (zitadel, seen) = fake_zitadel().await;
    let mut config = Config::default();
    config.mail.file_dir = dir.clone();
    config.auth.management_token = "zitadel-pat".into();
    config.auth.management_url = zitadel;
    let (app, _) = start_with(pool, config).await;
    let ana = app.login("ana");
    let bob = app.login("bob");
    let stranger = app.login("sam");
    let ana_id = user_id(&app, &ana).await;
    let bob_id = user_id(&app, &bob).await;
    user_id(&app, &stranger).await;

    // Creating a team makes an organization with Ana as its owner.
    let (status, team) = app
        .post("/api/v1/teams", Some(&ana), json!({"name": "  "}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{team}");
    let (status, team) = app
        .post("/api/v1/teams", Some(&ana), json!({"name": "Physics Lab"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{team}");
    assert_eq!(team["role"], "admin");
    let id = team["id"].as_str().unwrap().to_owned();
    {
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "Bearer zitadel-pat");
        assert_eq!(calls[0].1["name"], "Physics Lab");
        assert_eq!(calls[0].1["admins"][0]["userId"], "ana");
    }
    let org: Option<String> =
        sqlx::query_scalar("SELECT zitadel_org_id FROM workspaces WHERE id = $1::uuid")
            .bind(&id)
            .fetch_one(app.db.pool())
            .await
            .unwrap();
    assert_eq!(org.as_deref(), Some("org-123"));
    let base = format!("/api/v1/teams/{id}");
    let (status, _) = app.get(&base, Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Inviting needs the team plan.
    let invite = json!({"email": "bob@example.com", "role": "member"});
    let (status, body) = app
        .post(&format!("{base}/invitations"), Some(&ana), invite.clone())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "feature_not_in_plan");
    app.db
        .billing()
        .grant(texink_db::billing::NewGrant {
            workspace_id: id.parse().unwrap(),
            plan: "team",
            seats: 5,
            reason: "test",
            granted_by: None,
            ends_at: None,
        })
        .await
        .unwrap();
    let (status, body) = app
        .post(&format!("{base}/invitations"), Some(&ana), invite)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, detail) = app.get(&base, Some(&ana)).await;
    assert_eq!(detail["team_features"], true);
    assert_eq!(detail["seats"], 5);
    assert_eq!(detail["invitations"].as_array().unwrap().len(), 1);

    // A project made before Bob joins: members get editor access by default.
    let (status, project) = app
        .post(
            "/api/v1/projects",
            Some(&ana),
            json!({"name": "Lab notes", "workspace_id": id}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    let project = project["id"].as_str().unwrap().to_owned();
    assert_eq!(role_in(&app, &bob, &project).await, None);

    // Bob joins from the email; he sees the team but not emails.
    let token = emailed_token(&dir, "bob@example.com");
    let (status, preview) = app
        .get(&format!("/api/v1/team-invitations/{token}"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["team_name"], "Physics Lab");
    let (status, _) = app
        .post(
            &format!("/api/v1/team-invitations/{token}/accept"),
            Some(&bob),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, teams) = app.get("/api/v1/teams", Some(&bob)).await;
    assert_eq!(teams[0]["name"], "Physics Lab");
    assert_eq!(teams[0]["members"], 2);
    let (_, seen_by_bob) = app.get(&base, Some(&bob)).await;
    assert!(seen_by_bob["members"][0]["email"].is_null());
    assert!(seen_by_bob["billing"].is_null());
    assert_eq!(
        role_in(&app, &bob, &project).await.as_deref(),
        Some("editor")
    );

    // The team access setting follows.
    let team_url = format!("/api/v1/projects/{project}/team");
    let (status, _) = app
        .call(
            axum::http::Method::PUT,
            &team_url,
            Some(&bob),
            Some(json!({"access": "viewer", "template": false})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = app
        .call(
            axum::http::Method::PUT,
            &team_url,
            Some(&ana),
            Some(json!({"access": "viewer", "template": false})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        role_in(&app, &bob, &project).await.as_deref(),
        Some("viewer")
    );
    app.call(
        axum::http::Method::PUT,
        &team_url,
        Some(&ana),
        Some(json!({"access": null, "template": false})),
    )
    .await;
    assert_eq!(role_in(&app, &bob, &project).await, None);

    // A template is readable by members, who start new team projects from it.
    let (status, body) = app
        .call(
            axum::http::Method::PUT,
            &team_url,
            Some(&ana),
            Some(json!({"access": null, "template": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["access"], "viewer");
    let (_, templates) = app.get(&format!("{base}/templates"), Some(&bob)).await;
    assert_eq!(templates[0]["name"], "Lab notes");
    let (status, copy) = app
        .post(
            &format!("/api/v1/projects/{project}/copy"),
            Some(&bob),
            json!({"name": "Week 1", "workspace_id": id}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{copy}");
    assert_eq!(copy["workspace_id"].as_str().unwrap(), id);
    let copy_id = copy["id"].as_str().unwrap().to_owned();
    assert_eq!(
        role_in(&app, &ana, &copy_id).await.as_deref(),
        Some("editor")
    );
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/copy"),
            Some(&stranger),
            json!({"name": "x", "workspace_id": id}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Usage, the project list and the audit trail are for admins.
    let (status, _) = app.get(&format!("{base}/usage"), Some(&bob)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, usage) = app.get(&format!("{base}/usage"), Some(&ana)).await;
    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(usage["members"].as_array().unwrap().len(), 2);
    let (_, projects) = app.get(&format!("{base}/projects"), Some(&ana)).await;
    assert_eq!(projects["active"], 2);
    let (status, csv) = app
        .call(
            axum::http::Method::GET,
            &format!("{base}/audit.csv"),
            Some(&ana),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let csv = csv
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| csv.to_string());
    assert!(csv.contains("member_joined"), "{csv}");
    assert!(csv.contains("team_access_changed"), "{csv}");
    let (status, _) = app.get(&format!("{base}/audit"), Some(&bob)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, activity) = app.get(&format!("{base}/audit"), Some(&ana)).await;
    assert_eq!(status, StatusCode::OK, "{activity}");
    let actions: Vec<_> = activity
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap().to_owned())
        .collect();
    assert!(actions.contains(&"member_joined".to_owned()), "{actions:?}");
    assert!(actions.contains(&"team_created".to_owned()), "{actions:?}");

    // A team keeps an admin; Ana can leave once Bob is one, and her team
    // projects pass to him.
    let member = |u: uuid::Uuid| format!("{base}/members/{u}");
    let (status, _) = app
        .call(
            axum::http::Method::PATCH,
            &member(ana_id),
            Some(&ana),
            Some(json!({"role": "member"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = app.delete(&member(ana_id), Some(&ana)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = app
        .call(
            axum::http::Method::PATCH,
            &member(bob_id),
            Some(&ana),
            Some(json!({"role": "admin"})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.delete(&member(ana_id), Some(&ana)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        role_in(&app, &bob, &project).await.as_deref(),
        Some("owner")
    );
    assert_eq!(role_in(&app, &ana, &project).await, None);
    assert_eq!(role_in(&app, &ana, &copy_id).await, None);
    let (status, _) = app.get(&base, Some(&ana)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
