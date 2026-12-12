#![allow(clippy::unwrap_used)]
//! The TeX Live package catalog: import, search, lookup by file.

mod common;

use axum::http::StatusCode;
use common::TestApp;
use sqlx::PgPool;
use texink_db::tex_packages::NewTexPackage;

async fn load_fixture(app: &TestApp) {
    let text = include_str!("../../texlive/tests/fixtures/sample.tlpdb");
    let packages = texink_texlive::parse_tlpdb(text.as_bytes()).unwrap();
    let rows: Vec<_> = packages
        .iter()
        .map(|p| NewTexPackage {
            name: &p.name,
            title: &p.title,
            description: &p.description,
            topics: &p.topics,
            license: p.license.as_deref(),
            version: p.version.as_deref(),
            ctan: p.ctan.as_deref(),
            provides: &p.provides,
        })
        .collect();
    assert_eq!(app.db.tex_packages().replace_all(&rows).await.unwrap(), 3);
    // Importing again replaces, it does not duplicate.
    assert_eq!(app.db.tex_packages().replace_all(&rows).await.unwrap(), 3);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn packages_are_searched_and_looked_up(pool: PgPool) {
    let app = TestApp::new(pool);
    load_fixture(&app).await;
    let token = app.login("ada");

    // Name prefix.
    let (status, found) = app.get("/api/v1/tex-packages?q=tikz", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(found[0]["name"], "tikz-cd");
    assert_eq!(found[0]["provides"][0], "tikz-cd.sty");

    // A \usepackage name provided by a package with another name.
    let (_, found) = app.get("/api/v1/tex-packages?q=amscd", Some(&token)).await;
    assert_eq!(found[0]["name"], "amsmath");

    // The start of a \usepackage name provided by a package with another name.
    let (_, found) = app.get("/api/v1/tex-packages?q=amsc", Some(&token)).await;
    assert_eq!(found[0]["name"], "amsmath");

    // Words from the description.
    let (_, found) = app
        .get("/api/v1/tex-packages?q=page%20margins", Some(&token))
        .await;
    assert_eq!(found[0]["name"], "geometry");

    // Nothing for an empty query or gibberish.
    let (_, found) = app.get("/api/v1/tex-packages?q=%20", Some(&token)).await;
    assert_eq!(found.as_array().unwrap().len(), 0);
    let (_, found) = app.get("/api/v1/tex-packages?q=zzqqxx", Some(&token)).await;
    assert_eq!(found.as_array().unwrap().len(), 0);

    // Which package provides a missing file.
    let (_, found) = app
        .get(
            "/api/v1/tex-packages/providing?file=amsxtra.sty",
            Some(&token),
        )
        .await;
    assert_eq!(found[0]["name"], "amsmath");

    let (status, one) = app.get("/api/v1/tex-packages/geometry", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(one["description"].as_str().unwrap().len() > 20);
    let (status, _) = app.get("/api/v1/tex-packages/nope", Some(&token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Signed-in users only.
    let (status, _) = app.get("/api/v1/tex-packages?q=tikz", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
