//! The TeX Live package catalog.

use serde::Serialize;
use sqlx::PgPool;

use crate::DbResult;

/// A package as the editor shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema, sqlx::FromRow)]
pub struct TexPackageInfo {
    /// TeX Live name, such as `tikz-cd`.
    pub name: String,
    pub title: String,
    pub description: String,
    pub topics: Vec<String>,
    pub license: Option<String>,
    pub version: Option<String>,
    /// CTAN path; the page is `https://ctan.org/pkg/<name>`.
    pub ctan: Option<String>,
    /// `.sty` and `.cls` files; `\usepackage{x}` loads `x.sty`.
    pub provides: Vec<String>,
}

/// A package to store (from `texink-texlive`).
pub struct NewTexPackage<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub description: &'a str,
    pub topics: &'a [String],
    pub license: Option<&'a str>,
    pub version: Option<&'a str>,
    pub ctan: Option<&'a str>,
    pub provides: &'a [String],
}

pub struct TexPackages<'a> {
    pub(crate) pool: &'a PgPool,
}

impl TexPackages<'_> {
    /// Replaces the whole catalog in one transaction.
    pub async fn replace_all(&self, packages: &[NewTexPackage<'_>]) -> DbResult<u64> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!("DELETE FROM tex_packages")
            .execute(&mut *tx)
            .await?;
        for chunk in packages.chunks(500) {
            let names: Vec<&str> = chunk.iter().map(|p| p.name).collect();
            let titles: Vec<&str> = chunk.iter().map(|p| p.title).collect();
            let descriptions: Vec<&str> = chunk.iter().map(|p| p.description).collect();
            // Arrays of arrays do not bind; send topics and files as one string each.
            let topics: Vec<String> = chunk.iter().map(|p| p.topics.join(" ")).collect();
            let licenses: Vec<Option<&str>> = chunk.iter().map(|p| p.license).collect();
            let versions: Vec<Option<&str>> = chunk.iter().map(|p| p.version).collect();
            let ctans: Vec<Option<&str>> = chunk.iter().map(|p| p.ctan).collect();
            let provides: Vec<String> = chunk.iter().map(|p| p.provides.join(" ")).collect();
            sqlx::query!(
                r#"INSERT INTO tex_packages (name, title, description, topics, license, version, ctan, provides)
                   SELECT n, t, d, coalesce(string_to_array(nullif(tp, ''), ' '), '{}'), l, v, c,
                          coalesce(string_to_array(nullif(pr, ''), ' '), '{}')
                   FROM unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::text[],
                               $7::text[], $8::text[]) AS x(n, t, d, tp, l, v, c, pr)
                   ON CONFLICT (name) DO NOTHING"#,
                &names as &[&str],
                &titles as &[&str],
                &descriptions as &[&str],
                &topics,
                &licenses as &[Option<&str>],
                &versions as &[Option<&str>],
                &ctans as &[Option<&str>],
                &provides,
            )
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query!(
            "INSERT INTO tex_package_files (file, package)
             SELECT DISTINCT unnest(provides), name FROM tex_packages
             ON CONFLICT DO NOTHING"
        )
        .execute(&mut *tx)
        .await?;
        let count = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM tex_packages"#)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(count as u64)
    }

    pub async fn count(&self) -> DbResult<i64> {
        Ok(
            sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM tex_packages"#)
                .fetch_one(self.pool)
                .await?,
        )
    }

    /// Search by name, by the `\usepackage` names it provides, and by its description.
    /// An exact name or `.sty` comes first, then names and `.sty` files starting
    /// with the query, then text relevance.
    pub async fn search(&self, query: &str, limit: i64) -> DbResult<Vec<TexPackageInfo>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = format!(
            "{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        Ok(sqlx::query_as!(
            TexPackageInfo,
            r#"SELECT name, title, description, topics, license, version, ctan, provides
               FROM tex_packages p
               WHERE name LIKE $2
                  OR $1 || '.sty' = ANY(provides)
                  OR EXISTS (SELECT 1 FROM tex_package_files f
                             WHERE f.package = p.name AND f.file LIKE $2 AND f.file LIKE '%.sty')
                  OR search @@ websearch_to_tsquery('english', $1)
               ORDER BY (name = $1 OR $1 || '.sty' = ANY(provides)) DESC,
                        (name LIKE $2 OR EXISTS (SELECT 1 FROM tex_package_files f
                             WHERE f.package = p.name AND f.file LIKE $2 AND f.file LIKE '%.sty')) DESC,
                        ts_rank(search, websearch_to_tsquery('english', $1)) DESC,
                        name
               LIMIT $3"#,
            q,
            prefix,
            limit.clamp(1, 100)
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn get(&self, name: &str) -> DbResult<Option<TexPackageInfo>> {
        Ok(sqlx::query_as!(
            TexPackageInfo,
            "SELECT name, title, description, topics, license, version, ctan, provides
             FROM tex_packages WHERE name = $1",
            name
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Packages that provide a file such as `tikz-cd.sty`.
    pub async fn providing(&self, file: &str) -> DbResult<Vec<TexPackageInfo>> {
        Ok(sqlx::query_as!(
            TexPackageInfo,
            "SELECT p.name, p.title, p.description, p.topics, p.license, p.version, p.ctan, p.provides
             FROM tex_package_files f JOIN tex_packages p ON p.name = f.package
             WHERE f.file = $1 ORDER BY p.name",
            file
        )
        .fetch_all(self.pool)
        .await?)
    }
}
