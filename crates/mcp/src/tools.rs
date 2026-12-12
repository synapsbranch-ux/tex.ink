//! The MCP tools. Every call loads the project through the caller's
//! membership, so a token never reaches a project its owner is not in, and
//! writes go through the same route handlers (and checks) as the web app.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use texink_api::routes::comments::{NewCommentThread, create_thread};
use texink_api::routes::compile::{paths, start_compile};
use texink_api::routes::files::{CreateEntry, NewKind, create_entry};
use texink_api::routes::projects::member_project;
use texink_api::{ApiContext, CurrentUser};
use texink_auth::Principal;
use texink_collab::suggestions;
use texink_contracts::{ApiError, ProjectRole};
use texink_db::compiles::Compile;
use texink_db::files::{Entry, EntryKind};
use texink_db::projects::MemberProject;
use texink_entitlements::Feature;
use texink_storage::OutputKind;
use uuid::Uuid;
use yrs::{Doc, Transact};

/// Origin written on collaboration log rows MCP suggestions add.
const ORIGIN: &str = "mcp";
const READ_LINES: usize = 400;
const READ_BYTES: usize = 60_000;
const SEARCH_HITS: usize = 50;
const LOG_LINES: usize = 400;
const LOG_BYTES: usize = 60_000;
const LOG_ENTRIES: usize = 50;
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
/// How long the compile tool waits for the result. Requests time out at
/// 30 seconds, so a longer build is left running and checked later.
const COMPILE_WAIT: Duration = Duration::from_secs(20);

/// A call that did not succeed.
pub(crate) enum ToolError {
    /// Something the caller can fix, explained in the message.
    User(String),
    /// No tool has this name.
    Unknown,
    /// A server fault, already logged.
    Internal,
}

impl From<ApiError> for ToolError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Client { message, .. } => Self::User(message),
            ApiError::Internal(error) => {
                tracing::error!(%error, "mcp tool failed");
                Self::Internal
            }
        }
    }
}

impl From<texink_db::DbError> for ToolError {
    fn from(error: texink_db::DbError) -> Self {
        ApiError::from(error).into()
    }
}

type Outcome = Result<String, ToolError>;

fn user(message: impl Into<String>) -> ToolError {
    ToolError::User(message.into())
}

const WRITE_TOOLS: [&str; 4] = ["add_comment", "suggest_edit", "create_file", "compile"];

fn schema(properties: Value, required: &[&str]) -> Arc<Map<String, Value>> {
    let mut object = Map::new();
    object.insert("type".into(), json!("object"));
    object.insert("properties".into(), properties);
    object.insert("required".into(), json!(required));
    object.insert("additionalProperties".into(), json!(false));
    Arc::new(object)
}

fn project_prop() -> Value {
    json!({ "type": "string", "description": "Project id, from list_projects." })
}

fn path_prop() -> Value {
    json!({ "type": "string", "description": "Path from the project root, as list_files shows it, e.g. chapters/intro.tex." })
}

