//! Sharing: members with their emails (for the owner), invitations, share
//! links and the sharing audit trail.

use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::projects::DbRole;
use crate::{DbError, DbResult};

/// A member as the owner sees them.
#[derive(Debug, Clone)]
pub struct MemberDetail {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    pub role: DbRole,
    pub joined_at: OffsetDateTime,
}

/// A pending invitation as the owner sees it.
#[derive(Debug, Clone)]
pub struct Invitation {
    pub id: Uuid,
    pub email: String,
    pub role: DbRole,
    pub invited_by: Option<String>,
    pub sent_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// An invitation as its recipient sees it.
#[derive(Debug, Clone)]
pub struct ReceivedInvitation {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project_name: String,
    pub email: String,
    pub role: DbRole,
    pub invited_by: Option<String>,
    pub expires_at: OffsetDateTime,
}

/// A share link and the project it opens.
#[derive(Debug, Clone)]
pub struct SharedLink {
    pub project_id: Uuid,
    pub project_name: String,
    pub owner_name: String,
    pub kind: String,
}

/// One row of the sharing audit trail, with names resolved.
#[derive(Debug, Clone)]
pub struct SharingEvent {
    pub id: Uuid,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub action: String,
    pub subject_user_id: Option<Uuid>,
    pub subject_name: Option<String>,
    pub subject_email: Option<String>,
    pub role: Option<DbRole>,
    pub detail: Option<String>,
    pub created_at: OffsetDateTime,
}

/// A new audit row.
#[derive(Debug, Default)]
pub struct NewEvent<'a> {
    pub project_id: Uuid,
    pub actor_id: Option<Uuid>,
    pub action: &'a str,
    pub subject_user_id: Option<Uuid>,
    pub subject_email: Option<&'a str>,
    pub role: Option<DbRole>,
    pub detail: Option<&'a str>,
}

