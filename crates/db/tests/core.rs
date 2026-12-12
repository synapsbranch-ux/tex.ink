#![allow(clippy::unwrap_used)]
//! Integration tests against a real PostgreSQL. `#[sqlx::test]` creates a
//! fresh database per test from `DATABASE_URL` and applies the migrations.

use sqlx::PgPool;
use texink_db::Db;
use texink_db::users::IdentityClaims;

fn claims(subject: &str) -> IdentityClaims {
    IdentityClaims {
        subject: subject.into(),
        email: format!("{subject}@example.com"),
        email_verified: true,
        display_name: "Ada".into(),
        avatar_url: None,
        issued_at: None,
    }
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn first_request_creates_user_and_personal_workspace(pool: PgPool) {
    let db = Db::from_pool(pool);
    let user = db
        .users()
        .upsert_from_claims(&claims("sub-1"))
        .await
        .unwrap();
    let workspace = db.users().personal_workspace(user.id).await.unwrap();

    let mut renamed = claims("sub-1");
    renamed.display_name = "Ada L.".into();
    let again = db.users().upsert_from_claims(&renamed).await.unwrap();
    assert_eq!(again.id, user.id);
    assert_eq!(again.display_name, "Ada L.");
    assert_eq!(
        db.users().personal_workspace(user.id).await.unwrap(),
        workspace
    );
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn ban_and_unban(pool: PgPool) {
    let db = Db::from_pool(pool);
    let user = db
        .users()
        .upsert_from_claims(&claims("sub-2"))
        .await
        .unwrap();
    db.users().set_ban(user.id, Some("spam")).await.unwrap();
    assert!(db.users().by_id(user.id).await.unwrap().is_banned());
    db.users().set_ban(user.id, None).await.unwrap();
    assert!(!db.users().by_id(user.id).await.unwrap().is_banned());
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn plans_are_seeded_with_the_published_limits(pool: PgPool) {
    let db = Db::from_pool(pool);
    let free = db.plans().get("free").await.unwrap();
    assert_eq!(free.compile_timeout_secs, 20);
    assert_eq!(free.collaborators_per_project, Some(1));
    assert_eq!(free.storage_bytes, 500 * 1024 * 1024);
    assert!(!free.github_sync);
    let team = db.plans().get("team").await.unwrap();
    assert!(team.per_seat && team.team_features);
    let names: Vec<_> = db
        .plans()
        .list_public()
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.plan)
        .collect();
    assert_eq!(names, ["free", "pro", "max", "team"]);
}
