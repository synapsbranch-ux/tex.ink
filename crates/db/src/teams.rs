//! Teams: shared workspaces with members, roles, invitations, team-wide
//! project access, team templates, usage by member and the team audit
//! trail.
//!
//! Team-wide access is kept as ordinary `project_members` rows marked
//! `via_team`, so every route keeps checking membership in one place.
//! [`Teams::sync_access`] brings those rows in line with the team's members
//! and each project's `team_access`.

use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::projects::DbRole;
use crate::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, serde::Serialize, serde::Deserialize)]
#[sqlx(type_name = "workspace_role", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum TeamRole {
    Admin,
    Member,
}

#[derive(Debug, Clone)]
pub struct Team {
    pub id: Uuid,
    pub name: String,
    pub ai_enabled: bool,
    pub zitadel_org_id: Option<String>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct TeamMember {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    pub role: TeamRole,
    pub joined_at: OffsetDateTime,
    pub last_seen_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct TeamInvitation {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub team_name: String,
    pub email: String,
    pub role: TeamRole,
    pub invited_by: Option<String>,
    pub sent_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// What one member used in the team since `since`.
#[derive(Debug, Clone)]
pub struct MemberUsage {
    pub user_id: Uuid,
    pub name: String,
    pub projects: i64,
    pub storage_bytes: i64,
    pub ai_millicredits: i64,
    pub compiles: i64,
}

/// A team project, for the console and the templates list.
#[derive(Debug, Clone)]
pub struct TeamProject {
    pub id: Uuid,
    pub name: String,
    pub owner_name: String,
    pub team_access: Option<DbRole>,
    pub team_template: bool,
    pub archived: bool,
    pub trashed: bool,
    pub last_activity_at: OffsetDateTime,
}

/// One row of the team audit trail: sharing events of the team's projects
/// and the team's own events.
#[derive(Debug, Clone)]
pub struct AuditRow {
    pub created_at: OffsetDateTime,
    pub project: Option<String>,
    pub actor: Option<String>,
    pub action: String,
    pub subject: Option<String>,
    pub role: Option<String>,
    pub detail: Option<String>,
}

pub struct Teams<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Teams<'_> {
    /// Creates a team with `creator` as its first admin.
    pub async fn create(&self, name: &str, creator: Uuid) -> DbResult<Uuid> {
        let id = new_id();
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO workspaces (id, kind, name) VALUES ($1, 'team', $2)",
            id,
            name
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO workspace_members (workspace_id, user_id, role) VALUES ($1, $2, 'admin')",
            id,
            creator
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn set_org(&self, id: Uuid, org: &str) -> DbResult<()> {
        sqlx::query!(
            "UPDATE workspaces SET zitadel_org_id = $2 WHERE id = $1 AND kind = 'team'",
            id,
            org
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> DbResult<Team> {
        sqlx::query_as!(
            Team,
            r#"SELECT id, name, ai_enabled, zitadel_org_id, created_at
               FROM workspaces WHERE id = $1 AND kind = 'team'"#,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("team"))
    }

    pub async fn rename(&self, id: Uuid, name: &str) -> DbResult<()> {
        sqlx::query!(
            "UPDATE workspaces SET name = $2 WHERE id = $1 AND kind = 'team'",
            id,
            name
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// The user's role in the team, or `None` when they are not a member.
    pub async fn role_of(&self, id: Uuid, user_id: Uuid) -> DbResult<Option<TeamRole>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT m.role AS "role: TeamRole"
               FROM workspace_members m JOIN workspaces w ON w.id = m.workspace_id
               WHERE m.workspace_id = $1 AND m.user_id = $2 AND w.kind = 'team'"#,
            id,
            user_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Members, admins first, then by name.
    pub async fn members(&self, id: Uuid) -> DbResult<Vec<TeamMember>> {
        Ok(sqlx::query_as!(
            TeamMember,
            r#"SELECT m.user_id, u.display_name AS name, u.email, m.role AS "role: TeamRole",
                      m.created_at AS joined_at, u.last_seen_at
               FROM workspace_members m JOIN users u ON u.id = m.user_id
               WHERE m.workspace_id = $1 AND u.deleted_at IS NULL
               ORDER BY (m.role = 'admin') DESC, lower(u.display_name), m.user_id"#,
            id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn member_count(&self, id: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM workspace_members WHERE workspace_id = $1"#,
            id
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Changes a member's role. A team always keeps one admin.
    pub async fn set_role(&self, id: Uuid, user_id: Uuid, role: TeamRole) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query!(
            "UPDATE workspace_members SET role = $3 WHERE workspace_id = $1 AND user_id = $2",
            id,
            user_id,
            role as TeamRole
        )
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(DbError::NotFound("member"));
        }
        Self::keep_an_admin(&mut tx, id).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn keep_an_admin(tx: &mut sqlx::PgConnection, id: Uuid) -> DbResult<()> {
        let admins = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM workspace_members
               WHERE workspace_id = $1 AND role = 'admin'"#,
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        if admins == 0 {
            return Err(DbError::Conflict("a team needs at least one admin"));
        }
        Ok(())
    }

    /// Removes a member. The team projects they own pass to `heir`, and
    /// they lose access to every team project.
    pub async fn remove_member(&self, id: Uuid, user_id: Uuid, heir: Uuid) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let removed = sqlx::query!(
            "DELETE FROM workspace_members WHERE workspace_id = $1 AND user_id = $2",
            id,
            user_id
        )
        .execute(&mut *tx)
        .await?;
        if removed.rows_affected() == 0 {
            return Err(DbError::NotFound("member"));
        }
        Self::keep_an_admin(&mut tx, id).await?;
        // The leaver loses every team project; the heir becomes the owner
        // of the ones the leaver owned.
        sqlx::query!(
            "DELETE FROM project_members m USING projects p
             WHERE p.id = m.project_id AND p.workspace_id = $1 AND m.user_id = $2",
            id,
            user_id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            r#"INSERT INTO project_members (project_id, user_id, role)
               SELECT p.id, $3, 'owner' FROM projects p
               WHERE p.workspace_id = $1 AND p.owner_id = $2
               ON CONFLICT (project_id, user_id)
                 DO UPDATE SET role = 'owner', via_team = false"#,
            id,
            user_id,
            heir
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE projects SET owner_id = $3, updated_at = now()
             WHERE workspace_id = $1 AND owner_id = $2",
            id,
            user_id,
            heir
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Brings the `via_team` rows of the team's projects (or of one project)
    /// in line with the members and each project's `team_access`. A direct
    /// share is never replaced.
    pub async fn sync_access(
        &self,
        project_id: Option<Uuid>,
        workspace_id: Option<Uuid>,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            r#"DELETE FROM project_members m USING projects p
               WHERE p.id = m.project_id AND m.via_team
                 AND ($1::uuid IS NULL OR p.id = $1)
                 AND ($2::uuid IS NULL OR p.workspace_id = $2)
                 AND (p.team_access IS NULL
                      OR NOT EXISTS (SELECT 1 FROM workspace_members w
                                     WHERE w.workspace_id = p.workspace_id
                                       AND w.user_id = m.user_id))"#,
            project_id,
            workspace_id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            r#"INSERT INTO project_members (project_id, user_id, role, via_team)
               SELECT p.id, w.user_id, p.team_access, true
               FROM projects p
               JOIN workspaces ws ON ws.id = p.workspace_id AND ws.kind = 'team'
               JOIN workspace_members w ON w.workspace_id = p.workspace_id
               WHERE p.team_access IS NOT NULL
                 AND ($1::uuid IS NULL OR p.id = $1)
                 AND ($2::uuid IS NULL OR p.workspace_id = $2)
               ON CONFLICT (project_id, user_id) DO UPDATE SET role = EXCLUDED.role
               WHERE project_members.via_team AND project_members.role <> EXCLUDED.role"#,
            project_id,
            workspace_id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Sets what every team member may do with a team project.
    pub async fn set_team_access(&self, project_id: Uuid, access: Option<DbRole>) -> DbResult<()> {
        if access == Some(DbRole::Owner) {
            return Err(DbError::Conflict("team access cannot be ownership"));
        }
        sqlx::query!(
            "UPDATE projects SET team_access = $2, updated_at = now() WHERE id = $1",
            project_id,
            access as Option<DbRole>
        )
        .execute(self.pool)
        .await?;
        self.sync_access(Some(project_id), None).await
    }

    pub async fn set_template(&self, project_id: Uuid, on: bool) -> DbResult<()> {
        sqlx::query!(
            "UPDATE projects SET team_template = $2, updated_at = now() WHERE id = $1",
            project_id,
            on
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// The project's team settings: (workspace is a team, access, template).
    pub async fn project_settings(
        &self,
        project_id: Uuid,
    ) -> DbResult<(bool, Option<DbRole>, bool)> {
        let row = sqlx::query!(
            r#"SELECT (w.kind = 'team') AS "team!", p.team_access AS "access: DbRole",
                      p.team_template
               FROM projects p JOIN workspaces w ON w.id = p.workspace_id WHERE p.id = $1"#,
            project_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("project"))?;
        Ok((row.team, row.access, row.team_template))
    }

    /// Every project of the team, most recently active first. The archive
    /// and trash state is the owner's.
    pub async fn projects(&self, id: Uuid) -> DbResult<Vec<TeamProject>> {
        Ok(sqlx::query_as!(
            TeamProject,
            r#"SELECT p.id, p.name, u.display_name AS owner_name,
                      p.team_access AS "team_access: DbRole", p.team_template,
                      (m.archived_at IS NOT NULL) AS "archived!",
                      (m.trashed_at IS NOT NULL) AS "trashed!",
                      p.last_activity_at
               FROM projects p
               JOIN users u ON u.id = p.owner_id
               LEFT JOIN project_members m ON m.project_id = p.id AND m.user_id = p.owner_id
               WHERE p.workspace_id = $1
               ORDER BY p.last_activity_at DESC"#,
            id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Usage by member since `since`: projects owned, their storage, AI
    /// credits drawn from the team pool and compiles requested.
    pub async fn usage(&self, id: Uuid, since: OffsetDateTime) -> DbResult<Vec<MemberUsage>> {
        Ok(sqlx::query_as!(
            MemberUsage,
            r#"SELECT m.user_id, u.display_name AS name,
                 (SELECT count(*) FROM projects p
                  WHERE p.workspace_id = $1 AND p.owner_id = m.user_id) AS "projects!",
                 (SELECT COALESCE(sum(e.size), 0)::bigint FROM project_entries e
                  JOIN projects p ON p.id = e.project_id
                  WHERE p.workspace_id = $1 AND p.owner_id = m.user_id) AS "storage_bytes!",
                 (SELECT COALESCE(sum(a.millicredits), 0)::bigint FROM ai_usage a
                  WHERE a.workspace_id = $1 AND a.user_id = m.user_id
                    AND a.created_at >= $2) AS "ai_millicredits!",
                 (SELECT count(*) FROM compiles c
                  WHERE c.workspace_id = $1 AND c.requested_by = m.user_id
                    AND c.queued_at >= $2) AS "compiles!"
               FROM workspace_members m JOIN users u ON u.id = m.user_id
               WHERE m.workspace_id = $1
               ORDER BY lower(u.display_name), m.user_id"#,
            id,
            since
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn record(
        &self,
        id: Uuid,
        actor: Option<Uuid>,
        action: &str,
        subject_user: Option<Uuid>,
        subject_email: Option<&str>,
        detail: Option<&str>,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO team_events (id, workspace_id, actor_id, action, subject_user_id,
                                      subject_email, detail)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            new_id(),
            id,
            actor,
            action,
            subject_user,
            subject_email,
            detail
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// The sharing events of every team project and the team's own events,
    /// newest first.
    pub async fn audit(&self, id: Uuid, limit: i64) -> DbResult<Vec<AuditRow>> {
        Ok(sqlx::query_as!(
            AuditRow,
            r#"SELECT created_at AS "created_at!", project, actor, action AS "action!",
                      subject, role, detail
               FROM (
                 SELECT e.created_at, p.name AS project, a.display_name AS actor, e.action,
                        COALESCE(s.email, e.subject_email) AS subject, e.role::text AS role,
                        e.detail
                 FROM sharing_events e
                 JOIN projects p ON p.id = e.project_id
                 LEFT JOIN users a ON a.id = e.actor_id
                 LEFT JOIN users s ON s.id = e.subject_user_id
                 WHERE p.workspace_id = $1
                 UNION ALL
                 SELECT t.created_at, NULL, a.display_name, t.action,
                        COALESCE(s.email, t.subject_email), NULL, t.detail
                 FROM team_events t
                 LEFT JOIN users a ON a.id = t.actor_id
                 LEFT JOIN users s ON s.id = t.subject_user_id
                 WHERE t.workspace_id = $1
               ) rows
               ORDER BY created_at DESC
               LIMIT $2"#,
            id,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    // -- Invitations

    pub async fn invitations(&self, id: Uuid) -> DbResult<Vec<TeamInvitation>> {
        Ok(sqlx::query_as!(
            TeamInvitation,
            r#"SELECT i.id, i.workspace_id, w.name AS team_name, i.email,
                      i.role AS "role: TeamRole", u.display_name AS "invited_by?",
                      i.sent_at, i.expires_at
               FROM team_invitations i
               JOIN workspaces w ON w.id = i.workspace_id
               LEFT JOIN users u ON u.id = i.invited_by
               WHERE i.workspace_id = $1 AND i.expires_at > now()
               ORDER BY i.created_at"#,
            id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Records an invitation, replacing an older one to the same address.
    pub async fn create_invitation(
        &self,
        id: Uuid,
        email: &str,
        role: TeamRole,
        token_hash: &[u8],
        invited_by: Uuid,
        expires_at: OffsetDateTime,
    ) -> DbResult<Uuid> {
        Ok(sqlx::query_scalar!(
            r#"INSERT INTO team_invitations (id, workspace_id, email, role, token_hash,
                                             invited_by, expires_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               ON CONFLICT (workspace_id, lower(email)) DO UPDATE
                 SET role = EXCLUDED.role, token_hash = EXCLUDED.token_hash,
                     invited_by = EXCLUDED.invited_by, sent_at = now(),
                     expires_at = EXCLUDED.expires_at
               RETURNING id"#,
            new_id(),
            id,
            email,
            role as TeamRole,
            token_hash,
            invited_by,
            expires_at
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn delete_invitation(&self, id: Uuid, invitation: Uuid) -> DbResult<()> {
        let deleted = sqlx::query!(
            "DELETE FROM team_invitations WHERE id = $2 AND workspace_id = $1",
            id,
            invitation
        )
        .execute(self.pool)
        .await?;
        if deleted.rows_affected() == 0 {
            return Err(DbError::NotFound("invitation"));
        }
        Ok(())
    }

    pub async fn invitation_by_token(&self, token_hash: &[u8]) -> DbResult<TeamInvitation> {
        sqlx::query_as!(
            TeamInvitation,
            r#"SELECT i.id AS "id!", i.workspace_id AS "workspace_id!", w.name AS "team_name!",
                      i.email AS "email!", i.role AS "role!: TeamRole",
                      u.display_name AS "invited_by?",
                      i.sent_at AS "sent_at!", i.expires_at AS "expires_at!"
               FROM team_invitations i
               JOIN workspaces w ON w.id = i.workspace_id
               LEFT JOIN users u ON u.id = i.invited_by
               WHERE i.token_hash = $1 AND i.expires_at > now()"#,
            token_hash
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("invitation"))
    }

    pub async fn invitations_for_email(&self, email: &str) -> DbResult<Vec<TeamInvitation>> {
        Ok(sqlx::query_as!(
            TeamInvitation,
            r#"SELECT i.id, i.workspace_id, w.name AS team_name, i.email,
                      i.role AS "role: TeamRole", u.display_name AS "invited_by?",
                      i.sent_at, i.expires_at
               FROM team_invitations i
               JOIN workspaces w ON w.id = i.workspace_id
               LEFT JOIN users u ON u.id = i.invited_by
               WHERE lower(i.email) = lower($1) AND i.expires_at > now()
               ORDER BY i.created_at"#,
            email
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Joins the team with the invitation's role and gives the new member
    /// the team's projects. Someone already in the team keeps their role.
    pub async fn accept_invitation(
        &self,
        invitation: &TeamInvitation,
        user_id: Uuid,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let deleted = sqlx::query!("DELETE FROM team_invitations WHERE id = $1", invitation.id)
            .execute(&mut *tx)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(DbError::NotFound("invitation"));
        }
        sqlx::query!(
            "INSERT INTO workspace_members (workspace_id, user_id, role) VALUES ($1, $2, $3)
             ON CONFLICT (workspace_id, user_id) DO NOTHING",
            invitation.workspace_id,
            user_id,
            invitation.role as TeamRole
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.sync_access(None, Some(invitation.workspace_id)).await
    }

    pub async fn decline_invitation(&self, invitation: Uuid) -> DbResult<()> {
        sqlx::query!("DELETE FROM team_invitations WHERE id = $1", invitation)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Adds a member directly (tests and the admin console).
    pub async fn add_member(&self, id: Uuid, user_id: Uuid, role: TeamRole) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO workspace_members (workspace_id, user_id, role) VALUES ($1, $2, $3)
             ON CONFLICT (workspace_id, user_id) DO UPDATE SET role = EXCLUDED.role",
            id,
            user_id,
            role as TeamRole
        )
        .execute(self.pool)
        .await?;
        self.sync_access(None, Some(id)).await
    }
}
