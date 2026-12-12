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
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use texink_ai::agent::{self, AgentEvent, Mode, Step, ToolOutcome, Turn, Workbench};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::ai::{ChatMessage, Conversation, TurnChange};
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
/// Files a message may point at, and how much of their text goes along.
const MAX_ATTACHED: usize = 10;
const ATTACHED_CHARS: usize = 30_000;
const ATTACHED_TOTAL_CHARS: usize = 80_000;
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Pause between the pieces of a live edit, so people see it typed.
const TYPING_PAUSE: Duration = Duration::from_millis(35);

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/ai/agent", post(run_agent))
        .route("/projects/{id}/ai/conversations", get(list_conversations))
        .route(
            "/projects/{id}/ai/conversations/{conversation}",
            get(get_conversation).delete(delete_conversation),
        )
        .route(
            "/projects/{id}/ai/conversations/{conversation}/messages/{message}/undo",
            post(undo_turn),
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
    /// Paths the user pointed at with `@` (at most 10). Their text goes to
    /// the agent with the message.
    #[serde(default)]
    pub files: Vec<String>,
    /// `agent` (default): write into the document live; `suggest`: changes
    /// become suggestions; `ask`: read only. Members who cannot edit get
    /// `suggest` (reviewers) or `ask` (viewers).
    #[serde(default)]
    pub mode: Mode,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UndoResult {
    /// Documents put back.
    pub files: Vec<String>,
    /// Changes left in place because people edited the same lines since.
    pub conflicts: usize,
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

/// Sends a message to the assistant and streams its work in the AI SDK UI
/// message stream protocol (v1): `start` (metadata: `conversation_id`,
/// `title`, `mode`), steps with text and dynamic tool parts, `data-edit`
/// (transient: a live edit is landing, to follow it), `data-suggestions`,
/// `data-undo` (`message_id` of a live turn that can be undone), then
/// `finish` or `error`, then `[DONE]`. In agent mode changes are written into
/// the live document while the member watches; in suggest mode they arrive
/// as suggestions (marked `origin: "ai"`); in ask mode the agent only reads.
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
    if request.files.len() > MAX_ATTACHED {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("point at {MAX_ATTACHED} files at most"),
        ));
    }
    let role = ProjectRole::from(project.role);
    let mode = match request.mode {
        _ if !principal.can_write() || !role.can_suggest() => Mode::Ask,
        Mode::Agent if !role.can_edit() => Mode::Suggest,
        other => other,
    };
    let can_edit = mode != Mode::Ask;
    let live = mode == Mode::Agent;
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
        .add_message(conversation.id, "user", &message, &json!([]), None)
        .await?;
    let author_name = ctx
        .db
        .users()
        .by_id(user)
        .await
        .map(|u| u.display_name)
        .unwrap_or_default();
    let (tx, rx) = mpsc::channel::<AgentEvent>(256);
    let mut bench =
        ProjectBench::load(&ctx, project, user, author_name, can_edit, live, tx.clone()).await?;

    let attached = bench.attachments(&request.files);
    let turn = Turn {
        message,
        file: request.file,
        selection: request.selection,
        attached,
        history,
        can_edit,
        live,
    };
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
        let mut changes: Vec<TurnChange> = Vec::new();
        match bench.finish().await {
            Ok(Finished::Suggested(made)) => {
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
            Ok(Finished::Live(list)) => changes = list,
            Ok(Finished::Nothing) => {}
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
        match task_ctx
            .db
            .ai()
            .add_message(
                conversation.id,
                "assistant",
                &text,
                &Value::Array(steps),
                Some(&changes),
            )
            .await
        {
            Ok(stored) if !changes.is_empty() => {
                let files: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
                let _ = tx
                    .send(AgentEvent::Data {
                        name: "undo".into(),
                        data: json!({ "message_id": stored.id, "files": files }),
                    })
                    .await;
            }
            Ok(_) => {}
            Err(e) => tracing::error!(error = %e, "could not store the assistant's answer"),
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

    let start = json!({
        "type": "start",
        "messageMetadata": {
            "conversation_id": conversation.id,
            "title": conversation.title,
            "mode": mode,
        },
    });
    let events = futures_util::stream::unfold(
        (rx, UiStream::default(), Some(start), false),
        |(mut rx, mut ui, mut first, ended)| async move {
            if let Some(start) = first.take() {
                let event = Event::default().data(start.to_string());
                return Some((vec![Ok::<_, Infallible>(event)], (rx, ui, first, ended)));
            }
            if ended {
                return None;
            }
            let (chunks, done) = match rx.recv().await {
                Some(event) => {
                    let done = matches!(event, AgentEvent::Done { .. } | AgentEvent::Error { .. });
                    (ui.chunks(event), done)
                }
                None => (
                    ui.chunks(AgentEvent::Error {
                        code: "internal".into(),
                        message: "the assistant stopped".into(),
                    }),
                    true,
                ),
            };
            let mut out: Vec<Result<Event, Infallible>> = chunks
                .into_iter()
                .map(|c| Ok(Event::default().data(c.to_string())))
                .collect();
            if done {
                out.push(Ok(Event::default().data("[DONE]")));
            }
            Some((out, (rx, ui, first, done)))
        },
    )
    .flat_map(futures_util::stream::iter);
    let mut response = Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response();
    response.headers_mut().insert(
        "x-vercel-ai-ui-message-stream",
        axum::http::HeaderValue::from_static("v1"),
    );
    Ok(response)
}

/// Turns agent events into AI SDK UI message stream chunks.
#[derive(Default)]
struct UiStream {
    text: Option<String>,
    blocks: u32,
}

impl UiStream {
    fn close_text(&mut self, out: &mut Vec<Value>) {
        if let Some(id) = self.text.take() {
            out.push(json!({ "type": "text-end", "id": id }));
        }
    }

    fn chunks(&mut self, event: AgentEvent) -> Vec<Value> {
        let mut out = Vec::new();
        match event {
            AgentEvent::Conversation { .. } => {}
            AgentEvent::StepStart => out.push(json!({ "type": "start-step" })),
            AgentEvent::StepEnd => {
                self.close_text(&mut out);
                out.push(json!({ "type": "finish-step" }));
            }
            AgentEvent::Delta { text } => {
                let id = match &self.text {
                    Some(id) => id.clone(),
                    None => {
                        self.blocks += 1;
                        let id = format!("text-{}", self.blocks);
                        out.push(json!({ "type": "text-start", "id": id }));
                        self.text = Some(id.clone());
                        id
                    }
                };
                out.push(json!({ "type": "text-delta", "id": id, "delta": text }));
            }
            AgentEvent::Tool {
                id,
                name,
                summary,
                input,
            } => {
                self.close_text(&mut out);
                out.push(json!({
                    "type": "tool-input-available",
                    "toolCallId": id,
                    "toolName": name,
                    "input": input,
                    "dynamic": true,
                    "title": summary,
                }));
            }
            AgentEvent::ToolDone {
                id,
                ok,
                summary,
                detail,
                ..
            } => out.push(json!({
                "type": "tool-output-available",
                "toolCallId": id,
                "output": { "ok": ok, "summary": summary, "detail": detail },
                "dynamic": true,
            })),
            AgentEvent::Data { name, data } => {
                // Live edit positions only steer the editor; keep them out of the message.
                let transient = name == "edit";
                out.push(
                    json!({ "type": format!("data-{name}"), "data": data, "transient": transient }),
                );
            }
            AgentEvent::Suggestions {
                count,
                conflicts,
                files,
            } => out.push(json!({
                "type": "data-suggestions",
                "data": { "count": count, "conflicts": conflicts, "files": files },
            })),
            AgentEvent::Done {
                millicredits,
                credits,
                ..
            } => {
                self.close_text(&mut out);
                out.push(json!({
                    "type": "message-metadata",
                    "messageMetadata": { "millicredits": millicredits, "credits": credits },
                }));
                out.push(json!({ "type": "finish", "finishReason": "stop" }));
            }
            AgentEvent::Error { code, message } => {
                self.close_text(&mut out);
                out.push(json!({
                    "type": "error",
                    "errorText": if code == "ai_credits" { "No AI credits left this month.".to_owned() } else { message },
                }));
            }
        }
        out
    }
}

/// Puts the documents a live turn changed back as they were, keeping what
/// people typed since where it does not touch the same lines.
#[utoipa::path(post, path = "/api/v1/projects/{id}/ai/conversations/{conversation}/messages/{message}/undo",
    tag = "ai", security(("bearer" = [])),
    params(("id" = Uuid, Path), ("conversation" = Uuid, Path), ("message" = Uuid, Path)),
    responses((status = 200, body = UndoResult), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn undo_turn(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, conversation, message)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Json<UndoResult>, ApiError> {
    principal.require_write()?;
    let user = principal.user_id();
    let project = member_project(&ctx, id, user).await?;
    if !ProjectRole::from(project.role).can_edit() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only editors can undo the assistant's changes",
        ));
    }
    // Conversations are private: this checks it is the caller's own.
    let conversation = ctx.db.ai().conversation(id, user, conversation).await?;
    let changes = ctx.db.ai().turn_changes(conversation.id, message).await?;
    if !ctx.db.ai().mark_undone(message).await? {
        return Err(ApiError::not_found("changes to undo"));
    }
    let (doc, _) = texink_collab::load_project_doc(&ctx.db, id).await?;
    let entries = ctx.db.files().list(id).await?;
    let mut result = UndoResult {
        files: Vec::new(),
        conflicts: 0,
    };
    let mut updates = Vec::new();
    for change in &changes {
        // A document deleted since has nothing to put back.
        if !entries.iter().any(|e| e.id == change.file_id) {
            continue;
        }
        let applied =
            texink_collab::live::apply(&doc, change.file_id, &change.after, &change.before, false);
        result.conflicts += applied.conflicts;
        if applied.applied > 0 {
            result.files.push(change.path.clone());
        }
        updates.extend(applied.updates);
    }
    if !updates.is_empty() {
        ctx.db.collab().append(id, &updates, ORIGIN).await?;
    }
    Ok(Json(result))
}