/// The tools a token may call: read tokens see the read tools only.
pub(crate) fn catalog(can_write: bool) -> Vec<Tool> {
    let read = ToolAnnotations::new().read_only(true);
    let write = ToolAnnotations::new().read_only(false).destructive(false);
    let mut tools = vec![
        Tool::new(
            "list_projects",
            "List the TexInk projects you are a member of, with their ids and your role.",
            schema(json!({}), &[]),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "list_files",
            "List the files of a project: text documents with their line counts, other files with their sizes, and the main document.",
            schema(json!({ "project_id": project_prop() }), &["project_id"]),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "read_file",
            "Read a text document of a project, with line numbers, as it is now (including unsaved typing of collaborators). Reads up to 400 lines at a time.",
            schema(
                json!({
                    "project_id": project_prop(),
                    "path": path_prop(),
                    "start_line": { "type": "integer", "minimum": 1, "description": "First line to read (default 1)." },
                    "end_line": { "type": "integer", "minimum": 1, "description": "Last line to read." }
                }),
                &["project_id", "path"],
            ),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "search_project",
            "Search every text document of a project for a text (case-insensitive). Returns path:line: text for each match.",
            schema(
                json!({ "project_id": project_prop(), "query": { "type": "string", "description": "Text to find." } }),
                &["project_id", "query"],
            ),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "get_compile_status",
            "The state of the project's latest compile: running or finished, pages, and how many errors and warnings.",
            schema(json!({ "project_id": project_prop() }), &["project_id"]),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "get_compile_log",
            "The errors and warnings of the latest compile with file and line, or with raw=true the end of the LaTeX log itself.",
            schema(
                json!({
                    "project_id": project_prop(),
                    "raw": { "type": "boolean", "description": "Return the last lines of the raw LaTeX log instead of the parsed entries." }
                }),
                &["project_id"],
            ),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "list_comments",
            "List the review comment threads of a project, with the commented text, its place and the replies.",
            schema(
                json!({
                    "project_id": project_prop(),
                    "include_resolved": { "type": "boolean", "description": "Also list resolved threads." }
                }),
                &["project_id"],
            ),
        )
        .with_annotations(read.clone()),
        Tool::new(
            "list_suggestions",
            "List the open suggested edits of a project: where, by whom, the current text and the proposed text.",
            schema(json!({ "project_id": project_prop() }), &["project_id"]),
        )
        .with_annotations(read),
    ];
    if can_write {
        tools.extend([
            Tool::new(
                "add_comment",
                "Start a review comment thread on a passage of a document. The passage (quote) must appear in the document; the first occurrence is used.",
                schema(
                    json!({
                        "project_id": project_prop(),
                        "path": path_prop(),
                        "quote": { "type": "string", "description": "The exact text to comment on, copied from the document." },
                        "body": { "type": "string", "description": "The comment." }
                    }),
                    &["project_id", "path", "quote", "body"],
                ),
            )
            .with_annotations(write.clone()),
            Tool::new(
                "suggest_edit",
                "Suggest replacing a passage of a document. The change arrives in the editor as a suggestion that a collaborator accepts or rejects; the document does not change until then. old_text must appear exactly once: include enough surrounding text.",
                schema(
                    json!({
                        "project_id": project_prop(),
                        "path": path_prop(),
                        "old_text": { "type": "string", "description": "The exact passage to replace, copied from the document." },
                        "new_text": { "type": "string", "description": "The replacement (empty to suggest deleting the passage)." }
                    }),
                    &["project_id", "path", "old_text", "new_text"],
                ),
            )
            .with_annotations(write.clone()),
            Tool::new(
                "create_file",
                "Create a new text document (folders in the path are created as needed). Fails if the path exists.",
                schema(
                    json!({
                        "project_id": project_prop(),
                        "path": path_prop(),
                        "content": { "type": "string", "description": "The document's text." }
                    }),
                    &["project_id", "path", "content"],
                ),
            )
            .with_annotations(write.clone()),
            Tool::new(
                "compile",
                "Compile the project as it is now and wait up to 20 seconds for the result. A longer build keeps running: check it with get_compile_status.",
                schema(json!({ "project_id": project_prop() }), &["project_id"]),
            )
            .with_annotations(write.idempotent(false)),
        ]);
    }
    tools
}

