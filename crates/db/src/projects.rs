//! Projects, members and workspaces.

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use texink_contracts::{ProjectRole, new_id};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "compiler", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Compiler {
    Pdflatex,
    Xelatex,
    Lualatex,
    Latex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "project_role", rename_all = "lowercase")]
pub enum DbRole {
    Viewer,
    Reviewer,
    Editor,
    Owner,
}

impl From<DbRole> for ProjectRole {
    fn from(r: DbRole) -> Self {
        match r {
            DbRole::Viewer => ProjectRole::Viewer,
            DbRole::Reviewer => ProjectRole::Reviewer,
            DbRole::Editor => ProjectRole::Editor,
            DbRole::Owner => ProjectRole::Owner,
        }
    }
}

impl From<ProjectRole> for DbRole {
    fn from(r: ProjectRole) -> Self {
        match r {
            ProjectRole::Viewer => DbRole::Viewer,
            ProjectRole::Reviewer => DbRole::Reviewer,
            ProjectRole::Editor => DbRole::Editor,
            ProjectRole::Owner => DbRole::Owner,
        }
    }
}

/// A person with access to a project, as other members see them.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct ProjectMember {
    pub user_id: Uuid,
    pub name: String,
    pub role: ProjectRole,
}

/// A project as one member sees it: their role and their own archive and
/// trash state.
#[derive(Debug, Clone)]
pub struct MemberProject {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub owner_id: Uuid,
    pub owner_name: String,
    pub name: String,
    pub compiler: Compiler,
    pub main_document_id: Option<Uuid>,
    pub spellcheck_language: String,
    pub role: DbRole,
    pub archived_at: Option<OffsetDateTime>,
    pub trashed_at: Option<OffsetDateTime>,
    pub last_activity_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

pub struct NewProject<'a> {
    pub workspace_id: Uuid,
    pub owner_id: Uuid,
    pub name: &'a str,
    pub compiler: Compiler,
}

#[derive(Debug, Default)]
pub struct ProjectChanges<'a> {
    pub name: Option<&'a str>,
    pub compiler: Option<Compiler>,
    pub spellcheck_language: Option<&'a str>,
    /// `Some(None)` clears the main document.
    pub main_document_id: Option<Option<Uuid>>,
}

