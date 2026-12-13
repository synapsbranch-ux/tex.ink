//! Zotero client: connecting a Zotero account with OAuth 1.0a, the
//! libraries and collections it can read, and items exported as BibTeX
//! through the Zotero Web API v3.
//!
//! Zotero's OAuth exchange ends with an API key (the access token secret)
//! scoped to what the person allowed on zotero.org; every later call sends
//! it as `Zotero-API-Key`. TexInk asks for read access only.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;

/// Items fetched per request (the API's maximum).
pub const PAGE: usize = 100;
/// Most items TexInk syncs from one library or collection.
pub const MAX_ITEMS: usize = 5_000;
/// Most item keys asked for in one `itemKey` request.
const KEYS_PER_REQUEST: usize = 50;

#[derive(Debug, Clone)]
pub struct ZoteroSettings {
    /// OAuth client key of the TexInk application registered on zotero.org.
    pub client_key: String,
    pub client_secret: String,
    /// Web API base, `https://api.zotero.org`.
    pub api_url: String,
    /// OAuth base, `https://www.zotero.org`.
    pub web_url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ZoteroError {
    /// Zotero answered with an error status. `retry_after` is the wait
    /// Zotero asked for, in seconds (`Retry-After` or `Backoff`).
    #[error("Zotero answered {status}: {message}")]
    Status {
        status: u16,
        message: String,
        retry_after: Option<u64>,
    },
    #[error("Zotero could not be reached: {0}")]
    Network(String),
    #[error("Zotero sent an unexpected answer: {0}")]
    Decode(String),
    /// The OAuth exchange was refused.
    #[error("Zotero refused the authorization: {0}")]
    Authorization(String),
    #[error("the selection has more than {MAX_ITEMS} items")]
    TooMany,
}

impl ZoteroError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// How long Zotero asked us to wait, if it did.
    pub fn retry_after(&self) -> Option<u64> {
        match self {
            Self::Status { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

pub type ZoteroResult<T> = Result<T, ZoteroError>;

/// A personal library (`users/<id>`) or a group library (`groups/<id>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    User,
    Group,
}

impl LibraryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Group => "group",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "group" => Some(Self::Group),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Library {
    pub kind: LibraryKind,
    pub id: i64,
}

impl Library {
    fn prefix(self) -> String {
        match self.kind {
            LibraryKind::User => format!("/users/{}", self.id),
            LibraryKind::Group => format!("/groups/{}", self.id),
        }
    }
}

/// The key an OAuth exchange produced.
#[derive(Clone)]
pub struct ZoteroKey {
    pub api_key: String,
    pub user_id: i64,
    pub username: String,
}

impl std::fmt::Debug for ZoteroKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZoteroKey")
            .field("user_id", &self.user_id)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// A temporary OAuth token, before the person allows access.
#[derive(Clone)]
pub struct RequestToken {
    pub token: String,
    pub secret: String,
}

impl std::fmt::Debug for RequestToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestToken").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Collection {
    pub key: String,
    pub name: String,
    pub parent: Option<String>,
}

/// One bibliographic item with its BibTeX export.
#[derive(Debug, Clone)]
pub struct Item {
    pub key: String,
    pub version: i64,
    pub item_type: String,
    pub title: String,
    /// "Smith and Jones", "Smith et al." as Zotero summarizes them.
    pub creators: String,
    pub year: Option<String>,
    /// A key pinned in the item's Extra field (`Citation Key: …`).
    pub pinned_key: Option<String>,
    /// Zotero's BibTeX export of the item.
    pub bibtex: String,
}

/// Items of a selection, or nothing when it did not change.
#[derive(Debug)]
pub enum Items {
    NotModified,
    Changed { version: i64, items: Vec<Item> },
}

#[derive(Clone)]
pub struct Zotero {
    http: reqwest::Client,
    settings: ZoteroSettings,
}

impl std::fmt::Debug for Zotero {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zotero")
            .field("api_url", &self.settings.api_url)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct RawGroup {
    id: i64,
    data: RawGroupData,
}

#[derive(Deserialize)]
struct RawGroupData {
    name: String,
}

#[derive(Deserialize)]
struct RawCollection {
    key: String,
    data: RawCollectionData,
}

#[derive(Deserialize)]
struct RawCollectionData {
    name: String,
    #[serde(rename = "parentCollection")]
    parent: serde_json::Value,
}

#[derive(Deserialize)]
struct RawItem {
    key: String,
    version: i64,
    #[serde(default)]
    meta: RawMeta,
    data: RawItemData,
    #[serde(default)]
    bibtex: String,
}

#[derive(Deserialize, Default)]
struct RawMeta {
    #[serde(rename = "creatorSummary", default)]
    creator_summary: Option<String>,
    #[serde(rename = "parsedDate", default)]
    parsed_date: Option<String>,
}

#[derive(Deserialize)]
struct RawItemData {
    #[serde(rename = "itemType")]
    item_type: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    extra: Option<String>,
}

impl From<RawItem> for Item {
    fn from(raw: RawItem) -> Self {
        let year = raw
            .meta
            .parsed_date
            .as_deref()
            .and_then(|d| d.get(..4))
            .filter(|y| y.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_owned);
        Item {
            pinned_key: raw.data.extra.as_deref().and_then(pinned_key),
            key: raw.key,
            version: raw.version,
            item_type: raw.data.item_type,
            title: raw.data.title.unwrap_or_default(),
            creators: raw.meta.creator_summary.unwrap_or_default(),
            year,
            bibtex: raw.bibtex,
        }
    }
}

/// A citation key pinned in Extra (`Citation Key: …`, as Zotero 7 and
/// Better BibTeX write it).
pub fn pinned_key(extra: &str) -> Option<String> {
    extra.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let name = name.trim().to_ascii_lowercase();
        if name != "citation key" && name != "citationkey" {
            return None;
        }
        let value = value.trim();
        valid_citekey(value).then(|| value.to_owned())
    })
}

/// Characters BibTeX and biber accept in a key without trouble.
pub fn valid_citekey(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 100
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.' | '+' | '/'))
}

/// The key of the first entry of a BibTeX export.
pub fn bibtex_key(bibtex: &str) -> Option<&str> {
    let at = bibtex.find('@')?;
    let open = at + bibtex[at..].find('{')?;
    let rest = &bibtex[open + 1..];
    let end = rest.find(',')?;
    Some(rest[..end].trim())
}

/// The export with its key replaced.
pub fn with_key(bibtex: &str, key: &str) -> Option<String> {
    let at = bibtex.find('@')?;
    let open = at + bibtex[at..].find('{')?;
    let end = open + 1 + bibtex[open + 1..].find(',')?;
    Some(format!(
        "{}{{{key}{}",
        bibtex[at..open].trim(),
        bibtex[end..].trim_end()
    ))
}

/// RFC 3986 percent-encoding as OAuth 1.0a wants it.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form_value(body: &str, key: &str) -> Option<String> {
    body.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (decode(k) == key).then(|| decode(v))
    })
}

