#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Institutions: a team verifies its email domain with a DNS TXT record,
//! people on the domain ask to join (approved or denied) or join at once,
//! the team connects its own identity provider in Zitadel (the secret is
//! never stored), and the sign-in page discovers it from an email address.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use common::TestApp;
use common::collab_client::start_with;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_auth::testing::TestIssuer;
use texink_config::Config;

type Log = Arc<Mutex<Vec<(String, String, Value)>>>;

/// Fake Zitadel (organizations, identity providers, login policy, domains)
/// and a fake DNS-over-HTTPS resolver serving `txt`.
async fn fakes(txt: Arc<Mutex<HashMap<String, String>>>) -> (String, Log) {
    let log: Log = Arc::default();
    let seen = log.clone();
    let app = axum::Router::new()
        .route(
            "/dns-query",
            axum::routing::get(
                move |axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>| {
                    let txt = txt.clone();
                    async move {
                        let name = q.get("name").cloned().unwrap_or_default();
                        let answer: Vec<Value> = txt
                            .lock()
                            .unwrap()
                            .get(&name)
                            .map(|v| {
                                vec![json!({"name": name, "type": 16, "data": format!("\"{v}\"")})]
                            })
                            .unwrap_or_default();
                        axum::Json(json!({"Status": 0, "Answer": answer}))
                    }
                },
            ),
        )
        .fallback(
            move |method: axum::http::Method,
                  uri: axum::http::Uri,
                  headers: axum::http::HeaderMap,
                  body: axum::body::Bytes| {
                let seen = seen.clone();
                async move {
                    let org = headers
                        .get("x-zitadel-orgid")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned();
                    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let path = uri.path().to_owned();
                    seen.lock()
                        .unwrap()
                        .push((format!("{method} {path}"), org, body.clone()));
                    let answer = match path.as_str() {
                        "/v2/organizations" => json!({
                            "organizationId": format!(
                                "org-{}",
                                body["name"].as_str().unwrap_or("x").to_lowercase()
                            )
                        }),
                        p if p.starts_with("/management/v1/idps/") && method == "POST" => {
                            json!({"id": "idp-1"})
                        }
                        _ => json!({}),
                    };
                    axum::Json(answer)
                }
            },
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), log)
}

/// A token for someone whose email is `email`.
fn login_as(app: &TestApp, subject: &str, email: &str) -> String {
    let mut claims = TestIssuer::claims(subject, subject);
    claims["email"] = json!(email);
    app.issuer.sign(&claims)
}

