//! The AI assistant: conversations with the editing agent, streamed as
//! server-sent events, and the workbench through which the agent reads the
//! project, changes a private working copy, compiles it and searches the
//! package catalog. When a run ends its changes become suggestions in the
//! live document, made on behalf of the member who asked.

use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use texink_ai::agent::{self, AgentEvent, Step, ToolOutcome, Turn, Workbench};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::ai::{ChatMessage, Conversation};
use texink_db::files::EntryKind;
use texink_db::projects::MemberProject;
use tokio::sync::mpsc;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::compile::{QueueOptions, paths, queue_compile};
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

/// Origin written on collaboration log rows the agent's suggestions add.
const ORIGIN: &str = "ai-agent";
const MAX_COMPILES: u32 = 6;
const READ_LINES: usize = 400;
const READ_BYTES: usize = 60_000;
const SEARCH_HITS: usize = 50;
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/ai/agent", post(run_agent))
        .route("/projects/{id}/ai/conversations", get(list_conversations))
        .route(
            "/projects/{id}/ai/conversations/{conversation}",
            get(get_conversation).delete(delete_conversation),
        )
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentRequest {
    /// Continue this conversation; a new one starts when absent.
    #[serde(default)]
    pub conversation_id: Option<Uuid>,
    pub message: String,
    /// Path of the file open in the editor.
    #[serde(default)]
    pub file: Option<String>,
    /// Text selected in the editor.
    #[serde(default)]
    pub selection: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationDetail {
    pub conversation: Conversation,
    pub messages: Vec<ChatMessage>,
}

/// The member's conversations with the assistant in this project.
#[utoipa::path(get, path = "/api/v1/projects/{id}/ai/conversations", tag = "ai",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<Conversation>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_conversations(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Conversation>>, ApiError> {
    member_project(&ctx, id, principal.user_id()).await?;
    Ok(Json(
        ctx.db.ai().conversations(id, principal.user_id()).await?,
    ))
}

/// One conversation with its messages.
#[utoipa::path(get, path = "/api/v1/projects/{id}/ai/conversations/{conversation}", tag = "ai",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("conversation" = Uuid, Path)),
    responses((status = 200, body = ConversationDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_conversation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, conversation)): Path<(Uuid, Uuid)>,
) -> Result<Json<ConversationDetail>, ApiError> {
    member_project(&ctx, id, principal.user_id()).await?;
    let conversation = ctx
        .db
        .ai()
        .conversation(id, principal.user_id(), conversation)
        .await?;
    let messages = ctx.db.ai().messages(conversation.id, 200).await?;
    Ok(Json(ConversationDetail {
        conversation,
        messages,
    }))
}

#[utoipa::path(delete, path = "/api/v1/projects/{id}/ai/conversations/{conversation}", tag = "ai",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("conversation" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_conversation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, conversation)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    member_project(&ctx, id, principal.user_id()).await?;
    ctx.db
        .ai()
        .delete_conversation(id, principal.user_id(), conversation)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a message to the assistant and streams its work as server-sent