/// Runs one tool for `principal`.
pub(crate) async fn call(
    ctx: &ApiContext,
    principal: &Principal,
    name: &str,
    args: &Value,
) -> Outcome {
    if WRITE_TOOLS.contains(&name) {
        if !principal.can_write() {
            return Err(user(
                "This access token is read-only. Create a token with write access on the TexInk account page.",
            ));
        }
        texink_entitlements::resolve_for_user(&ctx.db, principal.user_id())
            .await?
            .require(Feature::McpWrite)?;
    }
    match name {
        "list_projects" => list_projects(ctx, principal).await,
        "list_files" => Project::load(ctx, principal, args).await?.list_files(),
        "read_file" => Project::load(ctx, principal, args).await?.read_file(args),
        "search_project" => Project::load(ctx, principal, args).await?.search(args),
        "get_compile_status" => compile_status(ctx, principal, args).await,
        "get_compile_log" => compile_log(ctx, principal, args).await,
        "list_comments" => {
            Project::load(ctx, principal, args)
                .await?
                .comments(ctx, args)
                .await
        }
        "list_suggestions" => Project::load(ctx, principal, args).await?.suggestions(),
        "add_comment" => {
            Project::load(ctx, principal, args)
                .await?
                .add_comment(ctx, principal, args)
                .await
        }
        "suggest_edit" => {
            Project::load(ctx, principal, args)
                .await?
                .suggest_edit(ctx, principal, args)
                .await
        }
        "create_file" => {
            Project::load(ctx, principal, args)
                .await?
                .create_file(ctx, principal, args)
                .await
        }
        "compile" => compile(ctx, principal, args).await,
        _ => Err(ToolError::Unknown),
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    args[key]
        .as_str()
        .ok_or_else(|| user(format!("{key} is required and must be text")))
}

fn project_id(args: &Value) -> Result<Uuid, ToolError> {
    text_arg(args, "project_id")?
        .trim()
        .parse()
        .map_err(|_| user("project_id is not a project id; take it from list_projects"))
}

fn clean_path(path: &str) -> String {
    path.trim()
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_owned()
}

fn role_name(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Viewer => "viewer",
        ProjectRole::Reviewer => "reviewer",
        ProjectRole::Editor => "editor",
        ProjectRole::Owner => "owner",
    }
}

/// The 1-based line holding byte `offset` of `text`.
fn line_at(text: &str, offset: usize) -> usize {
    let cut = offset.min(text.len());
    text.as_bytes()[..cut]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

fn shorten(text: &str, max: usize) -> String {
    let one_line = text.replace('\n', "⏎");
    if one_line.chars().count() <= max {
        one_line
    } else {
        let cut: String = one_line.chars().take(max).collect();
        format!("{cut}…")
    }
}

async fn list_projects(ctx: &ApiContext, principal: &Principal) -> Outcome {
    let mut projects: Vec<MemberProject> = ctx
        .db
        .projects()
        .list_for_member(principal.user_id())
        .await?
        .into_iter()
        .filter(|p| p.trashed_at.is_none())
        .collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.last_activity_at));
    if projects.is_empty() {
        return Ok("You are not a member of any project.".into());
    }
    let mut out = String::new();
    for p in &projects {
        out.push_str(&format!(
            "- {} (id {}): you are {}, owner {}, last active {}{}\n",
            p.name,
            p.id,
            role_name(ProjectRole::from(p.role)),
            p.owner_name,
            p.last_activity_at.date(),
            if p.archived_at.is_some() {
                ", archived"
            } else {
                ""
            }
        ));
    }
    Ok(out)
}

/// A project as stored now, loaded through the caller's membership.
struct Project {
    project: MemberProject,
    entries: Vec<Entry>,
    paths: HashMap<Uuid, String>,
    doc: Doc,
}

impl Project {
    async fn load(
        ctx: &ApiContext,
        principal: &Principal,
        args: &Value,
    ) -> Result<Self, ToolError> {
        let id = project_id(args)?;
        Self::open(ctx, principal.user_id(), id).await
    }

    async fn open(ctx: &ApiContext, user_id: Uuid, id: Uuid) -> Result<Self, ToolError> {
        let project = member_project(ctx, id, user_id).await?;
        let entries = ctx.db.files().list(id).await?;
        let paths = paths(&entries);
        let (doc, _) = texink_collab::load_project_doc(&ctx.db, id)
            .await
            .map_err(ApiError::from)?;
        Ok(Self {
            project,
            entries,
            paths,
            doc,
        })
    }

    fn role(&self) -> ProjectRole {
        ProjectRole::from(self.project.role)
    }

