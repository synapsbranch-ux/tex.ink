//! OpenRouter chat completions with streaming (server-sent events).
//!
//! One request becomes a channel of [`StreamEvent`]s. A background task reads
//! the response to its end even when the receiver goes away, so the final
//! usage (and cost) is always known and the call can be billed.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Self::text(Role::System, text)
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::text(Role::User, text)
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self::text(Role::Assistant, text)
    }

    pub fn tool_result(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: Role::Tool,
            content: Some(text.into()),
            tool_calls: Vec::new(),
            tool_call_id: Some(id.into()),
        }
    }

    fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            content: Some(text.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub function: FunctionCall,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    /// JSON text, as the model wrote it.
    pub arguments: String,
}

/// A tool the model may call: a JSON schema for its arguments.
#[derive(Debug, Clone, Serialize)]
pub struct Tool {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub function: ToolSpec,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

impl Tool {
    pub fn function(name: &str, description: &str, parameters: serde_json::Value) -> Self {
        Self {
            kind: "function",
            function: ToolSpec {
                name: name.into(),
                description: description.into(),
                parameters,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    pub stream: bool,
}

/// Tokens and provider cost of a finished call.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    /// Cost in micro-USD.
    pub cost_micro_usd: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// Text as the model writes it.
    Text(String),
    /// The whole call, once finished.
    Finished(Completion),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    pub usage: Option<Usage>,
    /// The model that answered (OpenRouter may route).
    pub model: Option<String>,
    /// Set when the stream failed part way; text and usage hold what arrived.
    pub error: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum OpenRouterError {
    #[error("no OpenRouter API key is configured")]
    NotConfigured,
    #[error("could not reach OpenRouter: {0}")]
    Transport(String),
    #[error("OpenRouter answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("the model stream failed: {0}")]
    Stream(String),
    #[error("the model took too long")]
    Timeout,
}

/// What OpenRouter says about a key (`GET /key`).
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct KeyInfo {
    #[serde(default)]
    pub label: Option<String>,
    /// Spending limit in USD, if the key has one.
    #[serde(default)]
    pub limit: Option<f64>,
    /// USD spent with the key so far.
    #[serde(default)]
    pub usage: Option<f64>,
}

#[derive(Clone)]
pub struct OpenRouter {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    referer: String,
}

impl std::fmt::Debug for OpenRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenRouter")
            .field("base_url", &self.base_url)
            .field("configured", &self.configured())
            .finish_non_exhaustive()
    }
}

impl OpenRouter {
    pub fn new(base_url: &str, api_key: &str, referer: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default();
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            api_key: api_key.to_owned(),
            referer: referer.to_owned(),
        }
    }

    pub fn configured(&self) -> bool {
        !self.api_key.is_empty()
    }

    /// The same client, paying with another key (a member's own).
    pub fn with_key(&self, api_key: &str) -> Self {
        Self {
            api_key: api_key.to_owned(),
            ..self.clone()
        }
    }

    /// Asks OpenRouter whether the key works, without spending anything.
    pub async fn check_key(&self) -> Result<KeyInfo, OpenRouterError> {
        if !self.configured() {
            return Err(OpenRouterError::NotConfigured);
        }
        let response = self
            .http
            .get(format!("{}/key", self.base_url))
            .bearer_auth(&self.api_key)
            .header("HTTP-Referer", &self.referer)
            .header("X-Title", "TexInk")
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    OpenRouterError::Timeout
                } else {
                    OpenRouterError::Transport(e.without_url().to_string())
                }
            })?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(OpenRouterError::Status {
                status: status.as_u16(),
                message: error_message(&body).unwrap_or_else(|| status.to_string()),
            });
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            data: KeyInfo,
        }
        serde_json::from_str::<Envelope>(&body)
            .map(|e| e.data)
            .map_err(|e| OpenRouterError::Stream(format!("unreadable key answer: {e}")))
    }

    /// Starts a streaming call. Events arrive on the returned channel; the
    /// last one is always `Finished`, with `error` set if the stream broke
    /// off (its usage is still billed). The call runs to its end (or
    /// `timeout`) even if the receiver is dropped.
    pub async fn stream(
        &self,
        mut request: ChatRequest,
        timeout: Duration,
    ) -> Result<mpsc::Receiver<StreamEvent>, OpenRouterError> {
        if !self.configured() {
            return Err(OpenRouterError::NotConfigured);
        }
        request.stream = true;
        let response = self
            .http
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
            .header("HTTP-Referer", &self.referer)
            .header("X-Title", "TexInk")
            .json(&request)
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    OpenRouterError::Timeout
                } else {
                    OpenRouterError::Transport(e.without_url().to_string())
                }
            })?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(OpenRouterError::Status {
                status: status.as_u16(),
                message: error_message(&body).unwrap_or_else(|| status.to_string()),
            });
        }
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(read_stream(response, tx));
        Ok(rx)
    }
}