/// events: `conversation`, then any number of `delta`, `tool` and
/// `tool_done`, then `suggestions` when it changed files, then `done` or
/// `error`. The agent works on a private copy of the project; its changes
/// arrive as suggestions (marked `origin: "ai"`) for the member to accept or
/// reject. Viewers get an assistant that can only read.
#[utoipa::path(post, path = "/api/v1/projects/{id}/ai/agent", tag = "ai", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = AgentRequest,
    responses((status = 200, content_type = "text/event-stream", body = String),
        (status = 400, body = texink_contracts::ErrorBody), (status = 402, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody),
        (status = 429, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn run_agent(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(request): Json<AgentRequest>,
) -> Result<Response, ApiError> {
    let user = principal.user_id();
    ctx.limits.check(Bucket::Ai, &user.to_string())?;
    let project = member_project(&ctx, id, user).await?;
    let message = request.message.trim().to_owned();
    if message.is_empty() || message.chars().count() > agent::MAX_MESSAGE_CHARS {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!(
                "the message must be 1 to {} characters",
                agent::MAX_MESSAGE_CHARS
            ),
        ));
    }
    if request
        .selection
        .as_ref()
        .is_some_and(|s| s.chars().count() > agent::MAX_SELECTION_CHARS)
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the selection is too long for the assistant",
        ));
    }
    let can_edit = ProjectRole::from(project.role).can_suggest() && principal.can_write();
    let access = ctx.ai.authorize(user, project.workspace_id).await?;

    let conversation = match request.conversation_id {
        Some(existing) => ctx.db.ai().conversation(id, user, existing).await?,
        None => {
            let title: String = message.chars().take(80).collect();
            ctx.db.ai().create_conversation(id, user, &title).await?
        }
    };
    let history = ctx
        .db
        .ai()
        .messages(conversation.id, agent::HISTORY as i64)
        .await?
        .into_iter()
        .map(|m| (m.role, m.content))
        .collect();
    ctx.db
        .ai()
        .add_message(conversation.id, "user", &message, &json!([]))
        .await?;
    let author_name = ctx
        .db
        .users()
        .by_id(user)
        .await
        .map(|u| u.display_name)
        .unwrap_or_default();
    let mut bench = ProjectBench::load(&ctx, project, user, author_name, can_edit).await?;

    let turn = Turn {
        message,
        file: request.file,
        selection: request.selection,
        history,
        can_edit,
    };
    let (tx, rx) = mpsc::channel::<AgentEvent>(256);
    let _ = tx
        .send(AgentEvent::Conversation {
            id: conversation.id,
            title: conversation.title.clone(),
        })
        .await;
    let task_ctx = ctx.clone();
    // The run continues if the browser goes away, so it is billed and its
    // work is kept.
    tokio::spawn(async move {
        let outcome = task_ctx.ai.agent(access, id, turn, &mut bench, &tx).await;
        let mut steps: Vec<Value> = outcome
            .steps
            .iter()
            .map(|s: &Step| serde_json::to_value(s).unwrap_or(Value::Null))
            .collect();
        let mut error = outcome.error.clone();
        match bench.finish().await {
            Ok(Some(made)) => {
                steps.push(json!({
                    "tool": "suggestions",
                    "ok": true,
                    "summary": made.summary(),
                }));
                let _ = tx
                    .send(AgentEvent::Suggestions {
                        count: made.count,
                        conflicts: made.conflicts,
                        files: made.files,
                    })
                    .await;
            }
            Ok(None) => {}
            Err(e) => {
                tracing::error!(error = %e, "could not record the assistant's suggestions");
                error.get_or_insert((
                    "internal".into(),
                    "could not save the assistant's changes as suggestions".into(),
                ));
            }
        }
        let mut text = outcome.text.clone();
        if text.trim().is_empty() {
            text = match &error {
                Some((_, message)) => format!("(Stopped: {message}.)"),
                None => "(No answer.)".into(),
            };
        }
        if let Err(e) = task_ctx
            .db
            .ai()
            .add_message(conversation.id, "assistant", &text, &Value::Array(steps))
            .await
        {
            tracing::error!(error = %e, "could not store the assistant's answer");
        }
        let last = match (error, outcome.credits) {
            (Some((code, message)), _) => AgentEvent::Error { code, message },
            (None, Some(credits)) => AgentEvent::Done {
                text,
                millicredits: outcome.millicredits,
                credits,
            },
            (None, None) => AgentEvent::Error {
                code: "internal".into(),
                message: "the assistant did not answer".into(),
            },
        };
        let _ = tx.send(last).await;
    });

    let events = futures_util::stream::unfold(rx, |mut rx| async move {
        let event = rx.recv().await?;
        let name = match &event {
            AgentEvent::Conversation { .. } => "conversation",
            AgentEvent::Delta { .. } => "delta",
            AgentEvent::Tool { .. } => "tool",
            AgentEvent::ToolDone { .. } => "tool_done",
            AgentEvent::Suggestions { .. } => "suggestions",
            AgentEvent::Done { .. } => "done",
            AgentEvent::Error { .. } => "error",
        };
        let sse = Event::default()
            .event(name)
            .json_data(&event)
            .unwrap_or_else(|_| Event::default().event("error"));
        Some((Ok::<_, Infallible>(sse), rx))
    });
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response())
}