/// The OAuth 1.0a `Authorization` header (HMAC-SHA1).
#[allow(clippy::too_many_arguments)]
fn oauth_header(
    method: &str,
    url: &str,
    consumer_key: &str,
    consumer_secret: &str,
    token: Option<(&str, &str)>,
    extra: &[(&str, &str)],
    nonce: &str,
    timestamp: i64,
) -> String {
    let timestamp = timestamp.to_string();
    let mut params: Vec<(String, String)> = vec![
        ("oauth_consumer_key".into(), consumer_key.into()),
        ("oauth_nonce".into(), nonce.into()),
        ("oauth_signature_method".into(), "HMAC-SHA1".into()),
        ("oauth_timestamp".into(), timestamp),
    ];
    if let Some((t, _)) = token {
        params.push(("oauth_token".into(), t.into()));
    }
    for (k, v) in extra {
        params.push(((*k).into(), (*v).into()));
    }
    let mut encoded: Vec<(String, String)> =
        params.iter().map(|(k, v)| (encode(k), encode(v))).collect();
    encoded.sort();
    let normalized = encoded
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let base = format!("{method}&{}&{}", encode(url), encode(&normalized));
    let key = format!(
        "{}&{}",
        encode(consumer_secret),
        encode(token.map(|(_, s)| s).unwrap_or(""))
    );
    let signature = match Hmac::<Sha1>::new_from_slice(key.as_bytes()) {
        Ok(mut mac) => {
            mac.update(base.as_bytes());
            STANDARD.encode(mac.finalize().into_bytes())
        }
        Err(_) => String::new(),
    };
    params.push(("oauth_signature".into(), signature));
    let fields = params
        .iter()
        .map(|(k, v)| format!("{}=\"{}\"", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("OAuth {fields}")
}

fn nonce() -> ZoteroResult<String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|e| ZoteroError::Network(e.to_string()))?;
    Ok(hex::encode(raw))
}

