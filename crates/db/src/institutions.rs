//! Institutions: a team's verified email domains and their join policy,
//! requests to join, dismissed suggestions, and the team's identity
//! provider as configured in Zitadel.

use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone)]
pub struct TeamDomain {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub domain: String,
    pub token: String,
    pub policy: String,
    pub verified_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// A team that people with a given email domain may join.
#[derive(Debug, Clone)]
pub struct Suggestion {
    pub workspace_id: Uuid,
    pub team_name: String,
    pub policy: String,
    pub requested: bool,
}

#[derive(Debug, Clone)]
pub struct JoinRequest {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct IdentityProvider {
    pub workspace_id: Uuid,
    pub kind: String,
    pub name: String,
    pub issuer: Option<String>,
    pub client_id: Option<String>,
    pub metadata_url: Option<String>,
    pub zitadel_idp_id: String,
    pub created_at: OffsetDateTime,
}

pub struct NewIdentityProvider<'a> {
    pub workspace_id: Uuid,
    pub kind: &'a str,
    pub name: &'a str,
    pub issuer: Option<&'a str>,
    pub client_id: Option<&'a str>,
    pub metadata_url: Option<&'a str>,
    pub zitadel_idp_id: &'a str,
    pub created_by: Uuid,
}

pub struct Institutions<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Institutions<'_> {
    pub async fn domains(&self, workspace_id: Uuid) -> DbResult<Vec<TeamDomain>> {
        Ok(sqlx::query_as!(
            TeamDomain,
            "SELECT id, workspace_id, domain, token, policy, verified_at, created_at
             FROM team_domains WHERE workspace_id = $1 ORDER BY domain",
            workspace_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn domain(&self, workspace_id: Uuid, id: Uuid) -> DbResult<TeamDomain> {
        sqlx::query_as!(
            TeamDomain,
            "SELECT id, workspace_id, domain, token, policy, verified_at, created_at
             FROM team_domains WHERE workspace_id = $1 AND id = $2",
            workspace_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("domain"))
    }

    /// Adds a domain to verify. `Conflict` when another team verified it.
    pub async fn add_domain(
        &self,
        workspace_id: Uuid,
        domain: &str,
        token: &str,
        created_by: Uuid,
    ) -> DbResult<TeamDomain> {
        let taken = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM team_domains
                              WHERE domain = $1 AND verified_at IS NOT NULL) AS "taken!""#,
            domain
        )
        .fetch_one(self.pool)
        .await?;
        if taken {
            return Err(DbError::Conflict(
                "another team already verified this domain",
            ));
        }
        sqlx::query_as!(
            TeamDomain,
            "INSERT INTO team_domains (id, workspace_id, domain, token, created_by)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id, workspace_id, domain, token, policy, verified_at, created_at",
            new_id(),
            workspace_id,
            domain,
            token,
            created_by
        )
        .fetch_one(self.pool)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                DbError::Conflict("this domain is already listed")
            }
            _ => e.into(),
        })
    }

    pub async fn mark_verified(&self, id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE team_domains SET verified_at = now() WHERE id = $1 AND verified_at IS NULL",
            id
        )
        .execute(self.pool)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                DbError::Conflict("another team already verified this domain")
            }
            _ => e.into(),
        })?;
        Ok(())
    }

    pub async fn set_policy(&self, workspace_id: Uuid, id: Uuid, policy: &str) -> DbResult<()> {
        let updated = sqlx::query!(
            "UPDATE team_domains SET policy = $3 WHERE workspace_id = $1 AND id = $2",
            workspace_id,
            id,
            policy
        )
        .execute(self.pool)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(DbError::NotFound("domain"));
        }
        Ok(())
    }

    pub async fn delete_domain(&self, workspace_id: Uuid, id: Uuid) -> DbResult<()> {
        let deleted = sqlx::query!(
            "DELETE FROM team_domains WHERE workspace_id = $1 AND id = $2",
            workspace_id,
            id
        )
        .execute(self.pool)
        .await?;
        if deleted.rows_affected() == 0 {
            return Err(DbError::NotFound("domain"));
        }
        Ok(())
    }

    /// Teams with a verified `domain` whose policy suggests them, that the
    /// user is not in and did not dismiss.
    pub async fn suggestions(&self, user_id: Uuid, domain: &str) -> DbResult<Vec<Suggestion>> {
        Ok(sqlx::query_as!(
            Suggestion,
            r#"SELECT d.workspace_id, w.name AS team_name, d.policy,
                      EXISTS (SELECT 1 FROM team_join_requests r
                              WHERE r.workspace_id = d.workspace_id AND r.user_id = $1)
                        AS "requested!"
               FROM team_domains d JOIN workspaces w ON w.id = d.workspace_id
               WHERE d.domain = $2 AND d.verified_at IS NOT NULL AND d.policy <> 'off'
                 AND NOT EXISTS (SELECT 1 FROM workspace_members m
                                 WHERE m.workspace_id = d.workspace_id AND m.user_id = $1)
                 AND NOT EXISTS (SELECT 1 FROM team_suggestion_dismissals s
                                 WHERE s.workspace_id = d.workspace_id AND s.user_id = $1)
               ORDER BY w.name"#,
            user_id,
            domain
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn dismiss(&self, workspace_id: Uuid, user_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO team_suggestion_dismissals (workspace_id, user_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
            workspace_id,
            user_id
        )
        .execute(self.pool)
        .await?;
        sqlx::query!(
            "DELETE FROM team_join_requests WHERE workspace_id = $1 AND user_id = $2",
            workspace_id,
            user_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn request_to_join(&self, workspace_id: Uuid, user_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO team_join_requests (workspace_id, user_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
            workspace_id,
            user_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn join_requests(&self, workspace_id: Uuid) -> DbResult<Vec<JoinRequest>> {
        Ok(sqlx::query_as!(
            JoinRequest,
            "SELECT r.user_id, u.display_name AS name, u.email, r.created_at
             FROM team_join_requests r JOIN users u ON u.id = r.user_id
             WHERE r.workspace_id = $1 AND u.deleted_at IS NULL
             ORDER BY r.created_at",
            workspace_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Removes a request; `NotFound` when there was none.
    pub async fn take_request(&self, workspace_id: Uuid, user_id: Uuid) -> DbResult<()> {
        let deleted = sqlx::query!(
            "DELETE FROM team_join_requests WHERE workspace_id = $1 AND user_id = $2",
            workspace_id,
            user_id
        )
        .execute(self.pool)
        .await?;
        if deleted.rows_affected() == 0 {
            return Err(DbError::NotFound("request"));
        }
        Ok(())
    }

    pub async fn identity_provider(
        &self,
        workspace_id: Uuid,
    ) -> DbResult<Option<IdentityProvider>> {
        Ok(sqlx::query_as!(
            IdentityProvider,
            "SELECT workspace_id, kind, name, issuer, client_id, metadata_url, zitadel_idp_id,
                    created_at
             FROM team_identity_providers WHERE workspace_id = $1",
            workspace_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn save_identity_provider(&self, new: NewIdentityProvider<'_>) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO team_identity_providers
               (workspace_id, kind, name, issuer, client_id, metadata_url, zitadel_idp_id,
                created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (workspace_id) DO UPDATE
               SET kind = EXCLUDED.kind, name = EXCLUDED.name, issuer = EXCLUDED.issuer,
                   client_id = EXCLUDED.client_id, metadata_url = EXCLUDED.metadata_url,
                   zitadel_idp_id = EXCLUDED.zitadel_idp_id, created_by = EXCLUDED.created_by,
                   created_at = now()",
            new.workspace_id,
            new.kind,
            new.name,
            new.issuer,
            new.client_id,
            new.metadata_url,
            new.zitadel_idp_id,
            new.created_by
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_identity_provider(&self, workspace_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "DELETE FROM team_identity_providers WHERE workspace_id = $1",
            workspace_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// The Zitadel organization to sign in with for an email domain: the
    /// team that verified it and set up its own identity provider.
    pub async fn sign_in_org(&self, domain: &str) -> DbResult<Option<(String, String)>> {
        Ok(sqlx::query!(
            r#"SELECT w.zitadel_org_id AS "org!", w.name
               FROM team_domains d
               JOIN workspaces w ON w.id = d.workspace_id
               JOIN team_identity_providers i ON i.workspace_id = d.workspace_id
               WHERE d.domain = $1 AND d.verified_at IS NOT NULL
                 AND w.zitadel_org_id IS NOT NULL"#,
            domain
        )
        .fetch_optional(self.pool)
        .await?
        .map(|r| (r.org, r.name)))
    }
}
