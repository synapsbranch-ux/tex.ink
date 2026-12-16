#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Authentication against a real database, with Ed25519 signing keys made
//! at test time in place of Zitadel's.

use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::json;
use sqlx::PgPool;
use texink_auth::{AuthMethod, Authenticator, JwtVerifier, pat};
use texink_config::AuthConfig;
use texink_contracts::ErrorCode;
use texink_db::Db;
use texink_db::tokens::{NewAccessToken, TokenScope};

const ISSUER: &str = "https://auth.texink.test";
const AUDIENCE: &str = "texink-project";
const WEB_CLIENT: &str = "texink-web";

struct Issuer {
    key: EncodingKey,
    kid: String,
}

impl Issuer {
    fn new(kid: &str) -> (Self, Jwk) {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).unwrap();
        // PKCS#8 v1 wrapper for an Ed25519 private key.
        let mut der = hex("302e020100300506032b657004220420");
        der.extend_from_slice(&seed);
        let key = EncodingKey::from_ed_der(&der);
        let mut jwk = Jwk::from_encoding_key(&key, Algorithm::EdDSA).unwrap();
        jwk.common.key_id = Some(kid.to_owned());
        (
            Self {
                key,
                kid: kid.to_owned(),
            },
            jwk,
        )
    }

    fn sign(&self, claims: serde_json::Value) -> String {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).unwrap()
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn config() -> AuthConfig {
    AuthConfig {
        issuer: ISSUER.into(),
        audiences: vec![AUDIENCE.into()],
        web_client_id: WEB_CLIENT.into(),
        jwks_cache_secs: 600,
        management_token: String::new(),
        management_url: String::new(),
        dns_resolver_url: String::new(),
    }
}