async fn call(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    app.call(method, uri, Some(token), Some(body)).await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn domains_join_requests_and_company_sign_in(pool: PgPool) {
    let txt: Arc<Mutex<HashMap<String, String>>> = Arc::default();
    let (fake, log) = fakes(txt.clone()).await;
    let mut config = Config::default();
    config.auth.management_token = "pat".into();
    config.auth.management_url = fake.clone();
    config.auth.dns_resolver_url = format!("{fake}/dns-query");
    let (app, _) = start_with(pool, config).await;
    let admin = login_as(&app, "prof", "prof@univ.edu");
    let student = login_as(&app, "stu", "stu@univ.edu");
    let other = login_as(&app, "ola", "ola@univ.edu");
    let outsider = login_as(&app, "out", "out@elsewhere.org");
    for t in [&admin, &student, &other, &outsider] {
        app.get("/api/v1/me", Some(t)).await;
    }

    let (_, team) = app
        .post("/api/v1/teams", Some(&admin), json!({"name": "Univ"}))
        .await;
    let id = team["id"].as_str().unwrap().to_owned();
    let base = format!("/api/v1/teams/{id}");
    let (status, _) = app
        .post(
            &format!("{base}/domains"),
            Some(&admin),
            json!({"domain": "univ.edu"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "the Team plan is needed");
    app.db
        .billing()
        .grant(texink_db::billing::NewGrant {
            workspace_id: id.parse().unwrap(),
            plan: "team",
            seats: 10,
            reason: "test",
            granted_by: None,
            ends_at: None,
        })
        .await
        .unwrap();

    // Free-mail domains cannot be claimed; the team's own one can.
    let (status, _) = app
        .post(
            &format!("{base}/domains"),
            Some(&admin),
            json!({"domain": "gmail.com"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, domain) = app
        .post(
            &format!("{base}/domains"),
            Some(&admin),
            json!({"domain": "https://UNIV.edu/"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{domain}");
    assert_eq!(domain["domain"], "univ.edu");
    assert_eq!(domain["record_name"], "_texink-challenge.univ.edu");
    let did = domain["id"].as_str().unwrap().to_owned();
    let verify = format!("{base}/domains/{did}/verify");

    // Nothing is suggested before the domain is verified.
    let (_, s) = app.get("/api/v1/me/team-suggestions", Some(&student)).await;
    assert_eq!(s, json!([]));
    let (status, body) = app.post(&verify, Some(&admin), json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    txt.lock().unwrap().insert(
        "_texink-challenge.univ.edu".into(),
        domain["record_value"].as_str().unwrap().into(),
    );
    let (status, body) = app.post(&verify, Some(&admin), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["verified"], true);
    assert!(log.lock().unwrap().iter().any(|(call, org, body)| call
        == "POST /management/v1/orgs/me/domains"
        && org == "org-univ"
        && body["domain"] == "univ.edu"));

    // Another team cannot claim a verified domain.
    let (_, rival) = app
        .post("/api/v1/teams", Some(&outsider), json!({"name": "Rival"}))
        .await;
    let rival = rival["id"].as_str().unwrap().to_owned();
    app.db
        .billing()
        .grant(texink_db::billing::NewGrant {
            workspace_id: rival.parse().unwrap(),
            plan: "team",
            seats: 1,
            reason: "test",
            granted_by: None,
            ends_at: None,
        })
        .await
        .unwrap();
    let (status, _) = app
        .post(
            &format!("/api/v1/teams/{rival}/domains"),
            Some(&outsider),
            json!({"domain": "univ.edu"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Policy `request`: the student asks, the admin approves.
    let (_, s) = app.get("/api/v1/me/team-suggestions", Some(&student)).await;
    assert_eq!(s[0]["team_name"], "Univ");
    assert_eq!(s[0]["policy"], "request");
    let (_, none) = app
        .get("/api/v1/me/team-suggestions", Some(&outsider))
        .await;
    assert_eq!(none, json!([]));
    let (status, outcome) = app
        .post(
            &format!("/api/v1/me/team-suggestions/{id}/join"),
            Some(&student),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome["joined"], false);
    let (_, s) = app.get("/api/v1/me/team-suggestions", Some(&student)).await;
    assert_eq!(s[0]["requested"], true);
    let (status, _) = app
        .get(&format!("{base}/join-requests"), Some(&student))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, requests) = app
        .get(&format!("{base}/join-requests"), Some(&admin))
        .await;
    assert_eq!(requests[0]["email"], "stu@univ.edu");
    let student_id = requests[0]["user_id"].as_str().unwrap().to_owned();
    let (status, _) = app
        .post(
            &format!("{base}/join-requests/{student_id}"),
            Some(&admin),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, detail) = app.get(&base, Some(&student)).await;
    assert_eq!(detail["role"], "member");

    // Policy `invite`: people on the domain join at once.
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("{base}/domains/{did}"),
        &admin,
        json!({"policy": "invite"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, outcome) = app
        .post(
            &format!("/api/v1/me/team-suggestions/{id}/join"),
            Some(&other),
            json!({}),
        )
        .await;
    assert_eq!(outcome["joined"], true);
    let (_, detail) = app.get(&base, Some(&admin)).await;
    assert_eq!(detail["members"].as_array().unwrap().len(), 3);

    // Company sign-in: an OIDC provider goes to Zitadel with its secret,
    // which TexInk does not keep.
    let sso = format!("{base}/sso");
    let (status, body) = call(
        &app,
        Method::PUT,
        &sso,
        &admin,
        json!({"kind": "oidc", "name": "Univ login", "issuer": "http://insecure",
               "client_id": "texink", "client_secret": "s3cret"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = call(
        &app,
        Method::PUT,
        &sso,
        &student,
        json!({"kind": "oidc", "name": "x", "issuer": "https://idp.univ.edu",
               "client_id": "texink", "client_secret": "s3cret"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, info) = call(
        &app,
        Method::PUT,
        &sso,
        &admin,
        json!({"kind": "oidc", "name": "Univ login", "issuer": "https://idp.univ.edu",
               "client_id": "texink", "client_secret": "s3cret"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["kind"], "oidc");
    assert_eq!(info["issuer"], "https://idp.univ.edu");
    {
        let calls = log.lock().unwrap();
        let idp = calls
            .iter()
            .find(|(c, _, _)| c == "POST /management/v1/idps/generic_oidc")
            .expect("provider created");
        assert_eq!(idp.1, "org-univ");
        assert_eq!(idp.2["clientSecret"], "s3cret");
        assert!(
            calls
                .iter()
                .any(|(c, _, b)| c == "POST /management/v1/policies/login"
                    && b["allowDomainDiscovery"] == true)
        );
        assert!(calls.iter().any(
            |(c, _, b)| c == "POST /management/v1/policies/login/idps" && b["idpId"] == "idp-1"
        ));
    }
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM team_identity_providers WHERE row_to_json(team_identity_providers)::text LIKE '%s3cret%'",
    )
    .fetch_one(app.db.pool())
    .await
    .unwrap();
    assert_eq!(stored, 0);

    // The sign-in page finds the organization from an address.
    let (status, found) = app
        .get("/api/v1/sso/discover?email=someone%40univ.edu", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["name"], "Univ");
    assert_eq!(found["scopes"][0], "urn:zitadel:iam:org:id:org-univ");
    let (status, _) = app
        .get("/api/v1/sso/discover?email=someone%40elsewhere.org", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Removing the provider removes it in Zitadel too.
    let (status, _) = app.delete(&sso, Some(&admin)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|(c, _, _)| c == "DELETE /management/v1/idps/idp-1")
    );
    let (status, _) = app
        .get("/api/v1/sso/discover?email=someone%40univ.edu", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The audit trail has the domain and sign-in changes.
    let (_, csv) = app.get(&format!("{base}/audit.csv"), Some(&admin)).await;
    let csv = csv.as_str().unwrap();
    for action in [
        "domain_verified",
        "request_approved",
        "member_joined_by_domain",
        "sso_connected",
        "sso_removed",
    ] {
        assert!(csv.contains(action), "{action} missing in {csv}");
    }
}
