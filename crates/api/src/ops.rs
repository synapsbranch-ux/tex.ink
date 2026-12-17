//! Running the service: personal data exports and account deletion (GDPR),
//! maintenance mode and the public status page with its automatic checks.

use std::time::Duration;

use bytes::Bytes;
use serde::Serialize;
use serde_json::json;
use texink_contracts::ApiError;
use texink_db::ops::{CheckDay, Incident, LastCheck};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ApiContext;
use crate::crm::{Content, Kind, render};

/// Days an export archive stays downloadable.
pub const EXPORT_DAYS: i32 = 7;
/// Exports built per job run.
const EXPORTS_PER_RUN: usize = 3;

// ---- Personal data exports -------------------------------------------------------------

/// A name safe for a folder in a zip.
fn folder_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "project".into()
    } else {
        clean.chars().take(60).collect()
    }
}

const README: &str = "This archive holds a copy of the personal data TexInk keeps about you.

data/      one JSON file per kind of record (account, preferences, projects,
           comments, chat messages, assistant conversations, support
           conversations, billing records and more)
projects/  the files of every project you own, as in the editor

Projects other people own and shared with you are not included: ask them for
a copy, or download them from the editor.
";

/// Builds the archive for one export request and stores it.
async fn build_export(ctx: &ApiContext, user: Uuid) -> Result<(String, i64), ApiError> {
    let mut files: Vec<(String, Option<Vec<u8>>)> = vec![
        ("README.txt".into(), Some(README.as_bytes().to_vec())),
        ("data/".into(), None),
    ];
    for (name, value) in ctx.db.ops().personal_data(user).await? {
        let text = serde_json::to_vec_pretty(&value).map_err(ApiError::internal)?;
        files.push((format!("data/{name}.json"), Some(text)));
    }
    let owned: Vec<_> = ctx
        .db
        .projects()
        .list_for_member(user)
        .await?
        .into_iter()
        .filter(|p| p.owner_id == user)
        .collect();
    if !owned.is_empty() {
        files.push(("projects/".into(), None));
    }
    for project in owned {
        let short = &project.id.simple().to_string()[..8];
        let folder = format!("projects/{} ({short})", folder_name(&project.name));
        files.push((format!("{folder}/"), None));
        for (path, data) in crate::routes::imports::project_files(ctx, project.id).await? {
            files.push((format!("{folder}/{path}"), data));
        }
    }
    let zip = crate::routes::imports::zip_files(files).await?;
    let size = zip.len() as i64;
    let hash = ctx
        .storage
        .put(Bytes::from(zip))
        .await
        .map_err(ApiError::internal)?;
    Ok((hash.as_str().to_owned(), size))
}

/// Tells the person their export is ready.
async fn send_export_ready(ctx: &ApiContext, user: Uuid) -> Result<(), ApiError> {
    let person = ctx.db.users().by_id(user).await?;
    let token = ctx.db.crm().preferences(user).await?.unsubscribe_token;
    let email = render(
        &person.email,
        &person.display_name,
        &Content {
            subject: "Your TexInk data is ready",
            body: "Hello {name},\n\nThe copy of your data you asked for is ready. \
                   It includes your account details and the files of every project you own.\n\n\
                   The download stays available for 7 days.",
            button: "Download my data",
            path: "/account/privacy",
        },
        &ctx.public_url,
        Kind::Service,
        &token,
    );
    ctx.mailer.send(email).await.map_err(ApiError::internal)
}

/// Builds waiting exports. Returns how many were finished.
pub async fn build_exports(ctx: &ApiContext) -> Result<usize, ApiError> {
    let ops = ctx.db.ops();
    let mut done = 0;
    for _ in 0..EXPORTS_PER_RUN {
        let Some(request) = ops.claim_export().await? else {
            break;
        };
        let Some(user) = request.user_id else {
            continue;
        };
        match build_export(ctx, user).await {
            Ok((sha, size)) => {
                ops.finish_export(request.id, &sha, size, EXPORT_DAYS)
                    .await?;
                if let Err(error) = send_export_ready(ctx, user).await {
                    tracing::warn!(request = %request.id, ?error, "could not email the export link");
                }
                done += 1;
            }
            Err(error) => {
                tracing::warn!(request = %request.id, ?error, "personal data export failed");
                ops.set_privacy_status(
                    request.id,
                    "failed",
                    Some("The archive could not be built"),
                )
                .await?;
            }
        }
    }
    Ok(done)
}