/// An image from the image model.
#[derive(Debug, Clone)]
pub struct Image {
    pub bytes: Vec<u8>,
    /// `image/png`, `image/jpeg` or `image/webp`.
    pub media_type: String,
    pub usage: Usage,
}

/// Largest image accepted from the provider.
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Deserialize)]
struct ImagesResponse {
    #[serde(default)]
    data: Vec<ImageItem>,
    #[serde(default)]
    usage: Option<ImageUsage>,
}

#[derive(Deserialize)]
struct ImageItem {
    #[serde(default)]
    b64_json: Option<String>,
    #[serde(default)]
    media_type: Option<String>,
}

#[derive(Deserialize)]
struct ImageUsage {
    #[serde(default)]
    prompt_tokens: i32,
    #[serde(default)]
    completion_tokens: i32,
    #[serde(default)]
    cost: f64,
}

impl OpenRouter {
    /// Generates one PNG image (`POST /images`, base64 answer).
    /// `references` are images the result should follow (style, subject,
    /// composition), as `data:` URLs; sent as `input_references`.
    pub async fn image(
        &self,
        model: &str,
        prompt: &str,
        aspect_ratio: &str,
        references: &[String],
        timeout: Duration,
    ) -> Result<Image, OpenRouterError> {
        if !self.configured() {
            return Err(OpenRouterError::NotConfigured);
        }
        let mut body = serde_json::json!({
            "model": model,
            "prompt": prompt,
            "n": 1,
            "aspect_ratio": aspect_ratio,
            "response_format": "b64_json",
            "output_format": "png",
        });
        if !references.is_empty() {
            body["input_references"] = references
                .iter()
                .map(|url| serde_json::json!({ "type": "image_url", "image_url": { "url": url } }))
                .collect();
        }
        let response = self
            .http
            .post(format!("{}/images", self.base_url))
            .bearer_auth(&self.api_key)
            .header("HTTP-Referer", &self.referer)
            .header("X-Title", "TexInk")
            .json(&body)
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    OpenRouterError::Timeout
                } else {
                    OpenRouterError::Transport(e.without_url().to_string())
                }
            })?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|e| OpenRouterError::Transport(e.without_url().to_string()))?;
        if !status.is_success() {
            let text = String::from_utf8_lossy(&body);
            return Err(OpenRouterError::Status {
                status: status.as_u16(),
                message: error_message(&text).unwrap_or_else(|| status.to_string()),
            });
        }
        let parsed: ImagesResponse = serde_json::from_slice(&body)
            .map_err(|e| OpenRouterError::Stream(format!("unreadable image answer: {e}")))?;
        let usage = parsed.usage.map_or_else(Usage::default, |u| Usage {
            prompt_tokens: u.prompt_tokens,
            completion_tokens: u.completion_tokens,
            cost_micro_usd: usd_to_micro(u.cost),
        });
        let item = parsed
            .data
            .into_iter()
            .find(|d| d.b64_json.is_some())
            .ok_or_else(|| OpenRouterError::Stream("the model returned no image".into()))?;
        let encoded = item.b64_json.unwrap_or_default();
        if encoded.len() > MAX_IMAGE_BYTES * 4 / 3 + 4 {
            return Err(OpenRouterError::Stream("the image is too large".into()));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .map_err(|_| OpenRouterError::Stream("the image is not valid base64".into()))?;
        let media_type = sniff(&bytes).ok_or_else(|| {
            OpenRouterError::Stream("the answer is not a PNG, JPEG or WebP image".into())
        })?;
        if item.media_type.as_deref().is_some_and(|m| m != media_type) {
            tracing::debug!(declared = ?item.media_type, media_type, "image type differs from the declared one");
        }
        Ok(Image {
            bytes,
            media_type: media_type.to_owned(),
            usage,
        })
    }
}