fn setup(pool: PgPool) -> (Authenticator, Issuer, Db) {
    let (issuer, jwk) = Issuer::new("key-1");
    let verifier = JwtVerifier::with_keys(&config(), JwkSet { keys: vec![jwk] });
    let db = Db::from_pool(pool);
    (
        Authenticator::with_verifier(verifier, db.clone()),
        issuer,
        db,
    )
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

fn claims(sub: &str) -> serde_json::Value {
    json!({
        "iss": ISSUER, "aud": [AUDIENCE], "sub": sub, "exp": now() + 300, "iat": now(),
        "email": "ada@example.com", "email_verified": true, "name": "Ada Lovelace",
        "amr": ["pwd"],
    })
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn valid_session_creates_the_user(pool: PgPool) {
    let (auth, issuer, _) = setup(pool);
    let principal = auth
        .authenticate(&issuer.sign(claims("zitadel-1")))
        .await
        .unwrap();
    assert_eq!(principal.user.display_name, "Ada Lovelace");
    assert!(principal.user.email_verified);
    assert!(matches!(
        principal.via,
        AuthMethod::Session {
            admin: false,
            second_factor: false
        }
    ));
    // Same subject, same user.
    let again = auth
        .authenticate(&issuer.sign(claims("zitadel-1")))
        .await
        .unwrap();
    assert_eq!(again.user.id, principal.user.id);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn rejects_bad_tokens(pool: PgPool) {
    let (auth, issuer, _) = setup(pool);
    let mut expired = claims("z");
    expired["exp"] = json!(now() - 3600);
    let mut wrong_aud = claims("z");
    wrong_aud["aud"] = json!(["other"]);
    let mut wrong_iss = claims("z");
    wrong_iss["iss"] = json!("https://evil.test");
    let (stranger, _) = Issuer::new("key-1");
    for token in [
        issuer.sign(expired),
        issuer.sign(wrong_aud),
        issuer.sign(wrong_iss),
        stranger.sign(claims("z")),
        "not-a-jwt".to_owned(),
    ] {
        let error = auth.authenticate(&token).await.unwrap_err();
        assert_eq!(error.code(), ErrorCode::Unauthenticated, "token {token}");
    }
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn admin_needs_role_and_second_factor(pool: PgPool) {
    let (auth, issuer, _) = setup(pool);
    let mut admin = claims("admin-1");
    admin["urn:zitadel:iam:org:project:roles"] = json!({"admin": {"org": "texink"}});
    let single = auth
        .authenticate(&issuer.sign(admin.clone()))
        .await
        .unwrap();
    assert!(single.require_admin().is_err());
    admin["amr"] = json!(["pwd", "mfa", "otp"]);
    let strong = auth.authenticate(&issuer.sign(admin)).await.unwrap();
    strong.require_admin().unwrap();
    let plain = auth
        .authenticate(&issuer.sign(claims("user-1")))
        .await
        .unwrap();
    assert!(plain.require_admin().is_err());
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn banned_users_are_refused(pool: PgPool) {
    let (auth, issuer, db) = setup(pool);
    let principal = auth
        .authenticate(&issuer.sign(claims("bad")))
        .await
        .unwrap();
    db.users()
        .set_ban(principal.user.id, Some("abuse"))
        .await
        .unwrap();
    let error = auth
        .authenticate(&issuer.sign(claims("bad")))
        .await
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::AccountBanned);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn personal_access_tokens(pool: PgPool) {
    let (auth, issuer, db) = setup(pool);
    let user = auth
        .authenticate(&issuer.sign(claims("pat")))
        .await
        .unwrap()
        .user;
    let generated = pat::generate().unwrap();
    let stored = db
        .tokens()
        .create(NewAccessToken {
            user_id: user.id,
            name: "laptop",
            scope: TokenScope::Read,
            prefix: &generated.display_prefix,
            token_hash: &generated.hash,
            expires_at: None,
        })
        .await
        .unwrap();

    let principal = auth.authenticate(&generated.token).await.unwrap();
    assert_eq!(principal.user.id, user.id);
    assert!(!principal.can_write());
    assert!(principal.require_admin().is_err());
    let listed = db.tokens().list_active(user.id).await.unwrap();
    assert!(listed[0].last_used_at.is_some());

    // A guessed token and a revoked token are both refused.
    let guess = pat::generate().unwrap();
    assert_eq!(
        auth.authenticate(&guess.token).await.unwrap_err().code(),
        ErrorCode::Unauthenticated
    );
    db.tokens().revoke(user.id, stored.id).await.unwrap();
    assert_eq!(
        auth.authenticate(&generated.token)
            .await
            .unwrap_err()
            .code(),
        ErrorCode::Unauthenticated
    );
}

/// A fake issuer serving the discovery document and a JWKS that the test
/// can swap, to check discovery and key rotation.
#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn discovers_keys_and_follows_rotation(pool: PgPool) {
    use std::sync::{Arc, Mutex};

    use axum::routing::get;
    use axum::{Json, Router};

    let (first, first_jwk) = Issuer::new("key-1");
    let (second, second_jwk) = Issuer::new("key-2");
    let served = Arc::new(Mutex::new(JwkSet {
        keys: vec![first_jwk],
    }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let jwks_uri = format!("{base}/oauth/v2/keys");
    let keys = served.clone();
    let app = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(move || {
                let jwks_uri = jwks_uri.clone();
                async move { Json(json!({ "jwks_uri": jwks_uri })) }
            }),
        )
        .route(
            "/oauth/v2/keys",
            get(move || {
                let set = keys.lock().unwrap().clone();
                async move { Json(set) }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let config = AuthConfig {
        issuer: base.clone(),
        ..config()
    };
    let verifier = JwtVerifier::with_min_refresh(&config, std::time::Duration::ZERO);
    let auth = Authenticator::with_verifier(verifier, Db::from_pool(pool));
    let mut token_claims = claims("rotating");
    token_claims["iss"] = json!(base);

    auth.authenticate(&first.sign(token_claims.clone()))
        .await
        .unwrap();
    // The issuer rotates to a new key: an unknown kid triggers a refresh.
    served.lock().unwrap().keys = vec![second_jwk];
    auth.authenticate(&second.sign(token_claims)).await.unwrap();
}

/// Zitadel's access tokens carry no profile and no `amr`: the browser sends
/// its ID token beside them, and the server reads both from it.
#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn id_token_fills_profile_and_second_factor(pool: PgPool) {
    let (auth, issuer, _) = setup(pool);
    let access = |sub: &str| {
        issuer.sign(json!({
            "iss": ISSUER, "aud": [AUDIENCE, WEB_CLIENT], "sub": sub, "exp": now() + 300,
            "iat": now(), "client_id": WEB_CLIENT,
            "urn:zitadel:iam:org:project:roles": {"admin": {"org": "texink"}},
        }))
    };
    let id_token = |sub: &str, aud: &str| {
        issuer.sign(json!({
            "iss": ISSUER, "aud": [aud], "sub": sub, "exp": now() + 300, "iat": now(),
            "email": "grace@example.com", "email_verified": true, "name": "Grace Hopper",
            "amr": ["pwd", "otp", "mfa"],
        }))
    };

    // Without an ID token: no profile yet, no second factor.
    let bare = auth.authenticate(&access("zitadel-7")).await.unwrap();
    assert_eq!(bare.user.email, "");
    assert!(bare.require_admin().is_err());

    let full = auth
        .authenticate_with_id_token(
            &access("zitadel-7"),
            Some(&id_token("zitadel-7", WEB_CLIENT)),
        )
        .await
        .unwrap();
    assert_eq!(full.user.email, "grace@example.com");
    assert!(full.user.email_verified);
    assert_eq!(full.user.display_name, "Grace Hopper");
    full.require_admin().unwrap();

    // A later request without it (a socket) keeps the stored profile.
    let later = auth.authenticate(&access("zitadel-7")).await.unwrap();
    assert_eq!(later.user.email, "grace@example.com");
    assert_eq!(later.user.display_name, "Grace Hopper");

    // Another user's ID token, or one issued to another client, is ignored.
    for foreign in [
        id_token("someone-else", WEB_CLIENT),
        id_token("zitadel-8", "other-client"),
    ] {
        let p = auth
            .authenticate_with_id_token(&access("zitadel-8"), Some(&foreign))
            .await
            .unwrap();
        assert_eq!(p.user.email, "");
        assert!(p.require_admin().is_err());
    }
}
