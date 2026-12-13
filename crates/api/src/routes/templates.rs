//! The starter template gallery. Templates live in the repository's
//! `templates/` folder and are compiled into the binary, so the gallery
//! needs no database and no storage.

use std::sync::OnceLock;

use axum::extract::Path;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use include_dir::{Dir, include_dir};
use serde::{Deserialize, Serialize};
use texink_contracts::ApiError;
use utoipa::ToSchema;

use super::projects::CompilerName;
use crate::ApiContext;

static TEMPLATES_DIR: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../../templates");

/// How long browsers and CDNs may keep template thumbnails and previews.
/// They change only with a new release.
const ASSET_CACHE: &str = "public, max-age=86400";

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/templates", get(list_templates))
        .route("/templates/{slug}", get(get_template))
        .route("/templates/{slug}/thumbnail.png", get(template_thumbnail))
        .route("/templates/{slug}/preview.pdf", get(template_preview))
}

#[derive(Debug, Deserialize)]
struct Manifest {
    name: String,
    description: String,
    category: String,
    #[serde(default)]
    tags: Vec<String>,
    main: String,
    compiler: CompilerName,
}

#[derive(Debug, Deserialize)]
struct PreviewInfo {
    pages: u32,
}

/// One embedded template.
#[derive(Debug)]
pub struct Template {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    /// Path of the main document, relative to the project root.
    pub main: String,
    pub compiler: CompilerName,
    pub pages: u32,
    /// Project files: path segments and contents.
    pub files: Vec<(Vec<String>, &'static [u8])>,
    thumbnail: &'static [u8],
    preview: &'static [u8],
}

/// All templates, sorted by category then name. Templates that fail to
/// load are left out and logged; `catalog_loads_every_template` keeps that
/// from shipping.
pub fn catalog() -> &'static [Template] {
    static CATALOG: OnceLock<Vec<Template>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut list: Vec<Template> = TEMPLATES_DIR
            .dirs()
            .filter_map(|dir| match load(dir) {
                Ok(t) => Some(t),
                Err(error) => {
                    tracing::error!(template = %dir.path().display(), %error, "template skipped");
                    None
                }
            })
            .collect();
        list.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
        list
    })
}

pub fn find(slug: &str) -> Option<&'static Template> {
    catalog().iter().find(|t| t.slug == slug)
}