/// The media type of image bytes, by their signature.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

async fn read_stream(mut response: reqwest::Response, tx: mpsc::Sender<StreamEvent>) {
    let mut sse = SseParser::default();
    let mut acc = Accumulator::default();
    let result = loop {
        match response.chunk().await {
            Ok(Some(bytes)) => {
                let mut failed = None;
                for data in sse.push(&bytes) {
                    match acc.apply(&data) {
                        Ok(Some(text)) => {
                            // The receiver may be gone; keep reading for the usage.
                            let _ = tx.send(StreamEvent::Text(text)).await;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                if let Some(e) = failed {
                    break Err(e);
                }
                if acc.done {
                    break Ok(());
                }
            }
            Ok(None) => break Ok(()),
            Err(e) if e.is_timeout() => break Err(OpenRouterError::Timeout),
            Err(e) => break Err(OpenRouterError::Transport(e.without_url().to_string())),
        }
    };
    let mut completion = acc.finish();
    if let Err(e) = result {
        completion.error = Some(e.to_string());
    }
    let _ = tx.send(StreamEvent::Finished(completion)).await;
}

/// Pulls `data:` payloads out of a server-sent event stream. Comment lines
/// (`: OPENROUTER PROCESSING`) and other fields are skipped.
#[derive(Default)]
pub struct SseParser {
    buffer: Vec<u8>,
    data: Vec<String>,
}

impl SseParser {
    /// Feeds bytes; returns the payloads of every event completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(bytes);
        let mut events = Vec::new();
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(self.data.join("\n"));
                    self.data.clear();
                }
            } else if let Some(value) = line.strip_prefix("data:") {
                self.data
                    .push(value.strip_prefix(' ').unwrap_or(value).to_owned());
            }
        }
        events
    }
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<ChunkChoice>,
    usage: Option<ChunkUsage>,
    error: Option<ChunkError>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct ChunkChoice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct Delta {
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ToolCallDelta>,
}

#[derive(Deserialize)]
struct ToolCallDelta {
    #[serde(default)]
    index: usize,
    id: Option<String>,
    function: Option<FunctionDelta>,
}

#[derive(Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Deserialize)]
struct ChunkUsage {
    #[serde(default)]
    prompt_tokens: i64,
    #[serde(default)]
    completion_tokens: i64,
    /// USD.
    #[serde(default)]
    cost: f64,
}

#[derive(Deserialize)]
struct ChunkError {
    message: Option<String>,
}

/// Builds the completion from chunks.
#[derive(Default)]
pub struct Accumulator {
    text: String,
    tools: BTreeMap<usize, ToolCall>,
    finish_reason: Option<String>,
    usage: Option<Usage>,
    model: Option<String>,
    done: bool,
}

impl Accumulator {
    /// Applies one event payload; returns new text, if any.
    pub fn apply(&mut self, data: &str) -> Result<Option<String>, OpenRouterError> {
        if data.trim() == "[DONE]" {
            self.done = true;
            return Ok(None);
        }
        let chunk: Chunk = serde_json::from_str(data)
            .map_err(|e| OpenRouterError::Stream(format!("unreadable chunk: {e}")))?;
        if let Some(error) = chunk.error {
            return Err(OpenRouterError::Stream(
                error.message.unwrap_or_else(|| "unknown error".into()),
            ));
        }
        if chunk.model.is_some() {
            self.model = chunk.model;
        }
        if let Some(u) = chunk.usage {
            self.usage = Some(Usage {
                prompt_tokens: i32::try_from(u.prompt_tokens).unwrap_or(i32::MAX),
                completion_tokens: i32::try_from(u.completion_tokens).unwrap_or(i32::MAX),
                cost_micro_usd: usd_to_micro(u.cost),
            });
        }
        let mut new_text = String::new();
        for choice in chunk.choices {
            if let Some(text) = choice.delta.content {
                new_text.push_str(&text);
            }
            for delta in choice.delta.tool_calls {
                let call = self.tools.entry(delta.index).or_insert_with(|| ToolCall {
                    id: String::new(),
                    kind: "function".into(),
                    function: FunctionCall {
                        name: String::new(),
                        arguments: String::new(),
                    },
                });
                if let Some(id) = delta.id {
                    call.id = id;
                }
                if let Some(f) = delta.function {
                    if let Some(name) = f.name {
                        call.function.name.push_str(&name);
                    }
                    if let Some(args) = f.arguments {
                        call.function.arguments.push_str(&args);
                    }
                }
            }
            if choice.finish_reason.is_some() {
                self.finish_reason = choice.finish_reason;
            }
        }
        self.text.push_str(&new_text);
        Ok((!new_text.is_empty()).then_some(new_text))
    }