    /// Text documents as (id, path), in path order.
    fn documents(&self) -> Vec<(Uuid, &str)> {
        let mut docs: Vec<(Uuid, &str)> = self
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::Doc)
            .filter_map(|e| self.paths.get(&e.id).map(|p| (e.id, p.as_str())))
            .collect();
        docs.sort_by(|a, b| a.1.cmp(b.1));
        docs
    }

    fn path_of(&self, id: Uuid) -> &str {
        self.paths.get(&id).map_or("(deleted file)", String::as_str)
    }

    /// The document at `path`, with its text.
    fn document(&self, path: &str) -> Result<(Uuid, String), ToolError> {
        let path = clean_path(path);
        let docs = self.documents();
        match docs.iter().find(|(_, p)| *p == path) {
            Some((id, _)) => Ok((*id, texink_collab::text::read(&self.doc, *id))),
            None => {
                let known: Vec<&str> = docs.iter().map(|(_, p)| *p).collect();
                Err(user(format!(
                    "There is no text document named {path}. Documents: {}",
                    known.join(", ")
                )))
            }
        }
    }

    fn list_files(&self) -> Outcome {
        let mut out = format!(
            "Project {} (you are {})\nText documents:\n",
            self.project.name,
            role_name(self.role())
        );
        for (id, path) in self.documents() {
            let lines = texink_collab::text::read(&self.doc, id).lines().count();
            out.push_str(&format!("- {path} ({lines} lines)\n"));
        }
        let mut others: Vec<(&str, i64)> = self
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::File)
            .filter_map(|e| self.paths.get(&e.id).map(|p| (p.as_str(), e.size)))
            .collect();
        others.sort();
        if !others.is_empty() {
            out.push_str("Other files:\n");
            for (path, size) in others {
                out.push_str(&format!("- {path} ({size} bytes)\n"));
            }
        }
        if let Some(main) = self.project.main_document_id
            && let Some(path) = self.paths.get(&main)
        {
            out.push_str(&format!("Main document: {path}\n"));
        }
        Ok(out)
    }

    fn read_file(&self, args: &Value) -> Outcome {
        let (_, text) = self.document(text_arg(args, "path")?)?;
        let path = clean_path(text_arg(args, "path")?);
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        if total == 0 {
            return Ok(format!("{path} is empty."));
        }
        let start = args["start_line"].as_u64().unwrap_or(1).max(1) as usize;
        if start > total {
            return Err(user(format!("{path} has only {total} lines.")));
        }
        let end = args["end_line"]
            .as_u64()
            .map_or(total, |e| e as usize)
            .min(total)
            .min(start + READ_LINES - 1)
            .max(start);
        let mut out = String::new();
        let mut last = start;
        for (i, line) in lines[start - 1..end].iter().enumerate() {
            if out.len() + line.len() > READ_BYTES {
                break;
            }
            last = start + i;
            out.push_str(&format!("{:>5}| {line}\n", start + i));
        }
        if last < total {
            out.push_str(&format!(
                "(lines {start}-{last} of {total}; pass start_line={} to read on)\n",
                last + 1
            ));
        }
        Ok(out)
    }

    fn search(&self, args: &Value) -> Outcome {
        let query = text_arg(args, "query")?.trim().to_lowercase();
        if query.is_empty() {
            return Err(user("query is empty"));
        }
        let mut out = String::new();
        let mut hits = 0;
        'docs: for (id, path) in self.documents() {
            let text = texink_collab::text::read(&self.doc, id);
            for (n, line) in text.lines().enumerate() {
                if line.to_lowercase().contains(&query) {
                    hits += 1;
                    let line: String = line.chars().take(200).collect();
                    out.push_str(&format!("{path}:{}: {line}\n", n + 1));
                    if hits >= SEARCH_HITS {
                        out.push_str("(more matches left out)\n");
                        break 'docs;
                    }
                }
            }
        }
        if hits == 0 {
            out.push_str("No matches.");
        }
        Ok(out)
    }

    /// Where a stored range is now: (path, line, current text).
    fn place(&self, file: Uuid, start: &str, end: &str) -> Option<(usize, String)> {
        let text = texink_collab::text::read(&self.doc, file);
        let txn = self.doc.transact();
        let (from, to) = suggestions::range(&txn, file, start, end).ok()?;
        let (from, to) = (from as usize, to as usize);
        let current = text.get(from..to).unwrap_or_default().to_owned();
        Some((line_at(&text, from), current))
    }

    async fn comments(&self, ctx: &ApiContext, args: &Value) -> Outcome {
        let include_resolved = args["include_resolved"].as_bool().unwrap_or(false);
        let threads = ctx.db.comments().threads(self.project.id).await?;
        let mut out = String::new();
        let mut shown = 0;
        for thread in &threads {
            if thread.resolved_at.is_some() && !include_resolved {
                continue;
            }
            shown += 1;
            let path = self.path_of(thread.file_id);
            let place = match self.place(thread.file_id, &thread.start, &thread.end) {
                Some((line, _)) => format!("{path} line {line}"),
                None => format!("{path} (the commented text was deleted)"),
            };
            out.push_str(&format!(
                "Thread {} on {place}{}: “{}”\n",
                thread.id,
                if thread.resolved_at.is_some() {
                    " [resolved]"
                } else {
                    ""
                },
                shorten(&thread.quote, 200)
            ));
            for comment in &thread.comments {
                out.push_str(&format!(
                    "  {}: {}\n",
                    comment
                        .author_name
                        .as_deref()
                        .unwrap_or("(deleted account)"),
                    shorten(&comment.body, 2000)
                ));
            }
        }
        if shown == 0 {
            out.push_str(if include_resolved {
                "No comments."
            } else {
                "No open comments."
            });
        }
        Ok(out)
    }

    fn suggestions(&self) -> Outcome {
        let all = suggestions::list(&self.doc);
        if all.is_empty() {
            return Ok("No open suggestions.".into());
        }
        let mut out = String::new();
        for s in &all {
            let path = self.path_of(s.file);
            let by = if s.origin.as_deref() == Some("ai") {
                format!("{} (AI)", s.author_name)
            } else {
                s.author_name.clone()
            };
            match self.place(s.file, &s.start, &s.end) {
                Some((line, current)) => out.push_str(&format!(
                    "Suggestion {} by {by} in {path} line {line}: replace “{}” with “{}”\n",
                    s.id,
                    shorten(&current, 300),
                    shorten(&s.insert, 300)
                )),
                None => out.push_str(&format!(
                    "Suggestion {} by {by} in {path}: its text was deleted\n",
                    s.id
                )),
            }
        }
        Ok(out)
    }

    async fn add_comment(&self, ctx: &ApiContext, principal: &Principal, args: &Value) -> Outcome {
        let path = clean_path(text_arg(args, "path")?);
        let quote = text_arg(args, "quote")?;
        let body = text_arg(args, "body")?;
        if quote.is_empty() {
            return Err(user("quote is empty: copy the passage to comment on"));
        }
        let (file, text) = self.document(&path)?;
        let Some(from) = text.find(quote) else {
            return Err(user(format!(
                "The quote does not appear in {path} as it is now; read the file again and copy the passage exactly."
            )));
        };
        let to = from + quote.len();
        let offset = |n: usize| u32::try_from(n).map_err(|_| user("the document is too large"));
        let (start, end) = suggestions::anchors(&self.doc, file, offset(from)?, offset(to)?)
            .map_err(|e| user(e.to_string()))?;
        let (_, Json(thread)) = create_thread(
            State(ctx.clone()),
            CurrentUser(principal.clone()),
            Path(self.project.id),
            Json(NewCommentThread {
                file_id: file,
                start,
                end,
                quote: quote.to_owned(),
                suggestion_id: None,
                body: body.to_owned(),
                mentions: Vec::new(),
            }),
        )
        .await?;
        Ok(format!(
            "Started comment thread {} on {path} line {}.",
            thread.id,
            line_at(&text, from)
        ))
    }

    async fn suggest_edit(&self, ctx: &ApiContext, principal: &Principal, args: &Value) -> Outcome {
        if !self.role().can_suggest() {
            return Err(user(
                "You can only read this project: viewers cannot suggest edits.",
            ));
        }
        let path = clean_path(text_arg(args, "path")?);
        let old = text_arg(args, "old_text")?;
        let new = text_arg(args, "new_text")?;
        if old.is_empty() {
            return Err(user("old_text is empty: include the passage to replace."));
        }
        if old == new {
            return Err(user("new_text is the same as old_text."));
        }
        let (file, text) = self.document(&path)?;
        let found = text.matches(old).count();
        if found != 1 {
            return Err(user(if found == 0 {
                format!(
                    "old_text does not appear in {path} as it is now; read the file again and copy the passage exactly."
                )
            } else {
                format!(
                    "old_text appears {found} times in {path}; include more surrounding text so it is unique."
                )
            }));
        }
        let at = text.find(old).unwrap_or(0);
        if text.len() - old.len() + new.len() > MAX_FILE_BYTES {
            return Err(user("The document would become too large."));
        }
        let author = if principal.user.display_name.trim().is_empty() {
            "AI assistant"
        } else {
            principal.user.display_name.as_str()
        };
        let offset = |n: usize| u32::try_from(n).map_err(|_| user("the document is too large"));
        let (id, update) = suggestions::create(
            &self.doc,
            &suggestions::NewSuggestion {
                file,
                from: offset(at)?,
                to: offset(at + old.len())?,
                insert: new,
                author_id: principal.user_id(),
                author_name: author,
                origin: Some("ai"),
            },
        )
        .map_err(|e| user(e.to_string()))?;
        ctx.db
            .collab()
            .append(self.project.id, &[update], ORIGIN)
            .await?;
        Ok(format!(
            "Suggested a change in {path} at line {} (suggestion {id}). A collaborator accepts or rejects it in the editor.",
            line_at(&text, at)
        ))
    }

    async fn create_file(&self, ctx: &ApiContext, principal: &Principal, args: &Value) -> Outcome {
        let path = clean_path(text_arg(args, "path")?);
        let content = text_arg(args, "content")?;
        if content.len() > MAX_FILE_BYTES {
            return Err(user("The content is too large."));
        }
        if self.paths.values().any(|p| *p == path) {
            return Err(user(format!(
                "{path} already exists; use suggest_edit to change it."
            )));
        }
        let parts: Vec<&str> = path.split('/').collect();
        let Some((name, folders)) = parts.split_last() else {
            return Err(user("path is empty"));
        };
        if name.is_empty() || folders.iter().any(|f| f.is_empty()) {
            return Err(user("path is not a valid file path"));
        }
        let mut parent: Option<Uuid> = None;
        let mut so_far = String::new();
        for folder in folders {
            if !so_far.is_empty() {
                so_far.push('/');
            }
            so_far.push_str(folder);
            let existing = self
                .entries
                .iter()
                .find(|e| self.paths.get(&e.id).is_some_and(|p| *p == so_far));
            parent = Some(match existing {
                Some(e) if e.kind == EntryKind::Folder => e.id,
                Some(_) => return Err(user(format!("{so_far} is a file, not a folder"))),
                None => {
                    let (_, Json(created)) = create_entry(
                        State(ctx.clone()),
                        CurrentUser(principal.clone()),
                        Path(self.project.id),
                        Json(CreateEntry {
                            kind: NewKind::Folder,
                            name: (*folder).to_owned(),
                            parent_id: parent,
                            content: None,
                        }),
                    )
                    .await?;
                    created.id
                }
            });
        }
        let (_, Json(_created)) = create_entry(
            State(ctx.clone()),
            CurrentUser(principal.clone()),
            Path(self.project.id),
            Json(CreateEntry {
                kind: NewKind::Doc,
                name: (*name).to_owned(),
                parent_id: parent,
                content: Some(content.to_owned()),
            }),
        )
        .await?;
        Ok(format!(
            "Created {path} ({} lines).",
            content.lines().count()
        ))
    }
}