fn load(dir: &'static Dir<'static>) -> Result<Template, String> {
    let slug = dir
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("bad folder name")?
        .to_owned();
    let read = |name: &str| {
        dir.get_file(dir.path().join(name))
            .map(|f| f.contents())
            .ok_or_else(|| format!("missing {name}"))
    };
    let manifest: Manifest = std::str::from_utf8(read("template.toml")?)
        .map_err(|e| e.to_string())
        .and_then(|s| toml::from_str(s).map_err(|e| e.to_string()))?;
    let preview_info: PreviewInfo =
        serde_json::from_slice(read("preview.json")?).map_err(|e| e.to_string())?;
    let root = dir.path().join("files");
    let files_dir = dir.get_dir(&root).ok_or("missing files/")?;
    let mut files = Vec::new();
    collect_files(files_dir, &root, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if !files.iter().any(|(p, _)| p.join("/") == manifest.main) {
        return Err(format!("main document {} is missing", manifest.main));
    }
    Ok(Template {
        slug,
        name: manifest.name,
        description: manifest.description,
        category: manifest.category,
        tags: manifest.tags,
        main: manifest.main,
        compiler: manifest.compiler,
        pages: preview_info.pages,
        files,
        thumbnail: read("thumbnail.png")?,
        preview: read("preview.pdf")?,
    })
}

fn collect_files(
    dir: &'static Dir<'static>,
    root: &std::path::Path,
    out: &mut Vec<(Vec<String>, &'static [u8])>,
) -> Result<(), String> {
    for file in dir.files() {
        let rel = file.path().strip_prefix(root).map_err(|e| e.to_string())?;
        let segments = rel
            .iter()
            .map(|s| s.to_str().map(str::to_owned).ok_or("non-UTF-8 path"))
            .collect::<Result<Vec<_>, _>>()?;
        out.push((segments, file.contents()));
    }
    for sub in dir.dirs() {
        collect_files(sub, root, out)?;
    }
    Ok(())
}

/// A template as listed in the gallery.
#[derive(Debug, Serialize, ToSchema)]
pub struct TemplateInfo {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    pub compiler: CompilerName,
    /// Pages in the preview PDF.
    pub pages: u32,
    pub thumbnail_url: String,
    pub preview_url: String,
}

/// A template with the list of files it creates.
#[derive(Debug, Serialize, ToSchema)]
pub struct TemplateDetail {
    #[serde(flatten)]
    pub info: TemplateInfo,
    pub main: String,
    pub files: Vec<String>,
}

impl From<&Template> for TemplateInfo {
    fn from(t: &Template) -> Self {
        Self {
            slug: t.slug.clone(),
            name: t.name.clone(),
            description: t.description.clone(),
            category: t.category.clone(),
            tags: t.tags.clone(),
            compiler: t.compiler,
            pages: t.pages,
            thumbnail_url: format!("/api/v1/templates/{}/thumbnail.png", t.slug),
            preview_url: format!("/api/v1/templates/{}/preview.pdf", t.slug),
        }
    }
}

/// Lists the starter templates. Public: the landing site shows them too.
#[utoipa::path(get, path = "/api/v1/templates", tag = "templates",
    responses((status = 200, body = Vec<TemplateInfo>)))]
pub async fn list_templates() -> Json<Vec<TemplateInfo>> {
    Json(catalog().iter().map(TemplateInfo::from).collect())
}

#[utoipa::path(get, path = "/api/v1/templates/{slug}", tag = "templates",
    params(("slug" = String, Path)),
    responses((status = 200, body = TemplateDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_template(Path(slug): Path<String>) -> Result<Json<TemplateDetail>, ApiError> {
    let t = find(&slug).ok_or_else(|| ApiError::not_found("template"))?;
    Ok(Json(TemplateDetail {
        info: t.into(),
        main: t.main.clone(),
        files: t.files.iter().map(|(p, _)| p.join("/")).collect(),
    }))
}

/// The first-page thumbnail (PNG, 480 pixels wide).
#[utoipa::path(get, path = "/api/v1/templates/{slug}/thumbnail.png", tag = "templates",
    params(("slug" = String, Path)),
    responses((status = 200, content_type = "image/png"), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn template_thumbnail(Path(slug): Path<String>) -> Result<Response, ApiError> {
    let t = find(&slug).ok_or_else(|| ApiError::not_found("template"))?;
    Ok(asset("image/png", t.thumbnail))
}

/// The compiled template as a PDF.
#[utoipa::path(get, path = "/api/v1/templates/{slug}/preview.pdf", tag = "templates",
    params(("slug" = String, Path)),
    responses((status = 200, content_type = "application/pdf"), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn template_preview(Path(slug): Path<String>) -> Result<Response, ApiError> {
    let t = find(&slug).ok_or_else(|| ApiError::not_found("template"))?;
    Ok(asset("application/pdf", t.preview))
}

fn asset(content_type: &'static str, body: &'static [u8]) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, ASSET_CACHE),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn catalog_loads_every_template() {
        let folders = TEMPLATES_DIR.dirs().count();
        assert!(folders >= 9);
        assert_eq!(catalog().len(), folders);
        for t in catalog() {
            assert!(t.pages > 0, "{}", t.slug);
            assert!(t.thumbnail.starts_with(b"\x89PNG"), "{}", t.slug);
            assert!(t.preview.starts_with(b"%PDF"), "{}", t.slug);
        }
    }
}