    pub fn finish(&mut self) -> Completion {
        Completion {
            text: std::mem::take(&mut self.text),
            tool_calls: std::mem::take(&mut self.tools).into_values().collect(),
            finish_reason: self.finish_reason.take(),
            usage: self.usage,
            model: self.model.take(),
            error: None,
        }
    }
}

fn usd_to_micro(usd: f64) -> i64 {
    if usd.is_finite() && usd > 0.0 {
        // Costs are far below i64::MAX micro-USD.
        #[allow(clippy::cast_possible_truncation)]
        let micro = (usd * 1_000_000.0).ceil() as i64;
        micro
    } else {
        0
    }
}

fn error_message(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value["error"]["message"].as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parses_events_split_anywhere() {
        let stream = ": OPENROUTER PROCESSING\n\ndata: {\"a\":1}\n\ndata: [DONE]\n\n";
        for split in 0..stream.len() {
            let mut p = SseParser::default();
            let mut out = p.push(&stream.as_bytes()[..split]);
            out.extend(p.push(&stream.as_bytes()[split..]));
            assert_eq!(
                out,
                vec!["{\"a\":1}".to_owned(), "[DONE]".to_owned()],
                "split at {split}"
            );
        }
    }

    #[test]
    fn keeps_multibyte_text_whole() {
        let stream = "data: {\"t\":\"é\"}\r\n\r\n".as_bytes();
        let mut p = SseParser::default();
        let mut out = p.push(&stream[..14]);
        out.extend(p.push(&stream[14..]));
        assert_eq!(out, vec!["{\"t\":\"é\"}".to_owned()]);
    }

    #[test]
    fn accumulates_text_tools_and_usage() {
        let mut acc = Accumulator::default();
        let text = acc
            .apply(r#"{"model":"m","choices":[{"delta":{"content":"Hel"}}]}"#)
            .unwrap();
        assert_eq!(text.as_deref(), Some("Hel"));
        acc.apply(r#"{"choices":[{"delta":{"content":"lo","tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#).unwrap();
        acc.apply(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"a.tex\"}"}}]},"finish_reason":"tool_calls"}]}"#).unwrap();
        acc.apply(
            r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5,"cost":0.0012345}}"#,
        )
        .unwrap();
        acc.apply("[DONE]").unwrap();
        assert!(acc.done);
        let c = acc.finish();
        assert_eq!(c.text, "Hello");
        assert_eq!(c.tool_calls.len(), 1);
        assert_eq!(c.tool_calls[0].id, "c1");
        assert_eq!(c.tool_calls[0].function.name, "read_file");
        assert_eq!(c.tool_calls[0].function.arguments, "{\"path\":\"a.tex\"}");
        assert_eq!(c.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(c.model.as_deref(), Some("m"));
        assert_eq!(
            c.usage,
            Some(Usage {
                prompt_tokens: 12,
                completion_tokens: 5,
                cost_micro_usd: 1235
            })
        );
    }

    #[test]
    fn a_mid_stream_error_fails() {
        let mut acc = Accumulator::default();
        let e = acc
            .apply(r#"{"error":{"message":"provider overloaded"},"choices":[]}"#)
            .unwrap_err();
        assert!(e.to_string().contains("provider overloaded"));
    }
}