fn describe(compile: &Compile) -> String {
    let state = format!("{:?}", compile.state).to_lowercase();
    let entries = match &compile.entries {
        Some(Value::Array(list)) => list.as_slice(),
        _ => &[],
    };
    let count = |level: &str| {
        entries
            .iter()
            .filter(|e| e["level"].as_str() == Some(level))
            .count()
    };
    let mut out = format!(
        "Compile {} ({} with {}): {state}",
        compile.id, compile.main_file, compile.engine
    );
    if compile.state.is_finished() {
        out.push_str(&format!(
            ". Pages: {}. Errors: {}. Warnings: {}.",
            compile.pages.unwrap_or(0),
            count("error"),
            count("warning")
        ));
        if let Some(ms) = compile.duration_ms {
            out.push_str(&format!(" Took {:.1} s.", ms as f64 / 1000.0));
        }
    } else {
        out.push('.');
    }
    if compile.trial {
        out.push_str(" (A trial build of the AI assistant's working copy.)");
    }
    if let Some(detail) = &compile.detail {
        out.push_str(&format!("\nDetail: {detail}"));
    }
    out
}

async fn latest(
    ctx: &ApiContext,
    principal: &Principal,
    args: &Value,
) -> Result<Option<Compile>, ToolError> {
    let id = project_id(args)?;
    member_project(ctx, id, principal.user_id()).await?;
    Ok(ctx.db.compiles().latest(id).await?)
}