/// Deletes export archives past their date.
pub async fn sweep_exports(ctx: &ApiContext) -> Result<usize, ApiError> {
    let ops = ctx.db.ops();
    let expired = ops.expired_exports().await?;
    let count = expired.len();
    for (id, sha) in expired {
        if let Ok(hash) = texink_storage::BlobHash::parse(&sha)
            && let Err(error) = ctx.storage.delete(&hash).await
            && !matches!(error, texink_storage::StorageError::NotFound)
        {
            tracing::warn!(%id, %error, "could not delete an export archive");
            continue;
        }
        ops.forget_export(id).await?;
    }
    Ok(count)
}

/// The archive of a finished export.
pub async fn export_archive(ctx: &ApiContext, sha: &str) -> Result<Bytes, ApiError> {
    let hash = texink_storage::BlobHash::parse(sha).map_err(ApiError::internal)?;
    ctx.storage.get(&hash).await.map_err(|e| match e {
        texink_storage::StorageError::NotFound => ApiError::not_found("export"),
        e => ApiError::internal(e),
    })
}

/// Deletes an account with the projects it owns and their stored outputs.
/// Returns how many projects went with it.
pub async fn delete_account(ctx: &ApiContext, user: Uuid) -> Result<usize, ApiError> {
    let owned = ctx.db.projects().owned_ids(user).await?;
    let outputs = ctx.db.compiles().stored_outputs(&owned).await?;
    let projects = ctx.db.users().delete_account(user).await?;
    crate::delete_outputs(ctx, outputs).await;
    tracing::info!(%user, projects = projects.len(), "account deleted");
    Ok(projects.len())
}

// ---- Maintenance mode ------------------------------------------------------------------

/// Maintenance mode as the console shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MaintenanceState {
    pub enabled: bool,
    pub message: String,
}