/// What a run left behind.
enum Finished {
    Nothing,
    Suggested(Made),
    /// Documents changed live: what they were before and after the turn.
    Live(Vec<TurnChange>),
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
    /// Edits go straight into the live document.
    live: bool,
    events: mpsc::Sender<AgentEvent>,
    /// Live mode: each changed document's text before the turn touched it.
    before: HashMap<Uuid, String>,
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
        live: bool,
        events: mpsc::Sender<AgentEvent>,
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
            live,
            events,
            before: HashMap::new(),
            docs,
            others,
            compiles: 0,
        })
    }

    /// The text of the files a message points at, within the size limits;
    /// `None` for binary files and unknown paths.
    fn attachments(&self, paths: &[String]) -> Vec<(String, Option<String>)> {
        let mut budget = ATTACHED_TOTAL_CHARS;
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        for path in paths {
            let path = path.trim().trim_start_matches("./").to_owned();
            if path.is_empty() || out.iter().any(|(p, _)| *p == path) {
                continue;
            }
            let text = self.doc(&path).map(|d| {
                let limit = ATTACHED_CHARS.min(budget);
                let count = d.work.chars().count();
                let mut text: String = d.work.chars().take(limit).collect();
                if count > limit {
                    text.push_str(&format!(
                        "\n(cut after {limit} of {count} characters; read_file shows the rest)"
                    ));
                }
                budget = budget.saturating_sub(count.min(limit));
                text
            });
            out.push((path, text));
        }
        out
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
        let detail = diff_detail(&doc.path, &doc.work, &next, line);
        let (added, removed) = (detail["added"].clone(), detail["removed"].clone());
        doc.work = next;
        ToolOutcome::ok(
            format!("Edited {} at line {line} (+{added} −{removed})", doc.path),
            format!(
                "Done. The passage at line {line} of {} was replaced.",
                doc.path
            ),
        )
        .with_detail(detail)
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
        let detail = diff_detail(&doc.path, &doc.work, content, 1);
        let (added, removed) = (detail["added"].clone(), detail["removed"].clone());
        doc.work = content.to_owned();
        ToolOutcome::ok(
            format!("Rewrote {} (+{added} −{removed})", doc.path),
            format!(
                "Done. {} now has {} lines.",
                doc.path,
                doc.work.lines().count()
            ),
        )
        .with_detail(detail)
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
            detail: None,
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

    /// Writes the working copy of one document into the live document,
    /// piece by piece, so people see it typed. Afterwards the copy matches
    /// the live text, including what people typed meanwhile.
    async fn publish(&mut self, path: &str) -> Result<usize, ApiError> {
        let path = path.trim().trim_start_matches("./").to_owned();
        let Some(index) = self.docs.iter().position(|(_, d)| d.path == path) else {
            return Ok(0);
        };
        let (id, base, work) = {
            let (id, d) = &self.docs[index];
            (*id, d.base.clone(), d.work.clone())
        };
        if base == work {
            return Ok(0);
        }
        let (doc, _) = texink_collab::load_project_doc(&self.ctx.db, self.project.id).await?;
        let current = texink_collab::text::read(&doc, id);
        self.before.entry(id).or_insert_with(|| current.clone());
        let applied = texink_collab::live::apply(&doc, id, &base, &work, true);
        if let Some(first) = applied.first {
            let after = texink_collab::text::read(&doc, id);
            let cut = usize::try_from(first).unwrap_or(0).min(after.len());
            let line = after.as_bytes()[..cut]
                .iter()
                .filter(|b| **b == b'\n')
                .count()
                + 1;
            let _ = self
                .events
                .send(AgentEvent::Data {
                    name: "edit".into(),
                    data: json!({ "file_id": id, "path": path, "line": line }),
                })
                .await;
        }
        let pieces = applied.updates.len();
        for (i, update) in applied.updates.into_iter().enumerate() {
            self.ctx
                .db
                .collab()
                .append(self.project.id, std::slice::from_ref(&update), ORIGIN)
                .await?;
            if i + 1 < pieces {
                tokio::time::sleep(TYPING_PAUSE).await;
            }
        }
        self.ctx
            .db
            .history()
            .note_edit(self.project.id, &[self.user_id])
            .await?;
        let now = texink_collab::text::read(&doc, id);
        if let Some((_, d)) = self.docs.get_mut(index) {
            d.base = now.clone();
            d.work = now;
        }
        Ok(applied.conflicts)
    }

    /// What the run leaves: live changes to record, or the working copy
    /// turned into suggestions in the live document.
    async fn finish(&self) -> Result<Finished, ApiError> {
        if self.live {
            if self.before.is_empty() {
                return Ok(Finished::Nothing);
            }
            let (doc, _) = texink_collab::load_project_doc(&self.ctx.db, self.project.id).await?;
            let changes = self
                .docs
                .iter()
                .filter_map(|(id, d)| {
                    let before = self.before.get(id)?;
                    let after = texink_collab::text::read(&doc, *id);
                    (after != *before).then(|| TurnChange {
                        file_id: *id,
                        path: d.path.clone(),
                        before: before.clone(),
                        after,
                    })
                })
                .collect();
            return Ok(Finished::Live(changes));
        }
        let changed: Vec<&(Uuid, Doc)> =
            self.docs.iter().filter(|(_, d)| d.work != d.base).collect();
        if changed.is_empty() || !self.can_edit {
            return Ok(Finished::Nothing);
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
        Ok(Finished::Suggested(made))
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
            "edit_file" | "write_file" if self.can_edit => {
                let mut outcome = if name == "edit_file" {
                    self.edit_file(&args)
                } else {
                    self.write_file(&args)
                };
                if outcome.ok && self.live {
                    let path = args["path"].as_str().unwrap_or_default();
                    match self.publish(path).await {
                        Ok(0) => {}
                        Ok(conflicts) => outcome.output.push_str(&format!(
                            "\nNote: {conflicts} change(s) were not applied because someone \
                             edited the same lines meanwhile; read the file again."
                        )),
                        Err(error) => {
                            tracing::error!(%error, "could not write the assistant's edit");
                            return ToolOutcome::fail(
                                "Could not write the change",
                                "The change could not be written to the document.",
                            );
                        }
                    }
                }
                outcome
            }
            "compile" => self.compile().await,
            "find_package" => self.find_package(&args).await,
            other => ToolOutcome::fail(
                format!("Unknown tool {other}"),
                format!("There is no tool named {other}."),
            ),
        }
    }
}

/// Lines added and removed by an edit, and a short preview of the change.
fn diff_detail(path: &str, old: &str, new: &str, line: usize) -> Value {
    use similar::{ChangeTag, TextDiff};
    let diff = TextDiff::from_lines(old, new);
    let (mut added, mut removed) = (0usize, 0usize);
    let mut preview = Vec::new();
    for change in diff.iter_all_changes() {
        let sign = match change.tag() {
            ChangeTag::Insert => {
                added += 1;
                "+"
            }
            ChangeTag::Delete => {
                removed += 1;
                "-"
            }
            ChangeTag::Equal => continue,
        };
        if preview.len() < 12 {
            let text: String = change
                .value()
                .trim_end_matches('\n')
                .chars()
                .take(160)
                .collect();
            preview.push(format!("{sign}{text}"));
        }
    }
    json!({
        "path": path,
        "line": line,
        "added": added,
        "removed": removed,
        "preview": preview,
        "more": (added + removed).saturating_sub(preview.len()),
    })
}