async fn compile_status(ctx: &ApiContext, principal: &Principal, args: &Value) -> Outcome {
    Ok(match latest(ctx, principal, args).await? {
        Some(compile) => describe(&compile),
        None => "The project has not been compiled yet.".into(),
    })
}

async fn compile_log(ctx: &ApiContext, principal: &Principal, args: &Value) -> Outcome {
    let Some(compile) = latest(ctx, principal, args).await? else {
        return Ok("The project has not been compiled yet.".into());
    };
    if !compile.state.is_finished() {
        return Ok(describe(&compile));
    }
    if args["raw"].as_bool().unwrap_or(false) {
        if compile.outputs_deleted {
            return Ok("The log of this compile is no longer stored; compile again.".into());
        }
        let bytes = match ctx.storage.get_output(compile.id, OutputKind::Log).await {
            Ok(bytes) => bytes,
            Err(texink_storage::StorageError::NotFound) => {
                return Ok("This compile wrote no log.".into());
            }
            Err(error) => {
                tracing::error!(%error, "could not read a compile log");
                return Err(ToolError::Internal);
            }
        };
        let log = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = log.lines().collect();
        let mut tail: Vec<&str> = Vec::new();
        let mut size = 0;
        for line in lines.iter().rev().take(LOG_LINES) {
            size += line.len() + 1;
            if size > LOG_BYTES {
                break;
            }
            tail.push(line);
        }
        tail.reverse();
        return Ok(format!(
            "{}\nLast {} of {} log lines:\n{}",
            describe(&compile),
            tail.len(),
            lines.len(),
            tail.join("\n")
        ));
    }
    let entries = match &compile.entries {
        Some(Value::Array(list)) => list.clone(),
        _ => Vec::new(),
    };
    let field = |e: &Value, k: &str| e[k].as_str().map(str::to_owned);
    let mut out = describe(&compile);
    if entries.is_empty() {
        out.push_str("\nNo errors or warnings.");
    }
    for e in entries.iter().take(LOG_ENTRIES) {
        let place = match (field(e, "file"), e["line"].as_u64()) {
            (Some(f), Some(l)) => format!("{f}:{l}"),
            (Some(f), None) => f,
            _ => "?".into(),
        };
        out.push_str(&format!(
            "\n- [{}] {place}: {}",
            field(e, "level").unwrap_or_default(),
            field(e, "message").unwrap_or_default()
        ));
        if let Some(context) = field(e, "context") {
            out.push_str(&format!("\n  context: {}", shorten(&context, 300)));
        }
        if let Some(missing) = field(e, "missing_file") {
            out.push_str(&format!("\n  missing file: {missing}"));
        }
    }
    if entries.len() > LOG_ENTRIES {
        out.push_str(&format!(
            "\n({} more left out)",
            entries.len() - LOG_ENTRIES
        ));
    }
    Ok(out)
}