pub struct Sharing<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Sharing<'_> {
    /// Members with their emails, owner first. Only for the owner's eyes.
    pub async fn members(&self, project_id: Uuid) -> DbResult<Vec<MemberDetail>> {
        Ok(sqlx::query_as!(
            MemberDetail,
            r#"SELECT m.user_id, u.display_name AS name, u.email,
                      m.role AS "role: DbRole", m.created_at AS joined_at
               FROM project_members m JOIN users u ON u.id = m.user_id
               WHERE m.project_id = $1 AND u.deleted_at IS NULL
               ORDER BY (m.role = 'owner') DESC, lower(u.display_name), m.user_id"#,
            project_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// (members other than the owner, pending invitations).
    pub async fn collaborator_count(&self, project_id: Uuid) -> DbResult<(i64, i64)> {
        let row = sqlx::query!(
            r#"SELECT
                 (SELECT count(*) FROM project_members
                  WHERE project_id = $1 AND role <> 'owner' AND NOT via_team) AS "members!",
                 (SELECT count(*) FROM project_invitations
                  WHERE project_id = $1 AND expires_at > now()) AS "pending!""#,
            project_id
        )
        .fetch_one(self.pool)
        .await?;
        Ok((row.members, row.pending))
    }

    pub async fn invitations(&self, project_id: Uuid) -> DbResult<Vec<Invitation>> {
        Ok(sqlx::query_as!(
            Invitation,
            r#"SELECT i.id, i.email, i.role AS "role: DbRole",
                      u.display_name AS "invited_by?", i.sent_at, i.expires_at
               FROM project_invitations i LEFT JOIN users u ON u.id = i.invited_by
               WHERE i.project_id = $1 ORDER BY i.created_at"#,
            project_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Records an invitation. `Conflict` when this address already has one.
    pub async fn create_invitation(
        &self,
        project_id: Uuid,
        email: &str,
        role: DbRole,
        token_hash: &[u8],
        invited_by: Uuid,
        expires_at: OffsetDateTime,
    ) -> DbResult<Uuid> {
        let id = new_id();
        let result = sqlx::query!(
            "INSERT INTO project_invitations
                 (id, project_id, email, role, token_hash, invited_by, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (project_id, lower(email)) DO NOTHING",
            id,
            project_id,
            email,
            role as DbRole,
            token_hash,
            invited_by,
            expires_at
        )
        .execute(self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::Conflict("this address is already invited"));
        }
        Ok(id)
    }

    /// Gives an invitation a new token and expiry, for a resend.
    pub async fn reissue_invitation(
        &self,
        project_id: Uuid,
        id: Uuid,
        token_hash: &[u8],
        expires_at: OffsetDateTime,
    ) -> DbResult<Invitation> {
        sqlx::query!(
            "UPDATE project_invitations
             SET token_hash = $3, expires_at = $4, sent_at = now()
             WHERE project_id = $1 AND id = $2",
            project_id,
            id,
            token_hash,
            expires_at
        )
        .execute(self.pool)
        .await?;
        self.invitations(project_id)
            .await?
            .into_iter()
            .find(|i| i.id == id)
            .ok_or(DbError::NotFound("invitation"))
    }

    /// Cancels an invitation and returns what it was.
    pub async fn delete_invitation(
        &self,
        project_id: Uuid,
        id: Uuid,
    ) -> DbResult<(String, DbRole)> {
        let row = sqlx::query!(
            r#"DELETE FROM project_invitations WHERE project_id = $1 AND id = $2
               RETURNING email, role AS "role: DbRole""#,
            project_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("invitation"))?;
        Ok((row.email, row.role))
    }

    /// The unexpired invitation behind an emailed token.
    pub async fn invitation_by_token(&self, token_hash: &[u8]) -> DbResult<ReceivedInvitation> {
        sqlx::query_as!(
            ReceivedInvitation,
            r#"SELECT i.id, i.project_id, p.name AS project_name, i.email,
                      i.role AS "role: DbRole", u.display_name AS "invited_by?", i.expires_at
               FROM project_invitations i
               JOIN projects p ON p.id = i.project_id
               LEFT JOIN users u ON u.id = i.invited_by
               WHERE i.token_hash = $1 AND i.expires_at > now()"#,
            token_hash
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("invitation"))
    }

    /// Unexpired invitations sent to an address, newest first.
    pub async fn invitations_for_email(&self, email: &str) -> DbResult<Vec<ReceivedInvitation>> {
        Ok(sqlx::query_as!(
            ReceivedInvitation,
            r#"SELECT i.id, i.project_id, p.name AS project_name, i.email,
                      i.role AS "role: DbRole", u.display_name AS "invited_by?", i.expires_at
               FROM project_invitations i
               JOIN projects p ON p.id = i.project_id
               LEFT JOIN users u ON u.id = i.invited_by
               WHERE lower(i.email) = lower($1) AND i.expires_at > now()
               ORDER BY i.created_at DESC"#,
            email
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Consumes an invitation and adds the user with its role. A member
    /// already there keeps the higher of the two roles.
    pub async fn accept_invitation(&self, id: Uuid, user_id: Uuid) -> DbResult<(Uuid, DbRole)> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query!(
            r#"DELETE FROM project_invitations WHERE id = $1 AND expires_at > now()
               RETURNING project_id, role AS "role: DbRole""#,
            id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("invitation"))?;
        let role = join(&mut tx, row.project_id, user_id, row.role).await?;
        tx.commit().await?;
        Ok((row.project_id, role))
    }

    /// Declines (deletes) an invitation addressed to `email`.
    pub async fn decline_invitation(&self, id: Uuid, email: &str) -> DbResult<Uuid> {
        sqlx::query_scalar!(
            "DELETE FROM project_invitations WHERE id = $1 AND lower(email) = lower($2)
             RETURNING project_id",
            id,
            email
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("invitation"))
    }

    /// Adds a member, keeping the higher role for someone already there.
    /// Returns the role they end up with.
    pub async fn join(&self, project_id: Uuid, user_id: Uuid, role: DbRole) -> DbResult<DbRole> {
        let mut tx = self.pool.begin().await?;
        let role = join(&mut tx, project_id, user_id, role).await?;
        tx.commit().await?;
        Ok(role)
    }

    /// The project's links as (kind, token).
    pub async fn links(&self, project_id: Uuid) -> DbResult<Vec<(String, String)>> {
        Ok(sqlx::query!(
            "SELECT kind, token FROM project_share_links WHERE project_id = $1",
            project_id
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.kind, r.token))
        .collect())
    }

    /// Turns a link on, or replaces its token.
    pub async fn set_link(
        &self,
        project_id: Uuid,
        kind: &str,
        token: &str,
        by: Uuid,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO project_share_links (project_id, kind, token, created_by)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (project_id, kind)
             DO UPDATE SET token = EXCLUDED.token, created_by = EXCLUDED.created_by,
                           created_at = now()",
            project_id,
            kind,
            token,
            by
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Turns a link off; false when it was already off.
    pub async fn delete_link(&self, project_id: Uuid, kind: &str) -> DbResult<bool> {
        Ok(sqlx::query!(
            "DELETE FROM project_share_links WHERE project_id = $1 AND kind = $2",
            project_id,
            kind
        )
        .execute(self.pool)
        .await?
        .rows_affected()
            > 0)
    }

    /// The link with this token, on a project that is not in its owner's
    /// trash.
    pub async fn link_by_token(&self, token: &str) -> DbResult<SharedLink> {
        sqlx::query_as!(
            SharedLink,
            r#"SELECT l.project_id, p.name AS project_name, o.display_name AS owner_name, l.kind
               FROM project_share_links l
               JOIN projects p ON p.id = l.project_id
               JOIN users o ON o.id = p.owner_id
               JOIN project_members m ON m.project_id = p.id AND m.user_id = p.owner_id
               WHERE l.token = $1 AND m.trashed_at IS NULL"#,
            token
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("link"))
    }

    pub async fn record(&self, event: NewEvent<'_>) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO sharing_events
                 (id, project_id, actor_id, action, subject_user_id, subject_email, role, detail)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            new_id(),
            event.project_id,
            event.actor_id,
            event.action,
            event.subject_user_id,
            event.subject_email,
            event.role as Option<DbRole>,
            event.detail,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// The most recent audit rows, newest first.
    pub async fn events(&self, project_id: Uuid, limit: i64) -> DbResult<Vec<SharingEvent>> {
        Ok(sqlx::query_as!(
            SharingEvent,
            r#"SELECT e.id, e.actor_id, a.display_name AS "actor_name?", e.action,
                      e.subject_user_id, s.display_name AS "subject_name?", e.subject_email,
                      e.role AS "role: DbRole", e.detail, e.created_at
               FROM sharing_events e
               LEFT JOIN users a ON a.id = e.actor_id
               LEFT JOIN users s ON s.id = e.subject_user_id
               WHERE e.project_id = $1
               ORDER BY e.created_at DESC, e.id DESC LIMIT $2"#,
            project_id,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }
}

async fn join(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    project_id: Uuid,
    user_id: Uuid,
    role: DbRole,
) -> DbResult<DbRole> {
    if role == DbRole::Owner {
        return Err(DbError::Conflict(
            "ownership changes only through a transfer",
        ));
    }
    Ok(sqlx::query_scalar!(
        r#"INSERT INTO project_members (project_id, user_id, role) VALUES ($1, $2, $3)
           ON CONFLICT (project_id, user_id)
           DO UPDATE SET role = GREATEST(project_members.role, EXCLUDED.role), via_team = false
           RETURNING role AS "role: DbRole""#,
        project_id,
        user_id,
        role as DbRole,
    )
    .fetch_one(&mut **tx)
    .await?)
}