pub struct Projects<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Projects<'_> {
    /// Everyone with access to the project, owner first, then by name.
    pub async fn members(&self, project_id: Uuid) -> DbResult<Vec<ProjectMember>> {
        let rows = sqlx::query!(
            r#"SELECT m.user_id, u.display_name, m.role AS "role: DbRole"
               FROM project_members m JOIN users u ON u.id = m.user_id
               WHERE m.project_id = $1 AND u.deleted_at IS NULL
               ORDER BY (m.role = 'owner') DESC, lower(u.display_name), m.user_id"#,
            project_id
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ProjectMember {
                user_id: r.user_id,
                name: r.display_name,
                role: r.role.into(),
            })
            .collect())
    }

    pub async fn create(&self, new: NewProject<'_>) -> DbResult<Uuid> {
        let id = new_id();
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO projects (id, workspace_id, owner_id, name, compiler)
             VALUES ($1, $2, $3, $4, $5)",
            id,
            new.workspace_id,
            new.owner_id,
            new.name,
            new.compiler as Compiler,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO project_members (project_id, user_id, role) VALUES ($1, $2, 'owner')",
            id,
            new.owner_id,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// The project as `user_id` sees it, or `NotFound` when they are not a
    /// member, so a stranger cannot learn that a project exists.
    pub async fn for_member(&self, project_id: Uuid, user_id: Uuid) -> DbResult<MemberProject> {
        sqlx::query_as!(
            MemberProject,
            r#"SELECT p.id, p.workspace_id, p.owner_id, o.display_name AS owner_name, p.name,
                      p.compiler AS "compiler: Compiler", p.main_document_id,
                      p.spellcheck_language, m.role AS "role: DbRole", m.archived_at,
                      m.trashed_at, p.last_activity_at, p.created_at
               FROM project_members m
               JOIN projects p ON p.id = m.project_id
               JOIN users o ON o.id = p.owner_id
               WHERE m.project_id = $1 AND m.user_id = $2"#,
            project_id,
            user_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("project"))
    }

    /// Every project `user_id` is a member of, most recently active first.
    pub async fn list_for_member(&self, user_id: Uuid) -> DbResult<Vec<MemberProject>> {
        Ok(sqlx::query_as!(
            MemberProject,
            r#"SELECT p.id, p.workspace_id, p.owner_id, o.display_name AS owner_name, p.name,
                      p.compiler AS "compiler: Compiler", p.main_document_id,
                      p.spellcheck_language, m.role AS "role: DbRole", m.archived_at,
                      m.trashed_at, p.last_activity_at, p.created_at
               FROM project_members m
               JOIN projects p ON p.id = m.project_id
               JOIN users o ON o.id = p.owner_id
               WHERE m.user_id = $1 ORDER BY p.last_activity_at DESC"#,
            user_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Projects the user owns or that sit in their personal workspace.
    pub async fn owned_ids(&self, user_id: Uuid) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT id FROM projects
               WHERE owner_id = $1
                  OR workspace_id IN (SELECT id FROM workspaces WHERE owner_id = $1)"#,
            user_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn count_owned(&self, user_id: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM projects WHERE owner_id = $1"#,
            user_id
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn update(&self, project_id: Uuid, changes: ProjectChanges<'_>) -> DbResult<()> {
        let (set_main, main) = match changes.main_document_id {
            Some(value) => (true, value),
            None => (false, None),
        };
        sqlx::query!(
            r#"UPDATE projects SET
                 name = COALESCE($2, name),
                 compiler = COALESCE($3, compiler),
                 spellcheck_language = COALESCE($4, spellcheck_language),
                 main_document_id = CASE WHEN $5 THEN $6 ELSE main_document_id END,
                 updated_at = now()
               WHERE id = $1"#,
            project_id,
            changes.name,
            changes.compiler as Option<Compiler>,
            changes.spellcheck_language,
            set_main,
            main,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_archived(&self, project_id: Uuid, user_id: Uuid, on: bool) -> DbResult<()> {
        sqlx::query!(
            "UPDATE project_members
             SET archived_at = CASE WHEN $3 THEN now() ELSE NULL END
             WHERE project_id = $1 AND user_id = $2",
            project_id,
            user_id,
            on
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_trashed(&self, project_id: Uuid, user_id: Uuid, on: bool) -> DbResult<()> {
        sqlx::query!(
            "UPDATE project_members
             SET trashed_at = CASE WHEN $3 THEN now() ELSE NULL END
             WHERE project_id = $1 AND user_id = $2",
            project_id,
            user_id,
            on
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete(&self, project_id: Uuid) -> DbResult<()> {
        sqlx::query!("DELETE FROM projects WHERE id = $1", project_id)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Adds a member or changes their role. The owner role is only given
    /// through [`Projects::transfer`].
    pub async fn upsert_member(
        &self,
        project_id: Uuid,
        user_id: Uuid,
        role: DbRole,
    ) -> DbResult<()> {
        if role == DbRole::Owner {
            return Err(DbError::Conflict(
                "ownership changes only through a transfer",
            ));
        }
        let result = sqlx::query!(
            "INSERT INTO project_members (project_id, user_id, role) VALUES ($1, $2, $3)
             ON CONFLICT (project_id, user_id) DO UPDATE SET role = EXCLUDED.role, via_team = false
             WHERE project_members.role <> 'owner'",
            project_id,
            user_id,
            role as DbRole,
        )
        .execute(self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::Conflict("the owner's role cannot be changed"));
        }
        Ok(())
    }

    /// Removes a non-owner member.
    pub async fn remove_member(&self, project_id: Uuid, user_id: Uuid) -> DbResult<()> {
        let result = sqlx::query!(
            "DELETE FROM project_members
             WHERE project_id = $1 AND user_id = $2 AND role <> 'owner'",
            project_id,
            user_id
        )
        .execute(self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound("member"));
        }
        Ok(())
    }

    /// Makes an existing member the owner. The previous owner stays on as
    /// an editor.
    pub async fn transfer(&self, project_id: Uuid, from: Uuid, to: Uuid) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let demoted = sqlx::query!(
            "UPDATE project_members SET role = 'editor'
             WHERE project_id = $1 AND user_id = $2 AND role = 'owner'",
            project_id,
            from
        )
        .execute(&mut *tx)
        .await?;
        if demoted.rows_affected() == 0 {
            return Err(DbError::Conflict("only the owner can transfer the project"));
        }
        let promoted = sqlx::query!(
            "UPDATE project_members SET role = 'owner' WHERE project_id = $1 AND user_id = $2",
            project_id,
            to
        )
        .execute(&mut *tx)
        .await?;
        if promoted.rows_affected() == 0 {
            return Err(DbError::NotFound("member"));
        }
        sqlx::query!(
            "UPDATE projects SET owner_id = $2, updated_at = now() WHERE id = $1",
            project_id,
            to
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn move_to_workspace(&self, project_id: Uuid, workspace_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE projects SET workspace_id = $2, updated_at = now() WHERE id = $1",
            project_id,
            workspace_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Copies a project: settings, every folder, document and file. Files
    /// share their blobs with the source. `build_text` receives the map of
    /// old to new entry ids and returns the new project's text state.
    pub async fn copy(
        &self,
        source: Uuid,
        new: NewProject<'_>,
        build_text: impl FnOnce(&std::collections::HashMap<Uuid, Uuid>) -> Option<Vec<u8>>,
    ) -> DbResult<Uuid> {
        let mut tx = self.pool.begin().await?;
        let settings = sqlx::query!(
            r#"SELECT compiler AS "compiler: Compiler", spellcheck_language, main_document_id
               FROM projects WHERE id = $1"#,
            source
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("project"))?;
        let id = new_id();
        sqlx::query!(
            "INSERT INTO projects (id, workspace_id, owner_id, name, compiler, spellcheck_language)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            new.workspace_id,
            new.owner_id,
            new.name,
            settings.compiler as Compiler,
            settings.spellcheck_language,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO project_members (project_id, user_id, role) VALUES ($1, $2, 'owner')",
            id,
            new.owner_id
        )
        .execute(&mut *tx)
        .await?;

        // Parents before children: order by depth.
        let entries = sqlx::query!(
            r#"WITH RECURSIVE tree(id, depth) AS (
                 SELECT id, 0 FROM project_entries WHERE project_id = $1 AND parent_id IS NULL
                 UNION ALL
                 SELECT e.id, t.depth + 1 FROM project_entries e JOIN tree t ON e.parent_id = t.id
               )
               SELECT e.id, e.parent_id AS "parent_id?", e.kind AS "kind: crate::files::EntryKind", e.name,
                      e.blob_sha256, e.size
               FROM tree t JOIN project_entries e ON e.id = t.id
               ORDER BY t.depth"#,
            source
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut ids: std::collections::HashMap<Uuid, Uuid> = std::collections::HashMap::new();
        for e in entries {
            let new_entry = new_id();
            let parent = e.parent_id.and_then(|p| ids.get(&p).copied());
            if let Some(sha) = &e.blob_sha256 {
                crate::files::retain_blob(&mut tx, sha, e.size).await?;
            }
            sqlx::query!(
                "INSERT INTO project_entries (id, project_id, parent_id, kind, name, blob_sha256, size, created_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                new_entry,
                id,
                parent,
                e.kind as crate::files::EntryKind,
                e.name,
                e.blob_sha256,
                e.size,
                new.owner_id,
            )
            .execute(&mut *tx)
            .await?;
            ids.insert(e.id, new_entry);
        }
        if let Some(state) = build_text(&ids) {
            crate::collab::set_snapshot_in(&mut tx, id, &state).await?;
        }
        if let Some(main) = settings.main_document_id.and_then(|m| ids.get(&m).copied()) {
            sqlx::query!(
                "UPDATE projects SET main_document_id = $2 WHERE id = $1",
                id,
                main
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub async fn touch(&self, project_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE projects SET last_activity_at = now() WHERE id = $1",
            project_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}

/// A workspace the user can place projects in.
#[derive(Debug, Clone)]
pub struct WorkspaceSummary {
    pub id: Uuid,
    pub name: String,
    pub personal: bool,
    pub admin: bool,
}

pub struct Workspaces<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Workspaces<'_> {
    /// The user's personal workspace and every team they belong to.
    pub async fn for_user(&self, user_id: Uuid) -> DbResult<Vec<WorkspaceSummary>> {
        Ok(sqlx::query_as!(
            WorkspaceSummary,
            r#"SELECT w.id AS "id!", w.name AS "name!", true AS "personal!", true AS "admin!"
               FROM workspaces w WHERE w.owner_id = $1 AND w.kind = 'personal'
               UNION ALL
               SELECT w.id, w.name, false, m.role = 'admin'
               FROM workspace_members m JOIN workspaces w ON w.id = m.workspace_id
               WHERE m.user_id = $1
               ORDER BY 3 DESC, 2"#,
            user_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn is_member(&self, workspace_id: Uuid, user_id: Uuid) -> DbResult<bool> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (
                 SELECT 1 FROM workspaces WHERE id = $1 AND owner_id = $2
                 UNION ALL
                 SELECT 1 FROM workspace_members WHERE workspace_id = $1 AND user_id = $2
               ) AS "exists!""#,
            workspace_id,
            user_id
        )
        .fetch_one(self.pool)
        .await?)
    }
}