async fn compile(ctx: &ApiContext, principal: &Principal, args: &Value) -> Outcome {
    let id = project_id(args)?;
    let (_, Json(started)) = start_compile(
        State(ctx.clone()),
        CurrentUser(principal.clone()),
        Path(id),
        None,
    )
    .await?;
    let deadline = tokio::time::Instant::now() + COMPILE_WAIT;
    let mut delay = Duration::from_millis(250);
    loop {
        tokio::time::sleep(delay).await;
        delay = (delay * 3 / 2).min(Duration::from_secs(2));
        let compile = ctx.db.compiles().get(id, started.id).await?;
        if compile.state.is_finished() {
            return Ok(format!(
                "{}\nUse get_compile_log for the errors and warnings.",
                describe(&compile)
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(format!(
                "{}\nStill building; check again with get_compile_status.",
                describe(&compile)
            ));
        }
    }
}

/// A document listed as a resource.
pub(crate) struct Listed {
    pub project_id: Uuid,
    pub project_name: String,
    pub path: String,
    pub size: u64,
}

/// Documents of the caller's most recently active projects.
pub(crate) async fn documents(
    ctx: &ApiContext,
    user_id: Uuid,
    max_projects: usize,
    max_docs: usize,
) -> Result<Vec<Listed>, ToolError> {
    let mut projects: Vec<MemberProject> = ctx
        .db
        .projects()
        .list_for_member(user_id)
        .await?
        .into_iter()
        .filter(|p| p.trashed_at.is_none())
        .collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.last_activity_at));
    let mut out = Vec::new();
    for project in projects.into_iter().take(max_projects) {
        let entries = ctx.db.files().list(project.id).await?;
        let paths = paths(&entries);
        let mut docs: Vec<Listed> = entries
            .iter()
            .filter(|e| e.kind == EntryKind::Doc)
            .filter_map(|e| {
                paths.get(&e.id).map(|path| Listed {
                    project_id: project.id,
                    project_name: project.name.clone(),
                    path: path.clone(),
                    size: u64::try_from(e.size).unwrap_or(0),
                })
            })
            .collect();
        docs.sort_by(|a, b| a.path.cmp(&b.path));
        for doc in docs {
            if out.len() >= max_docs {
                return Ok(out);
            }
            out.push(doc);
        }
    }
    Ok(out)
}