fn wait_header(response: &reqwest::Response) -> Option<u64> {
    ["Retry-After", "Backoff"].iter().find_map(|name| {
        response
            .headers()
            .get(*name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
    })
}

impl Zotero {
    pub fn new(settings: ZoteroSettings) -> ZoteroResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent("TexInk")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ZoteroError::Network(e.to_string()))?;
        let mut settings = settings;
        settings.api_url = settings.api_url.trim_end_matches('/').to_owned();
        settings.web_url = settings.web_url.trim_end_matches('/').to_owned();
        Ok(Self { http, settings })
    }

    pub fn settings(&self) -> &ZoteroSettings {
        &self.settings
    }

    async fn oauth_post(
        &self,
        path: &str,
        token: Option<(&str, &str)>,
        extra: &[(&str, &str)],
    ) -> ZoteroResult<String> {
        let url = format!("{}{path}", self.settings.web_url);
        let header = oauth_header(
            "POST",
            &url,
            &self.settings.client_key,
            &self.settings.client_secret,
            token,
            extra,
            &nonce()?,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
        let response = self
            .http
            .post(&url)
            .header("Authorization", header)
            .send()
            .await
            .map_err(|e| ZoteroError::Network(e.to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| ZoteroError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(ZoteroError::Authorization(format!(
                "status {}",
                status.as_u16()
            )));
        }
        Ok(body)
    }

    /// Step 1: a temporary token, with where Zotero sends the person back.
    pub async fn request_token(&self, callback: &str) -> ZoteroResult<RequestToken> {
        let body = self
            .oauth_post("/oauth/request", None, &[("oauth_callback", callback)])
            .await?;
        match (
            form_value(&body, "oauth_token"),
            form_value(&body, "oauth_token_secret"),
        ) {
            (Some(token), Some(secret)) if !token.is_empty() => Ok(RequestToken { token, secret }),
            _ => Err(ZoteroError::Authorization("no request token".into())),
        }
    }

    /// Step 2: the zotero.org page where the person allows read access.
    pub fn authorize_url(&self, token: &str) -> String {
        format!(
            "{}/oauth/authorize?oauth_token={}&library_access=1&notes_access=0&write_access=0&all_groups=read&name={}",
            self.settings.web_url,
            encode(token),
            encode("TexInk")
        )
    }

    /// Step 3: trades the allowed token for the person's API key.
    pub async fn access_token(
        &self,
        request: &RequestToken,
        verifier: &str,
    ) -> ZoteroResult<ZoteroKey> {
        let body = self
            .oauth_post(
                "/oauth/access",
                Some((&request.token, &request.secret)),
                &[("oauth_verifier", verifier)],
            )
            .await?;
        let api_key = form_value(&body, "oauth_token_secret").unwrap_or_default();
        let user_id = form_value(&body, "userID").and_then(|v| v.parse::<i64>().ok());
        match user_id {
            Some(user_id) if !api_key.is_empty() => Ok(ZoteroKey {
                api_key,
                user_id,
                username: form_value(&body, "username").unwrap_or_default(),
            }),
            _ => Err(ZoteroError::Authorization("no key in the answer".into())),
        }
    }

    fn get(&self, key: &str, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}{path}", self.settings.api_url))
            .header("Zotero-API-Key", key)
            .header("Zotero-API-Version", "3")
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> ZoteroResult<reqwest::Response> {
        let response = request
            .send()
            .await
            .map_err(|e| ZoteroError::Network(e.to_string()))?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 304 {
            return Ok(response);
        }
        let retry_after = wait_header(&response);
        let message = response.text().await.unwrap_or_default();
        Err(ZoteroError::Status {
            status: status.as_u16(),
            message: message.chars().take(200).collect(),
            retry_after,
        })
    }

    async fn json<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> ZoteroResult<T> {
        response
            .json()
            .await
            .map_err(|e| ZoteroError::Decode(e.to_string()))
    }

    /// Group libraries the person belongs to.
    pub async fn groups(&self, key: &str, user_id: i64) -> ZoteroResult<Vec<Group>> {
        let response = self
            .send(
                self.get(key, &format!("/users/{user_id}/groups"))
                    .query(&[("limit", "100")]),
            )
            .await?;
        let raw: Vec<RawGroup> = Self::json(response).await?;
        Ok(raw
            .into_iter()
            .map(|g| Group {
                id: g.id,
                name: g.data.name,
            })
            .collect())
    }

    /// Every collection of a library (paged through).
    pub async fn collections(&self, key: &str, library: Library) -> ZoteroResult<Vec<Collection>> {
        let mut out = Vec::new();
        loop {
            let start = out.len().to_string();
            let response = self
                .send(
                    self.get(key, &format!("{}/collections", library.prefix()))
                        .query(&[("limit", "100"), ("start", start.as_str())]),
                )
                .await?;
            let raw: Vec<RawCollection> = Self::json(response).await?;
            let n = raw.len();
            out.extend(raw.into_iter().map(|c| Collection {
                key: c.key,
                name: c.data.name,
                parent: c.data.parent.as_str().map(str::to_owned),
            }));
            if n < PAGE || out.len() >= 2_000 {
                return Ok(out);
            }
        }
    }

    /// Top-level items of a library or one collection, with their BibTeX,
    /// unless the library has not changed since `since`.
    pub async fn items(
        &self,
        key: &str,
        library: Library,
        collection: Option<&str>,
        since: Option<i64>,
    ) -> ZoteroResult<Items> {
        let path = match collection {
            Some(c) => format!("{}/collections/{}/items/top", library.prefix(), encode(c)),
            None => format!("{}/items/top", library.prefix()),
        };
        let mut items = Vec::new();
        let mut version = 0;
        loop {
            let start = items.len().to_string();
            let mut request = self.get(key, &path).query(&[
                ("format", "json"),
                ("include", "data,bibtex"),
                ("limit", "100"),
                ("start", start.as_str()),
                ("sort", "dateAdded"),
            ]);
            if let (Some(v), true) = (since, items.is_empty()) {
                request = request.header("If-Modified-Since-Version", v.to_string());
            }
            let response = self.send(request).await?;
            if response.status().as_u16() == 304 {
                return Ok(Items::NotModified);
            }
            if items.is_empty() {
                version = response
                    .headers()
                    .get("Last-Modified-Version")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            }
            let raw: Vec<RawItem> = Self::json(response).await?;
            let n = raw.len();
            items.extend(raw.into_iter().map(Item::from));
            if items.len() > MAX_ITEMS {
                return Err(ZoteroError::TooMany);
            }
            if n < PAGE {
                break;
            }
        }
        items.retain(|i| is_reference(&i.item_type));
        Ok(Items::Changed { version, items })
    }

    /// Items by key (any of them may be gone).
    pub async fn items_by_key(
        &self,
        key: &str,
        library: Library,
        keys: &[String],
    ) -> ZoteroResult<Vec<Item>> {
        let mut out = Vec::new();
        for chunk in keys.chunks(KEYS_PER_REQUEST) {
            let joined = chunk.join(",");
            let response = self
                .send(
                    self.get(key, &format!("{}/items", library.prefix()))
                        .query(&[
                            ("format", "json"),
                            ("include", "data,bibtex"),
                            ("itemKey", joined.as_str()),
                            ("limit", "100"),
                        ]),
                )
                .await?;
            let raw: Vec<RawItem> = Self::json(response).await?;
            out.extend(raw.into_iter().map(Item::from));
        }
        out.retain(|i| is_reference(&i.item_type));
        Ok(out)
    }

    /// Quick search (titles, creators, years) over a whole library.
    pub async fn search(
        &self,
        key: &str,
        library: Library,
        query: &str,
        limit: usize,
    ) -> ZoteroResult<Vec<Item>> {
        let limit = limit.clamp(1, 50).to_string();
        let response = self
            .send(
                self.get(key, &format!("{}/items/top", library.prefix()))
                    .query(&[
                        ("format", "json"),
                        ("include", "data,bibtex"),
                        ("q", query),
                        ("qmode", "titleCreatorYear"),
                        ("limit", limit.as_str()),
                    ]),
            )
            .await?;
        let raw: Vec<RawItem> = Self::json(response).await?;
        let mut items: Vec<Item> = raw.into_iter().map(Item::from).collect();
        items.retain(|i| is_reference(&i.item_type));
        Ok(items)
    }

    /// Deletes the API key on Zotero (disconnecting).
    pub async fn revoke(&self, key: &str) -> ZoteroResult<()> {
        self.send(
            self.http
                .delete(format!("{}/keys/{}", self.settings.api_url, encode(key)))
                .header("Zotero-API-Key", key)
                .header("Zotero-API-Version", "3"),
        )
        .await?;
        Ok(())
    }
}

/// Notes and attachments are not references.
fn is_reference(item_type: &str) -> bool {
    !matches!(item_type, "note" | "attachment" | "annotation")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn signature_matches_the_rfc_5849_example() {
        // RFC 5849 section 1.2 (temporary credentials request), with its
        // nonce and timestamp: the signature is fixed.
        let header = oauth_header(
            "POST",
            "https://photos.example.net/initiate",
            "dpf43f3p2l4k3l03",
            "kd94hf93k423kf44",
            None,
            &[("oauth_callback", "http://printer.example.com/ready")],
            "wIjqoS",
            137131200,
        );
        assert!(
            header.contains("oauth_signature=\"74KNZJeDHnMBp0EMJ9ZHt%2FXKycU%3D\""),
            "{header}"
        );
    }

    #[test]
    fn form_answers_are_decoded() {
        let body = "oauth_token=abc&oauth_token_secret=K%2By&userID=475425&username=a+b";
        assert_eq!(form_value(body, "oauth_token_secret").unwrap(), "K+y");
        assert_eq!(form_value(body, "userID").unwrap(), "475425");
        assert_eq!(form_value(body, "username").unwrap(), "a b");
        assert_eq!(form_value(body, "nope"), None);
    }

    #[test]
    fn keys_in_exports_and_extra() {
        let bib = "\n@article{smith_title_2020,\n\ttitle = {A {Title}},\n\tyear = {2020},\n}\n";
        assert_eq!(bibtex_key(bib), Some("smith_title_2020"));
        assert_eq!(
            with_key(bib, "Smith2020").unwrap(),
            "@article{Smith2020,\n\ttitle = {A {Title}},\n\tyear = {2020},\n}"
        );
        assert_eq!(
            pinned_key("Some note\nCitation Key: knuth1984\n").as_deref(),
            Some("knuth1984")
        );
        assert_eq!(pinned_key("Citation Key: bad key"), None);
        assert!(!valid_citekey("a{b"));
    }
}