pub async fn maintenance_state(ctx: &ApiContext) -> Result<MaintenanceState, ApiError> {
    let v = ctx
        .db
        .ops()
        .setting(texink_auth::MAINTENANCE_KEY)
        .await?
        .unwrap_or_default();
    Ok(MaintenanceState {
        enabled: v["enabled"].as_bool().unwrap_or(false),
        message: v["message"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Turns maintenance mode on or off. While on, only operators can change
/// anything; everyone sees a banner with the message.
pub async fn set_maintenance(
    ctx: &ApiContext,
    enabled: bool,
    message: &str,
    by: Uuid,
    by_email: &str,
) -> Result<MaintenanceState, ApiError> {
    let ops = ctx.db.ops();
    let previous = ops
        .setting(texink_auth::MAINTENANCE_KEY)
        .await?
        .unwrap_or_default();
    if let Some(banner) = previous["banner_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
    {
        // Already ended by hand: nothing to do.
        let _ = ctx.db.admin().end_banner(banner).await;
    }
    let message = message.trim();
    let message = if message.is_empty() {
        "TexInk is under maintenance. You can read your projects; changes are paused for a few minutes."
    } else {
        message
    };
    let banner = if enabled {
        Some(
            ctx.db
                .admin()
                .create_banner(message, "critical", None, None, None, by_email)
                .await?,
        )
    } else {
        None
    };
    ops.set_setting(
        texink_auth::MAINTENANCE_KEY,
        &json!({ "enabled": enabled, "message": message, "banner_id": banner }),
        Some(by),
    )
    .await?;
    ctx.auth.forget_maintenance();
    if let Err(error) = ctx
        .db
        .notifications()
        .announce(None, &json!({ "type": "banner" }))
        .await
    {
        tracing::warn!(%error, "could not announce a banner change");
    }
    Ok(MaintenanceState {
        enabled,
        message: message.to_owned(),
    })
}

// ---- Status page -----------------------------------------------------------------------

/// The parts of the service the status page shows, in order.
pub const COMPONENTS: [(&str, &str); 4] = [
    ("app", "Editor and projects"),
    ("compile", "PDF compiles"),
    ("sign-in", "Sign-in"),
    ("assistant", "AI assistant"),
];

/// Runs the automatic checks and records them.
pub async fn run_checks(ctx: &ApiContext, http: &reqwest::Client) -> Result<(), ApiError> {
    let ops = ctx.db.ops();
    // Reaching here means the database answers.
    ops.record_check("app", true).await?;

    let (workers, oldest) = ops.compile_health().await?;
    ops.record_check("compile", workers > 0 && oldest.unwrap_or(0) < 120)
        .await?;

    let url = format!(
        "{}/.well-known/openid-configuration",
        ctx.client.issuer.trim_end_matches('/')
    );
    let sign_in = matches!(
        http.get(&url).timeout(Duration::from_secs(5)).send().await,
        Ok(r) if r.status().is_success()
    );
    ops.record_check("sign-in", sign_in).await?;

    if ctx.ai.client().configured() {
        ops.record_check("assistant", true).await?;
    }
    Ok(())
}

/// One day of a component on the status page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StatusDay {
    pub day: String,
    /// Share of checks that passed, 0 to 1; missing when nothing was checked.
    pub uptime: Option<f64>,
    /// Worst incident impact that day: `minor`, `major` or `maintenance`.
    pub incident: Option<String>,
}

/// A component on the status page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StatusComponent {
    pub key: String,
    pub name: String,
    /// `operational`, `degraded`, `outage` or `maintenance`.
    pub status: String,
    /// Share of checks that passed over the days shown, 0 to 1.
    pub uptime: Option<f64>,
    pub days: Vec<StatusDay>,
}

/// The public status page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StatusPage {
    /// `operational`, `degraded`, `outage` or `maintenance`.
    pub status: String,
    pub components: Vec<StatusComponent>,
    /// Incidents still open.
    pub active: Vec<Incident>,
    /// Incidents resolved in the last 14 days.
    pub recent: Vec<Incident>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

fn impact_status(impact: &str) -> &'static str {
    match impact {
        "major" => "outage",
        "maintenance" => "maintenance",
        _ => "degraded",
    }
}

fn rank(status: &str) -> u8 {
    match status {
        "outage" => 3,
        "degraded" => 2,
        "maintenance" => 1,
        _ => 0,
    }
}

/// Builds the status page from checks and incidents.
pub fn status_page(
    days: i32,
    checks: &[CheckDay],
    last: &[LastCheck],
    incidents: Vec<Incident>,
    maintenance: bool,
    now: OffsetDateTime,
) -> StatusPage {
    let today = now.date();
    let fmt = time::macros::format_description!("[year]-[month]-[day]");
    let (active, recent): (Vec<_>, Vec<_>) =
        incidents.into_iter().partition(|i| i.resolved_at.is_none());
    let recent: Vec<Incident> = recent
        .into_iter()
        .filter(|i| i.created_at > now - time::Duration::days(14))
        .collect();

    let mut components = Vec::new();
    for (key, name) in COMPONENTS {
        let mine: Vec<&CheckDay> = checks.iter().filter(|c| c.component == key).collect();
        let checked = !mine.is_empty() || last.iter().any(|l| l.component == key);
        if !checked && key == "assistant" {
            continue;
        }
        let affects =
            |i: &Incident| i.components.is_empty() || i.components.iter().any(|c| c == key);
        let mut status = "operational";
        for i in active.iter().filter(|i| affects(i)) {
            let s = impact_status(&i.impact);
            if rank(s) > rank(status) {
                status = s;
            }
        }
        if status == "operational"
            && let Some(l) = last.iter().find(|l| l.component == key)
            && l.failures_in_row >= 2
            && l.last_at > now - time::Duration::minutes(15)
        {
            status = "degraded";
        }
        if maintenance && rank(status) < rank("maintenance") {
            status = "maintenance";
        }
        let mut list = Vec::new();
        let (mut total, mut ok) = (0i64, 0i64);
        for back in (0..days).rev() {
            let day = today - time::Duration::days(back.into());
            let found = mine.iter().find(|c| c.day == day);
            if let Some(c) = found {
                total += i64::from(c.total);
                ok += i64::from(c.ok);
            }
            let mut worst: Option<&str> = None;
            for i in active.iter().chain(recent.iter()).filter(|i| affects(i)) {
                let start = i.created_at.date();
                let end = i.resolved_at.map_or(today, |r| r.date());
                if start <= day && day <= end {
                    let s = i.impact.as_str();
                    if worst.is_none_or(|w| rank(impact_status(s)) > rank(impact_status(w))) {
                        worst = Some(s);
                    }
                }
            }
            list.push(StatusDay {
                day: day.format(&fmt).unwrap_or_default(),
                uptime: found
                    .filter(|c| c.total > 0)
                    .map(|c| f64::from(c.ok) / f64::from(c.total)),
                incident: worst.map(str::to_owned),
            });
        }
        components.push(StatusComponent {
            key: key.into(),
            name: name.into(),
            status: status.into(),
            uptime: (total > 0).then(|| ok as f64 / total as f64),
            days: list,
        });
    }
    let overall = components
        .iter()
        .map(|c| c.status.as_str())
        .max_by_key(|s| rank(s))
        .unwrap_or("operational")
        .to_owned();
    StatusPage {
        status: overall,
        components,
        active,
        recent,
        updated_at: now,
    }
}

/// Loads and builds the status page.
pub async fn load_status_page(ctx: &ApiContext) -> Result<StatusPage, ApiError> {
    const DAYS: i32 = 90;
    let ops = ctx.db.ops();
    let checks = ops.check_days(DAYS).await?;
    let last = ops.last_checks().await?;
    let incidents = ops.incidents(DAYS).await?;
    let maintenance = ctx.auth.maintenance().await.is_some();
    Ok(status_page(
        DAYS,
        &checks,
        &last,
        incidents,
        maintenance,
        OffsetDateTime::now_utc(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incident(
        impact: &str,
        components: &[&str],
        resolved: bool,
        now: OffsetDateTime,
    ) -> Incident {
        Incident {
            id: Uuid::nil(),
            title: "t".into(),
            impact: impact.into(),
            status: if resolved {
                "resolved"
            } else {
                "investigating"
            }
            .into(),
            components: components.iter().map(|s| (*s).to_owned()).collect(),
            created_at: now - time::Duration::hours(1),
            resolved_at: resolved.then_some(now),
            updates: vec![],
        }
    }

    #[test]
    fn open_incidents_set_component_status() {
        let now = OffsetDateTime::now_utc();
        let page = status_page(
            3,
            &[],
            &[],
            vec![
                incident("major", &["compile"], false, now),
                incident("minor", &["app"], true, now),
            ],
            false,
            now,
        );
        assert_eq!(page.status, "outage");
        let compile = page.components.iter().find(|c| c.key == "compile").unwrap();
        assert_eq!(compile.status, "outage");
        assert_eq!(compile.days.len(), 3);
        assert_eq!(compile.days[2].incident.as_deref(), Some("major"));
        let app = page.components.iter().find(|c| c.key == "app").unwrap();
        assert_eq!(app.status, "operational");
        assert_eq!(app.days[2].incident.as_deref(), Some("minor"));
        assert_eq!(page.active.len(), 1);
        assert_eq!(page.recent.len(), 1);
        // Never checked: the assistant is left out.
        assert!(page.components.iter().all(|c| c.key != "assistant"));
    }

    #[test]
    fn a_failed_check_marks_degraded() {
        let now = OffsetDateTime::now_utc();
        let last = vec![LastCheck {
            component: "sign-in".into(),
            last_ok: false,
            failures_in_row: 2,
            last_at: now,
        }];
        let checks = vec![CheckDay {
            component: "sign-in".into(),
            day: now.date(),
            total: 4,
            ok: 3,
        }];
        let page = status_page(2, &checks, &last, vec![], false, now);
        let c = page.components.iter().find(|c| c.key == "sign-in").unwrap();
        assert_eq!(c.status, "degraded");
        assert_eq!(c.uptime, Some(0.75));
        assert_eq!(page.status, "degraded");

        // One failure alone (a worker still starting) is not enough.
        let once = vec![LastCheck {
            failures_in_row: 1,
            ..last[0].clone()
        }];
        let page = status_page(2, &checks, &once, vec![], false, now);
        assert_eq!(page.status, "operational");
    }
}