/// Suggestions a run left.
struct Made {
    count: usize,
    conflicts: usize,
    files: Vec<String>,
}

impl Made {
    fn summary(&self) -> String {
        let mut text = format!(
            "Suggested {} change{} in {}",
            self.count,
            if self.count == 1 { "" } else { "s" },
            self.files.join(", ")
        );
        if self.conflicts > 0 {
            text.push_str(&format!(
                "; {} left out because the same lines were edited meanwhile",
                self.conflicts
            ));
        }
        text
    }
}

struct Doc {
    path: String,
    base: String,
    work: String,
}

/// The project as the agent sees it: documents as they were stored when
/// the run started, plus the agent's own changes.
struct ProjectBench {
    ctx: ApiContext,
    project: MemberProject,
    user_id: Uuid,
    author_name: String,
    can_edit: bool,
    /// Documents by id, in path order.
    docs: Vec<(Uuid, Doc)>,
    /// Binary files: (path, size).
    others: Vec<(String, i64)>,
    compiles: u32,
}

impl ProjectBench {
    async fn load(
        ctx: &ApiContext,
        project: MemberProject,
        user_id: Uuid,
        author_name: String,
        can_edit: bool,
    ) -> Result<Self, ApiError> {
        let entries = ctx.db.files().list(project.id).await?;
        let paths = paths(&entries);
        let (doc, _) = texink_collab::load_project_doc(&ctx.db, project.id).await?;
        let mut docs = Vec::new();
        let mut others = Vec::new();
        for entry in &entries {
            let Some(path) = paths.get(&entry.id) else {
                continue;
            };
            match entry.kind {
                EntryKind::Doc => {
                    let text = texink_collab::text::read(&doc, entry.id);
                    docs.push((
                        entry.id,
                        Doc {
                            path: path.clone(),
                            base: text.clone(),
                            work: text,
                        },
                    ));
                }
                EntryKind::File => others.push((path.clone(), entry.size)),
                EntryKind::Folder => {}
            }
        }
        docs.sort_by(|a, b| a.1.path.cmp(&b.1.path));
        others.sort();
        Ok(Self {
            ctx: ctx.clone(),
            project,
            user_id,
            author_name: if author_name.trim().is_empty() {
                "AI assistant".into()
            } else {
                author_name
            },
            can_edit,
            docs,
            others,
            compiles: 0,
        })
    }

    fn doc_mut(&mut self, path: &str) -> Option<&mut Doc> {
        let path = path.trim().trim_start_matches("./");
        self.docs
            .iter_mut()
            .map(|(_, d)| d)
            .find(|d| d.path == path)
    }

    fn doc(&self, path: &str) -> Option<&Doc> {
        let path = path.trim().trim_start_matches("./");
        self.docs.iter().map(|(_, d)| d).find(|d| d.path == path)
    }

    fn no_such(&self, path: &str) -> ToolOutcome {
        let known: Vec<&str> = self.docs.iter().map(|(_, d)| d.path.as_str()).collect();
        ToolOutcome::fail(
            format!("No document {path}"),
            format!(
                "There is no text document named {path}. Documents: {}",
                known.join(", ")
            ),
        )
    }

