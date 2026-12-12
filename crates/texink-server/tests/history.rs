#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Project history: automatic versions with their authors, labels, changes
//! and diffs, restoring a file and the whole project, version zips, the
//! activity feed, permissions and the plan's history depth.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::collab_client::{
    Client, collab_token, new_doc, new_project, start, stored_text, user_id,
};
use serde_json::json;
use sqlx::PgPool;
use texink_db::projects::DbRole;

async fn wait_stored(
    app: &common::TestApp,
    token: &str,
    project: uuid::Uuid,
    doc: uuid::Uuid,
    want: &str,
) {
    for _ in 0..100 {
        if stored_text(app, token, project, doc).await == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the text never became {want:?}");
}

/// Makes every pending edit look old enough for an automatic version.
async fn age_pending(pool: &PgPool) {
    sqlx::query(
        "UPDATE history_pending SET first_at = now() - interval '1 hour', last_at = now() - interval '1 hour'",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn versions_are_saved_compared_and_restored(pool: PgPool) {
    let (app, addr) = start(pool.clone()).await;
    let owner = app.login("olga");
    let viewer = app.login("vic");
    let stranger = app.login("sam");
    let project = new_project(&app, &owner).await;
    let doc = new_doc(&app, &owner, project, "main.tex", "Hello\n").await;
    let owner_id = user_id(&app, &owner).await;
    let viewer_id = user_id(&app, &viewer).await;
    app.db
        .projects()
        .upsert_member(project, viewer_id, DbRole::Viewer)
        .await
        .unwrap();
    let base = format!("/api/v1/projects/{project}/history");

    // The new project has its first version.
    let (status, page) = app.get(&format!("{base}/versions"), Some(&owner)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["versions"][0]["number"], 1);
    assert_eq!(page["versions"][0]["kind"], "import");
    assert_eq!(page["history_days"], 7);
    let (status, _) = app.get(&format!("{base}/versions"), Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Typing is recorded with its author; an automatic version follows once
    // the project is idle.
    let (_, collab) = collab_token(&app, &owner, project).await;
    let mut client = Client::connect(addr, collab["token"].as_str().unwrap()).await;
    client.until(Client::synced_once).await;
    client.insert(doc, 5, " world").await;
    wait_stored(&app, &owner, project, doc, "Hello world\n").await;
    for _ in 0..50 {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM history_pending")
            .fetch_one(&pool)
            .await
            .unwrap();
        if n > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        texink_api::history::auto_save(&app.db, 10).await.unwrap(),
        0,
        "not idle yet"
    );
    age_pending(&pool).await;
    assert_eq!(
        texink_api::history::auto_save(&app.db, 10).await.unwrap(),
        1
    );
    // Nothing changed since: no new version.
    app.db
        .history()
        .note_edit(project, &[owner_id])
        .await
        .unwrap();
    age_pending(&pool).await;
    assert_eq!(
        texink_api::history::auto_save(&app.db, 10).await.unwrap(),
        0
    );

    let (_, page) = app.get(&format!("{base}/versions"), Some(&viewer)).await;
    let auto = page["versions"][0].clone();
    assert_eq!(auto["number"], 2);
    assert_eq!(auto["kind"], "auto");
    assert_eq!(auto["authors"][0]["name"], "User olga");
    let auto_id = auto["id"].as_str().unwrap();

    // What changed in version 2 (the empty project was version 1), file by
    // file and line by line.
    let (status, changes) = app
        .get(&format!("{base}/versions/{auto_id}/changes"), Some(&viewer))
        .await;
    assert_eq!(status, StatusCode::OK, "{changes}");
    assert_eq!(changes["against_number"], 1);
    assert_eq!(
        changes["files"],
        json!([{"path": "main.tex", "status": "added", "text": true, "added": 1, "removed": 0}])
    );
    let (status, diff) = app
        .get(
            &format!("{base}/versions/{auto_id}/diff?path=main.tex"),
            Some(&viewer),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    let lines = &diff["hunks"][0]["lines"];
    assert_eq!(
        lines,
        &json!([{"op": "+", "old": null, "new": 1, "text": "Hello world"}])
    );

    // Labels: editors only, one short line.
    let (status, _) = app
        .post(
            &format!("{base}/versions"),
            Some(&viewer),
            json!({"label": "Mine"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .post(
            &format!("{base}/versions"),
            Some(&owner),
            json!({"label": "a\nb"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, labeled) = app
        .post(
            &format!("{base}/versions"),
            Some(&owner),
            json!({"label": "Submitted draft"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{labeled}");
    assert_eq!(labeled["number"], 3);
    assert_eq!(labeled["label"], "Submitted draft");
    let labeled_id = labeled["id"].as_str().unwrap().to_owned();
    let (status, renamed) = app
        .call(
            Method::PATCH,
            &format!("{base}/versions/{auto_id}"),
            Some(&owner),
            Some(json!({"label": "Morning"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["label"], "Morning");

    // More typing, a new file, then the file alone is restored live.
    client.insert(doc, 11, "!!!").await;
    wait_stored(&app, &owner, project, doc, "Hello world!!!\n").await;
    let extra = new_doc(&app, &owner, project, "extra.tex", "Extra\n").await;
    let (status, _) = app
        .post(
            &format!("{base}/versions/{labeled_id}/restore"),
            Some(&viewer),
            json!({"path": "main.tex"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, restored) = app
        .post(
            &format!("{base}/versions/{labeled_id}/restore"),
            Some(&owner),
            json!({"path": "main.tex"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["files"], json!(["main.tex"]));
    client.until(|c| c.text(doc) == "Hello world\n").await;
    assert_eq!(stored_text(&app, &owner, project, extra).await, "Extra\n");

    // The state before the restore and the restore itself are versions.
    let (_, page) = app.get(&format!("{base}/versions"), Some(&owner)).await;
    let numbers: Vec<i64> = page["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, vec![5, 4, 3, 2, 1]);
    assert_eq!(page["versions"][0]["kind"], "restore");
    assert_eq!(
        page["versions"][0]["label"],
        "Restored main.tex from version 3"
    );
    let before_restore = page["versions"][1]["id"].as_str().unwrap().to_owned();
    let (_, changes) = app
        .get(
            &format!("{base}/versions/{labeled_id}/changes?against=current"),
            Some(&owner),
        )
        .await;
    assert_eq!(changes["files"][0]["path"], "extra.tex");
    assert_eq!(changes["files"][0]["status"], "added");

    // The whole project: extra.tex goes, and comes back from version 4.
    let (status, restored) = app
        .post(
            &format!("{base}/versions/{labeled_id}/restore"),
            Some(&owner),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["files"], json!(["extra.tex"]));
    let (_, files) = app
        .get(&format!("/api/v1/projects/{project}/files"), Some(&owner))
        .await;
    assert!(!files.to_string().contains("extra.tex"), "{files}");
    let (status, restored) = app
        .post(
            &format!("{base}/versions/{before_restore}/restore"),
            Some(&owner),
            json!({"path": "extra.tex"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    let (_, files) = app
        .get(&format!("/api/v1/projects/{project}/files"), Some(&owner))
        .await;
    assert!(files.to_string().contains("extra.tex"), "{files}");

    // A version downloads as a zip.
    let (status, body) = app
        .get(
            &format!("{base}/versions/{labeled_id}/download"),
            Some(&viewer),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.as_str().unwrap_or_default().starts_with("PK"));

    // The activity feed tells the story, newest first.
    let (status, feed) = app.get(&format!("{base}/events"), Some(&viewer)).await;
    assert_eq!(status, StatusCode::OK);
    let kinds: Vec<&str> = feed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "version.restored",
            "version.restored",
            "version.restored",
            "file.created",
            "version.labeled",
            "version.labeled",
            "file.created",
        ]
    );
    assert_eq!(feed["events"][3]["user"]["name"], "User olga");
    assert_eq!(
        feed["events"][3]["data"],
        json!({"name": "extra.tex", "kind": "doc"})
    );

    // The free plan shows a week of history.
    sqlx::query(
        "UPDATE project_versions SET created_at = now() - interval '30 days' WHERE number = 1",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, page) = app.get(&format!("{base}/versions"), Some(&owner)).await;
    assert!(
        page["versions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["number"] != 1)
    );
    let first: String = sqlx::query_scalar(
        "SELECT id::text FROM project_versions WHERE number = 1 AND project_id = $1",
    )
    .bind(project)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, _) = app
        .get(&format!("{base}/versions/{first}"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn versions_keep_their_blobs_alive(pool: PgPool) {
    let (app, _) = start(pool.clone()).await;
    let owner = app.login("olga");
    let project = new_project(&app, &owner).await;
    let sha = "a".repeat(64);
    let user = user_id(&app, &owner).await;
    let file = texink_contracts::new_id();
    app.db
        .files()
        .create(
            file,
            project,
            None,
            "logo.png",
            user,
            texink_db::files::NewEntry::File {
                sha256: &sha,
                size: 3,
            },
        )
        .await
        .unwrap();
    let count = || async {
        sqlx::query_scalar::<_, i32>("SELECT refcount FROM blobs WHERE sha256 = $1")
            .bind("a".repeat(64))
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(count().await, 1);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/history/versions"),
            Some(&owner),
            json!({"label": "With logo"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(count().await, 2);
    app.db.files().delete(project, file).await.unwrap();
    assert_eq!(count().await, 1, "the version still holds the blob");
    app.db.projects().delete(project).await.unwrap();
    assert_eq!(
        count().await,
        0,
        "deleting the project gives every reference back"
    );
}