/// The text of a document, for a member.
pub(crate) async fn read_document(
    ctx: &ApiContext,
    user_id: Uuid,
    project_id: Uuid,
    path: &str,
) -> Result<String, ToolError> {
    let project = Project::open(ctx, user_id, project_id).await?;
    Ok(project.document(path)?.1)
}

const URI_PREFIX: &str = "texink://projects/";

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// The resource URI of a document.
pub(crate) fn uri(project_id: Uuid, path: &str) -> String {
    let mut out = format!("{URI_PREFIX}{project_id}/");
    for byte in path.bytes() {
        if unreserved(byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The project and path a resource URI names.
pub(crate) fn parse_uri(uri: &str) -> Option<(Uuid, String)> {
    let rest = uri.strip_prefix(URI_PREFIX)?;
    let (project, path) = rest.split_once('/')?;
    let project = project.parse().ok()?;
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let path = String::from_utf8(decoded).ok()?;
    (!path.is_empty()).then_some((project, path))
}

/// The MIME type of a document, by its extension.
pub(crate) fn mime(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match extension.as_deref() {
        Some("tex" | "sty" | "cls" | "ltx" | "dtx" | "ins") => "text/x-tex",
        Some("bib") => "text/x-bibtex",
        Some("md") => "text/markdown",
        _ => "text/plain",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip() {
        let id = Uuid::nil();
        let uri = uri(id, "chapters/intro and more é.tex");
        assert_eq!(
            uri,
            "texink://projects/00000000-0000-0000-0000-000000000000/chapters/intro%20and%20more%20%C3%A9.tex"
        );
        assert_eq!(
            parse_uri(&uri),
            Some((id, "chapters/intro and more é.tex".to_owned()))
        );
        assert_eq!(parse_uri("texink://projects/nope/x.tex"), None);
        assert_eq!(parse_uri("https://example.com/x"), None);
    }

    #[test]
    fn read_tokens_see_read_tools_only() {
        let read: Vec<String> = catalog(false).iter().map(|t| t.name.to_string()).collect();
        assert_eq!(read.len(), 8);
        assert!(WRITE_TOOLS.iter().all(|w| !read.contains(&(*w).to_owned())));
        assert_eq!(catalog(true).len(), 12);
    }

    #[test]
    fn lines_and_shortening() {
        assert_eq!(line_at("a\nb\nc", 0), 1);
        assert_eq!(line_at("a\nb\nc", 2), 2);
        assert_eq!(line_at("a\nb\nc", 99), 3);
        assert_eq!(shorten("ab\ncd", 10), "ab⏎cd");
        assert_eq!(shorten("abcdef", 3), "abc…");
    }
}