    fn list_files(&self) -> ToolOutcome {
        let mut out = String::from("Documents (text):\n");
        for (_, d) in &self.docs {
            let changed = if d.work != d.base {
                " (changed by you)"
            } else {
                ""
            };
            out.push_str(&format!(
                "- {} ({} lines){changed}\n",
                d.path,
                d.work.lines().count()
            ));
        }
        if !self.others.is_empty() {
            out.push_str("Other files (binary):\n");
            for (path, size) in &self.others {
                out.push_str(&format!("- {path} ({size} bytes)\n"));
            }
        }
        if let Some(main) = self.project.main_document_id
            && let Some((_, d)) = self.docs.iter().find(|(id, _)| *id == main)
        {
            out.push_str(&format!("Main document: {}\n", d.path));
        }
        ToolOutcome::ok(
            format!("Listed {} files", self.docs.len() + self.others.len()),
            out,
        )
    }

    fn read_file(&self, args: &Value) -> ToolOutcome {
        let path = args["path"].as_str().unwrap_or_default();
        let Some(doc) = self.doc(path) else {
            return self.no_such(path);
        };
        let lines: Vec<&str> = doc.work.lines().collect();
        let total = lines.len();
        let start = args["start_line"].as_u64().unwrap_or(1).max(1) as usize;
        let end = args["end_line"]
            .as_u64()
            .map_or(total, |e| e as usize)
            .min(total)
            .min(start + READ_LINES - 1);
        if total == 0 {
            return ToolOutcome::ok(format!("Read {}", doc.path), "(empty file)");
        }
        if start > total {
            return ToolOutcome::fail(
                format!("Read {}", doc.path),
                format!("The file has only {total} lines."),
            );
        }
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
        ToolOutcome::ok(format!("Read {} lines {start}-{last}", doc.path), out)
    }

