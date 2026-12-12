#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Several servers on one database: one owns each live document through a
//! lease, the others relay their sockets to it, and ownership moves when
//! the owner stops or loses its lease.

mod common;

use std::time::Duration;

use common::collab_client::*;
use sqlx::PgPool;
use texink_collab::protocol;
use texink_db::projects::DbRole;
use uuid::Uuid;

async fn lease_owner_address(pool: &PgPool, project: Uuid) -> Option<String> {
    sqlx::query_scalar("SELECT address FROM collab_leases WHERE project_id = $1")
        .bind(project)
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn sockets_on_other_servers_are_relayed_to_the_owner(pool: PgPool) {
    let (one, addr_one) = start(pool.clone()).await;
    let (two, addr_two) = start(pool.clone()).await;
    let alice = one.login("alice");
    let bob = one.login("bob");
    let bob_id = user_id(&one, &bob).await;
    let project = new_project(&one, &alice).await;
    let doc = new_doc(&one, &alice, project, "main.tex", "Shared").await;
    one.db
        .projects()
        .upsert_member(project, bob_id, DbRole::Editor)
        .await
        .unwrap();

    let (_, token) = collab_token(&one, &alice, project).await;
    let mut a = Client::connect(addr_one, token["token"].as_str().unwrap()).await;
    // Each test server has its own sign-in keys; collab tokens share the
    // server secret.
    assert_eq!(
        lease_owner_address(&pool, project).await.unwrap(),
        format!("http://{addr_one}")
    );
    // Bob reaches server two, which relays him to server one.
    let (_, token) = collab_token(&two, &two.login("bob"), project).await;
    let mut b = Client::connect(addr_two, token["token"].as_str().unwrap()).await;
    assert_eq!(b.text(doc), "Shared");
    assert_eq!(b.last_event("hello").unwrap()["role"], "editor");
    assert_eq!(two.state.hub().documents(), 0, "server two holds no copy");

    b.insert(doc, 6, " text").await;
    a.until(|c| c.text(doc) == "Shared text").await;
    a.insert(doc, 0, "Our ").await;
    b.until(|c| c.text(doc) == "Our Shared text").await;
    b.set_presence(222, 1, r#"{"name":"Bob"}"#).await;
    a.until(|c| c.presence.contains_key(&222)).await;

    // Access is enforced by the owner, through the relay too.
    one.db
        .projects()
        .remove_member(project, bob_id)
        .await
        .unwrap();
    assert_eq!(b.closed().await, Some(protocol::close::FORBIDDEN));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn ownership_moves_when_the_owner_stops(pool: PgPool) {
    let (one, addr_one) = start(pool.clone()).await;
    let (two, addr_two) = start(pool.clone()).await;
    let alice = one.login("alice");
    let project = new_project(&one, &alice).await;
    let doc = new_doc(&one, &alice, project, "main.tex", "").await;

    let (_, token) = collab_token(&one, &alice, project).await;
    let mut a = Client::connect(addr_one, token["token"].as_str().unwrap()).await;
    let (_, token) = collab_token(&two, &two.login("alice"), project).await;
    let mut b = Client::connect(addr_two, token["token"].as_str().unwrap()).await;
    a.insert(doc, 0, "before restart").await;
    b.until(|c| c.text(doc) == "before restart").await;

    // Server one shuts down: it saves, releases the lease and both sockets
    // (direct and relayed) are told the server is restarting.
    one.state.hub().shutdown().await;
    assert_eq!(a.closed().await, Some(protocol::close::RESTART));
    assert_eq!(b.closed().await, Some(protocol::close::RESTART));
    assert_eq!(lease_owner_address(&pool, project).await, None);

    // Reconnecting through server two makes it the owner.
    let (_, token) = collab_token(&two, &two.login("alice"), project).await;
    let mut b = Client::connect(addr_two, token["token"].as_str().unwrap()).await;
    assert_eq!(b.text(doc), "before restart");
    assert_eq!(
        lease_owner_address(&pool, project).await.unwrap(),
        format!("http://{addr_two}")
    );
    b.insert(doc, 0, "after: ").await;
    assert_eq!(two.state.hub().documents(), 1);
    drop(b);
    for _ in 0..100 {
        if stored_text(&two, &two.login("alice"), project, doc).await == "after: before restart" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("edit on the new owner was not saved");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_crashed_owners_lease_expires(pool: PgPool) {
    let (one, addr_one) = start(pool.clone()).await;
    let alice = one.login("alice");
    let project = new_project(&one, &alice).await;
    let doc = new_doc(&one, &alice, project, "main.tex", "kept").await;

    // A server that died while owning the document: nothing answers at its
    // address. Sockets are told to retry until the lease runs out.
    sqlx::query(
        "INSERT INTO collab_leases (project_id, owner, address, expires_at)
         VALUES ($1, 'collab:dead', 'http://127.0.0.1:9', now() + interval '600 ms')",
    )
    .bind(project)
    .execute(&pool)
    .await
    .unwrap();
    let (_, token) = collab_token(&one, &alice, project).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr_one}/collab?token={}",
        token["token"].as_str().unwrap()
    ))
    .await
    .unwrap();
    use futures_util::StreamExt;
    let closed = tokio::time::timeout(WAIT, ws.next()).await.unwrap();
    let Some(Ok(tokio_tungstenite::tungstenite::Message::Close(Some(frame)))) = closed else {
        panic!("expected a close, got {closed:?}");
    };
    assert_eq!(u16::from(frame.code), protocol::close::TRY_AGAIN);

    tokio::time::sleep(Duration::from_millis(700)).await;
    let (_, token) = collab_token(&one, &alice, project).await;
    let a = Client::connect(addr_one, token["token"].as_str().unwrap()).await;
    assert_eq!(a.text(doc), "kept");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn an_owner_that_loses_its_lease_sends_sockets_away(pool: PgPool) {
    let (one, addr_one) = start(pool.clone()).await;
    let alice = one.login("alice");
    let project = new_project(&one, &alice).await;
    let doc = new_doc(&one, &alice, project, "main.tex", "").await;
    let (_, token) = collab_token(&one, &alice, project).await;
    let mut a = Client::connect(addr_one, token["token"].as_str().unwrap()).await;
    a.insert(doc, 0, "written before the takeover").await;

    sqlx::query("UPDATE collab_leases SET owner = 'collab:other' WHERE project_id = $1")
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(a.closed().await, Some(protocol::close::TRY_AGAIN));
    // The edit was saved before the room let go.
    assert_eq!(
        stored_text(&one, &alice, project, doc).await,
        "written before the takeover"
    );
}