    fn search(&self, args: &Value) -> ToolOutcome {
        let query = args["query"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        if query.is_empty() {
            return ToolOutcome::fail("Empty search", "Give a text to search for.");
        }
        let mut out = String::new();
        let mut hits = 0;
        'docs: for (_, d) in &self.docs {
            for (n, line) in d.work.lines().enumerate() {
                if line.to_lowercase().contains(&query) {
                    hits += 1;
                    let line: String = line.chars().take(200).collect();
                    out.push_str(&format!("{}:{}: {line}\n", d.path, n + 1));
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
        ToolOutcome::ok(format!("Searched for “{query}”: {hits} matches"), out)
    }

    fn edit_file(&mut self, args: &Value) -> ToolOutcome {
        let path = args["path"].as_str().unwrap_or_default().to_owned();
        let old = args["old_text"].as_str().unwrap_or_default();
        let new = args["new_text"].as_str().unwrap_or_default();
        if old.is_empty() {
            return ToolOutcome::fail(
                format!("Could not edit {path}"),
                "old_text is empty: include the passage to replace.",
            );
        }
        let Some(doc) = self.doc_mut(&path) else {
            return self.no_such(&path);
        };
        let found = doc.work.matches(old).count();
        if found != 1 {
            let why = if found == 0 {
                "old_text does not appear in the file as it is now; read the file again and copy the passage exactly."
                    .to_owned()
            } else {
                format!(
                    "old_text appears {found} times; include more surrounding lines so it is unique."
                )
            };
            return ToolOutcome::fail(format!("Could not edit {}", doc.path), why);
        }
        let at = doc.work.find(old).unwrap_or(0);
        let next = doc.work.replacen(old, new, 1);
        if next.len() > MAX_FILE_BYTES {
            return ToolOutcome::fail(
                format!("Could not edit {}", doc.path),
                "The file would become too large.",
            );
        }
        let line = doc.work[..at].matches('\n').count() + 1;
        doc.work = next;
        ToolOutcome::ok(
            format!("Edited {} at line {line}", doc.path),
            format!(
                "Done. The passage at line {line} of {} was replaced.",
                doc.path
            ),
        )
    }

    fn write_file(&mut self, args: &Value) -> ToolOutcome {
        let path = args["path"].as_str().unwrap_or_default().to_owned();
        let content = args["content"].as_str().unwrap_or_default();
        if content.len() > MAX_FILE_BYTES {
            return ToolOutcome::fail(
                format!("Could not write {path}"),
                "The content is too large.",
            );
        }
        let Some(doc) = self.doc_mut(&path) else {
            return self.no_such(&path);
        };
        doc.work = content.to_owned();
        ToolOutcome::ok(
            format!("Rewrote {}", doc.path),
            format!(
                "Done. {} now has {} lines.",
                doc.path,
                doc.work.lines().count()
            ),
        )
    }

    async fn compile(&mut self) -> ToolOutcome {
        if self.compiles >= MAX_COMPILES {
            return ToolOutcome::fail(
                "Compile limit reached",
                "You have compiled too many times in this task; stop and report what is left.",
            );
        }
        self.compiles += 1;
        let overrides: HashMap<Uuid, String> = self
            .docs
            .iter()
            .filter(|(_, d)| d.work != d.base)
            .map(|(id, d)| (*id, d.work.clone()))
            .collect();
        let queued = queue_compile(
            &self.ctx,
            &self.project,
            self.user_id,
            QueueOptions {
                trial: true,
                ..QueueOptions::default()
            },
            &overrides,
        )
        .await;
        let compile = match queued {
            Ok(c) => c,
            Err(e) => {
                let message = match e {
                    ApiError::Client { message, .. } => message,
                    ApiError::Internal(_) => "the compile could not start".into(),
                };
                return ToolOutcome::fail("Compile could not start", message);
            }
        };
        let deadline = tokio::time::Instant::now()
            + Duration::from_secs(u64::try_from(compile.timeout_secs).unwrap_or(240) + 120);
        let mut delay = Duration::from_millis(300);
        let compile = loop {
            tokio::time::sleep(delay).await;
            delay = (delay * 3 / 2).min(Duration::from_secs(2));
            match self
                .ctx
                .db
                .compiles()
                .get(self.project.id, compile.id)
                .await
            {
                Ok(c) if c.state.is_finished() => break c,
                Ok(_) if tokio::time::Instant::now() < deadline => {}
                Ok(_) => {
                    return ToolOutcome::fail(
                        "Compile took too long",
                        "The compile did not finish in time.",
                    );
                }
                Err(_) => return ToolOutcome::fail("Compile lost", "The compile disappeared."),
            }
        };
        let state = format!("{:?}", compile.state).to_lowercase();
        let entries: Vec<Value> = match compile.entries.clone() {
            Some(Value::Array(list)) => list,
            _ => Vec::new(),
        };
        let field = |e: &Value, k: &str| e[k].as_str().map(str::to_owned);
        let errors = entries
            .iter()
            .filter(|e| e["level"].as_str() == Some("error"))
            .count();
        let mut out = format!(
            "Result: {state}. Pages: {}. Errors: {errors}. Entries ({} shown of {}):\n",
            compile.pages.unwrap_or(0),
            entries.len().min(15),
            entries.len()
        );
        for e in entries.iter().take(15) {
            let place = match (field(e, "file"), e["line"].as_u64()) {
                (Some(f), Some(l)) => format!("{f}:{l}"),
                (Some(f), None) => f,
                _ => "?".into(),
            };
            out.push_str(&format!(
                "- [{}] {place}: {}\n",
                field(e, "level").unwrap_or_default(),
                field(e, "message").unwrap_or_default()
            ));
            if let Some(context) = field(e, "context") {
                let context: String = context.chars().take(300).collect();
                out.push_str(&format!("  context: {context}\n"));
            }
            if let Some(missing) = field(e, "missing_file") {
                out.push_str(&format!("  missing file: {missing}\n"));
            }
        }
        if let Some(detail) = &compile.detail {
            out.push_str(&format!("Detail: {detail}\n"));
        }
        // LaTeX often writes a PDF despite errors: only a clean build counts.
        let ok = state == "succeeded" && errors == 0;
        let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        let summary = if ok {
            format!(
                "Compiled: {}",
                plural(
                    usize::try_from(compile.pages.unwrap_or(0)).unwrap_or(0),
                    "page"
                )
            )
        } else if state == "succeeded" {
            format!("Compiled with {}", plural(errors, "error"))
        } else {
            format!("Compile {state} with {}", plural(errors, "error"))
        };
        if !ok {
            out.push_str("The document is not fixed until a compile has 0 errors.\n");
        }
        ToolOutcome {
            ok,
            output: out,
            summary,
        }
    }

    async fn find_package(&self, args: &Value) -> ToolOutcome {
        let query = args["query"].as_str().unwrap_or_default();
        match self.ctx.db.tex_packages().search(query, 6).await {
            Ok(found) if found.is_empty() => ToolOutcome::ok(
                format!("No package matches “{query}”"),
                "No package in the TeX Live catalog matches.",
            ),
            Ok(found) => {
                let mut out = String::new();
                for p in &found {
                    let provides: Vec<&str> =
                        p.provides.iter().take(8).map(String::as_str).collect();
                    let description: String = p.description.chars().take(200).collect();
                    out.push_str(&format!(
                        "- {}: {} — {description} Provides: {}\n",
                        p.name,
                        p.title,
                        provides.join(", ")
                    ));
                }
                ToolOutcome::ok(format!("Looked up packages for “{query}”"), out)
            }
            Err(_) => ToolOutcome::fail(
                "Catalog unavailable",
                "The package catalog could not be searched.",
            ),
        }
    }

    /// Turns the working copy into suggestions in the live document.
    async fn finish(&self) -> Result<Option<Made>, ApiError> {
        let changed: Vec<&(Uuid, Doc)> =
            self.docs.iter().filter(|(_, d)| d.work != d.base).collect();
        if changed.is_empty() || !self.can_edit {
            return Ok(None);
        }
        let (doc, _) = texink_collab::load_project_doc(&self.ctx.db, self.project.id).await?;
        let mut made = Made {
            count: 0,
            conflicts: 0,
            files: Vec::new(),
        };
        let mut updates = Vec::new();
        for (id, d) in changed {
            let proposed = texink_collab::suggestions::propose(
                &doc,
                *id,
                &d.base,
                &d.work,
                self.user_id,
                &self.author_name,
                Some("ai"),
            )
            .map_err(ApiError::internal)?;
            if !proposed.ids.is_empty() {
                made.files.push(d.path.clone());
            }
            made.count += proposed.ids.len();
            made.conflicts += proposed.conflicts;
            updates.extend(proposed.updates);
        }
        if !updates.is_empty() {
            self.ctx
                .db
                .collab()
                .append(self.project.id, &updates, ORIGIN)
                .await?;
        }
        Ok(Some(made))
    }
}

impl Workbench for ProjectBench {
    fn describe(&self, name: &str, args: &Value) -> String {
        let path = args["path"].as_str().unwrap_or("a file");
        match name {
            "list_files" => "Looking at the project's files".into(),
            "read_file" => format!("Reading {path}"),
            "search" => format!(
                "Searching for “{}”",
                args["query"].as_str().unwrap_or_default()
            ),
            "edit_file" => format!("Editing {path}"),
            "write_file" => format!("Rewriting {path}"),
            "compile" => "Compiling".into(),
            "find_package" => format!(
                "Looking up “{}” in the package catalog",
                args["query"].as_str().unwrap_or_default()
            ),
            other => format!("Using {other}"),
        }
    }

    async fn call(&mut self, name: &str, args: Value) -> ToolOutcome {
        match name {
            "list_files" => self.list_files(),
            "read_file" => self.read_file(&args),
            "search" => self.search(&args),
            "edit_file" if self.can_edit => self.edit_file(&args),
            "write_file" if self.can_edit => self.write_file(&args),
            "compile" => self.compile().await,
            "find_package" => self.find_package(&args).await,
            other => ToolOutcome::fail(
                format!("Unknown tool {other}"),
                format!("There is no tool named {other}."),
            ),
        }
    }
}
