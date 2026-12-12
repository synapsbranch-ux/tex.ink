//! GitHub App client: user authorization (OAuth through the App), the
//! installations and repositories a user can reach, and the Git data API
//! used to pull and push a project.
//!
//! Every repository call runs with the user's own user-to-server token, so
//! GitHub itself checks that the person may read or write the repository,
//! and commits are attributed to them. The App only grants TexInk access to
//! the repositories where it is installed.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use time::OffsetDateTime;

/// Largest file pushed or pulled. GitHub's own limit is 100 MB.
pub const MAX_FILE_BYTES: usize = 50 * 1024 * 1024;
/// Repositories with more paths than this are refused.
pub const MAX_TREE_ENTRIES: usize = 10_000;

#[derive(Debug, Clone)]
pub struct GitHubSettings {
    /// The App's URL name, as in `github.com/apps/<slug>`.
    pub app_slug: String,
    pub client_id: String,
    pub client_secret: String,
    /// REST API base, `https://api.github.com` on github.com.
    pub api_url: String,
    /// Web base for OAuth and App pages, `https://github.com`.
    pub web_url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    /// GitHub answered with an error status.
    #[error("GitHub answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("GitHub could not be reached: {0}")]
    Network(String),
    #[error("GitHub sent an unexpected answer: {0}")]
    Decode(String),
    /// The OAuth exchange was refused (bad or expired code or refresh token).
    #[error("GitHub refused the authorization: {0}")]
    Authorization(String),
}

impl GitHubError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

pub type GitHubResult<T> = Result<T, GitHubError>;

/// Tokens from the OAuth exchange. Expiry fields are absent when the App
/// does not expire user tokens.
#[derive(Clone)]
pub struct UserTokens {
    pub access_token: String,
    pub access_expires_at: Option<OffsetDateTime>,
    pub refresh_token: Option<String>,
    pub refresh_expires_at: Option<OffsetDateTime>,
}

impl std::fmt::Debug for UserTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserTokens")
            .field("access_expires_at", &self.access_expires_at)
            .field("refresh_expires_at", &self.refresh_expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitHubUser {
    pub id: i64,
    pub login: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Account {
    pub login: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Installation {
    pub id: i64,
    pub account: Account,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Repository {
    pub id: i64,
    pub name: String,
    pub full_name: String,
    pub owner: Account,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub permissions: Option<Permissions>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Permissions {
    #[serde(default)]
    pub push: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Branch {
    pub name: String,
}

/// One blob of a tree, with its path from the repository root.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TreeEntry {
    pub path: String,
    pub mode: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub sha: String,
    #[serde(default)]
    pub size: Option<u64>,
}

/// A change for [`GitHub::create_tree`]: a new blob at a path, or `None`
/// to delete the path.
#[derive(Debug, Clone, Serialize)]
pub struct TreeChange {
    pub path: String,
    pub mode: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub sha: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Author {
    pub name: String,
    pub email: String,
}

#[derive(Clone)]
pub struct GitHub {
    http: reqwest::Client,
    settings: GitHubSettings,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHub")
            .field("app_slug", &self.settings.app_slug)
            .field("api_url", &self.settings.api_url)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
    refresh_token_expires_in: Option<i64>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct Sha {
    sha: String,
}

impl GitHub {
    pub fn new(settings: GitHubSettings) -> GitHubResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent("TexInk")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| GitHubError::Network(e.to_string()))?;
        let mut settings = settings;
        settings.api_url = settings.api_url.trim_end_matches('/').to_owned();
        settings.web_url = settings.web_url.trim_end_matches('/').to_owned();
        Ok(Self { http, settings })
    }

    pub fn settings(&self) -> &GitHubSettings {
        &self.settings
    }

    /// Where the user authorizes TexInk to act for them.
    pub fn authorize_url(&self, state: &str, redirect_uri: &str) -> String {
        format!(
            "{}/login/oauth/authorize?client_id={}&state={}&redirect_uri={}",
            self.settings.web_url,
            encode(&self.settings.client_id),
            encode(state),
            encode(redirect_uri)
        )
    }

    /// Where the user installs the App on an account or picks repositories.
    pub fn install_url(&self, state: &str) -> String {
        format!(
            "{}/apps/{}/installations/new?state={}",
            self.settings.web_url,
            encode(&self.settings.app_slug),
            encode(state)
        )
    }

    /// Exchanges the code from the OAuth callback for user tokens.
    pub async fn exchange_code(&self, code: &str, redirect_uri: &str) -> GitHubResult<UserTokens> {
        self.token_request(&[
            ("client_id", self.settings.client_id.as_str()),
            ("client_secret", self.settings.client_secret.as_str()),
            ("code", code),
            ("redirect_uri", redirect_uri),
        ])
        .await
    }

    /// New tokens from a refresh token.
    pub async fn refresh(&self, refresh_token: &str) -> GitHubResult<UserTokens> {
        self.token_request(&[
            ("client_id", self.settings.client_id.as_str()),
            ("client_secret", self.settings.client_secret.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .await
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> GitHubResult<UserTokens> {
        let response = self
            .http
            .post(format!(
                "{}/login/oauth/access_token",
                self.settings.web_url
            ))
            .header("Accept", "application/json")
            .form(form)
            .send()
            .await
            .map_err(|e| GitHubError::Network(e.to_string()))?;
        if !response.status().is_success() {
            return Err(GitHubError::Authorization(format!(
                "status {}",
                response.status().as_u16()
            )));
        }
        let answer: TokenAnswer = response
            .json()
            .await
            .map_err(|e| GitHubError::Decode(e.to_string()))?;
        let now = OffsetDateTime::now_utc();
        match answer.access_token {
            Some(access_token) if answer.error.is_none() => Ok(UserTokens {
                access_token,
                access_expires_at: answer.expires_in.map(|s| now + time::Duration::seconds(s)),
                refresh_token: answer.refresh_token,
                refresh_expires_at: answer
                    .refresh_token_expires_in
                    .map(|s| now + time::Duration::seconds(s)),
            }),
            _ => Err(GitHubError::Authorization(
                answer
                    .error_description
                    .or(answer.error)
                    .unwrap_or_else(|| "no token".into()),
            )),
        }
    }

    fn api(&self, method: reqwest::Method, token: &str, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{}", self.settings.api_url, path))
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
    }

    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> GitHubResult<T> {
        let response = request
            .send()
            .await
            .map_err(|e| GitHubError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let message = response
                .json::<ErrorBody>()
                .await
                .map(|b| b.message)
                .unwrap_or_default();
            return Err(GitHubError::Status {
                status: status.as_u16(),
                message,
            });
        }
        response
            .json()
            .await
            .map_err(|e| GitHubError::Decode(e.to_string()))
    }

    pub async fn user(&self, token: &str) -> GitHubResult<GitHubUser> {
        self.send(self.api(reqwest::Method::GET, token, "/user"))
            .await
    }

    /// Installations of the App that the user can reach.
    pub async fn installations(&self, token: &str) -> GitHubResult<Vec<Installation>> {
        #[derive(Deserialize)]
        struct Page {
            installations: Vec<Installation>,
        }
        let mut out = Vec::new();
        for page in 1..=10 {
            let got: Page = self
                .send(
                    self.api(reqwest::Method::GET, token, "/user/installations")
                        .query(&[("per_page", "100"), ("page", &page.to_string())]),
                )
                .await?;
            let n = got.installations.len();
            out.extend(got.installations);
            if n < 100 {
                break;
            }
        }
        Ok(out)
    }

    /// Repositories of an installation that the user can reach.
    pub async fn installation_repositories(
        &self,
        token: &str,
        installation: i64,
    ) -> GitHubResult<Vec<Repository>> {
        #[derive(Deserialize)]
        struct Page {
            repositories: Vec<Repository>,
        }
        let mut out = Vec::new();
        for page in 1..=10 {
            let got: Page = self
                .send(
                    self.api(
                        reqwest::Method::GET,
                        token,
                        &format!("/user/installations/{installation}/repositories"),
                    )
                    .query(&[("per_page", "100"), ("page", &page.to_string())]),
                )
                .await?;
            let n = got.repositories.len();
            out.extend(got.repositories);
            if n < 100 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn repository(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
    ) -> GitHubResult<Repository> {
        self.send(self.api(reqwest::Method::GET, token, &repo_path(owner, repo, "")))
            .await
    }

    pub async fn branches(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
    ) -> GitHubResult<Vec<Branch>> {
        let mut out = Vec::new();
        for page in 1..=10 {
            let got: Vec<Branch> = self
                .send(
                    self.api(
                        reqwest::Method::GET,
                        token,
                        &repo_path(owner, repo, "/branches"),
                    )
                    .query(&[("per_page", "100"), ("page", &page.to_string())]),
                )
                .await?;
            let n = got.len();
            out.extend(got);
            if n < 100 {
                break;
            }
        }
        Ok(out)
    }

    /// The commit a branch points at.
    pub async fn head(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> GitHubResult<String> {
        #[derive(Deserialize)]
        struct Ref {
            object: Sha,
        }
        let got: Ref = self
            .send(self.api(
                reqwest::Method::GET,
                token,
                &repo_path(
                    owner,
                    repo,
                    &format!("/git/ref/heads/{}", encode_path(branch)),
                ),
            ))
            .await?;
        Ok(got.object.sha)
    }

    /// The tree of a commit.
    pub async fn commit_tree(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        commit: &str,
    ) -> GitHubResult<String> {
        #[derive(Deserialize)]
        struct Commit {
            tree: Sha,
        }
        let got: Commit = self
            .send(self.api(
                reqwest::Method::GET,
                token,
                &repo_path(owner, repo, &format!("/git/commits/{}", encode(commit))),
            ))
            .await?;
        Ok(got.tree.sha)
    }

    /// Every entry of a tree, recursively. Refuses truncated trees.
    pub async fn tree(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        tree: &str,
    ) -> GitHubResult<Vec<TreeEntry>> {
        #[derive(Deserialize)]
        struct Tree {
            tree: Vec<TreeEntry>,
            #[serde(default)]
            truncated: bool,
        }
        let got: Tree = self
            .send(
                self.api(
                    reqwest::Method::GET,
                    token,
                    &repo_path(owner, repo, &format!("/git/trees/{}", encode(tree))),
                )
                .query(&[("recursive", "1")]),
            )
            .await?;
        if got.truncated || got.tree.len() > MAX_TREE_ENTRIES {
            return Err(GitHubError::Decode(
                "the repository has too many files to sync".into(),
            ));
        }
        Ok(got.tree)
    }

    pub async fn blob(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> GitHubResult<Vec<u8>> {
        #[derive(Deserialize)]
        struct Blob {
            content: String,
            encoding: String,
        }
        let got: Blob = self
            .send(self.api(
                reqwest::Method::GET,
                token,
                &repo_path(owner, repo, &format!("/git/blobs/{}", encode(sha))),
            ))
            .await?;
        match got.encoding.as_str() {
            "base64" => {
                let clean: String = got.content.chars().filter(|c| !c.is_whitespace()).collect();
                STANDARD
                    .decode(clean)
                    .map_err(|e| GitHubError::Decode(e.to_string()))
            }
            "utf-8" => Ok(got.content.into_bytes()),
            other => Err(GitHubError::Decode(format!("blob encoding {other}"))),
        }
    }

    pub async fn create_blob(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        data: &[u8],
    ) -> GitHubResult<String> {
        let got: Sha = self
            .send(
                self.api(
                    reqwest::Method::POST,
                    token,
                    &repo_path(owner, repo, "/git/blobs"),
                )
                .json(&json!({ "content": STANDARD.encode(data), "encoding": "base64" })),
            )
            .await?;
        Ok(got.sha)
    }

    pub async fn create_tree(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        base_tree: &str,
        changes: &[TreeChange],
    ) -> GitHubResult<String> {
        let got: Sha = self
            .send(
                self.api(
                    reqwest::Method::POST,
                    token,
                    &repo_path(owner, repo, "/git/trees"),
                )
                .json(&json!({ "base_tree": base_tree, "tree": changes })),
            )
            .await?;
        Ok(got.sha)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_commit(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        message: &str,
        tree: &str,
        parent: &str,
        author: &Author,
    ) -> GitHubResult<String> {
        let got: Sha = self
            .send(
                self.api(
                    reqwest::Method::POST,
                    token,
                    &repo_path(owner, repo, "/git/commits"),
                )
                .json(&json!({
                    "message": message,
                    "tree": tree,
                    "parents": [parent],
                    "author": author,
                })),
            )
            .await?;
        Ok(got.sha)
    }

    /// Moves a branch to a commit, refusing anything but a fast-forward.
    pub async fn update_branch(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        branch: &str,
        commit: &str,
    ) -> GitHubResult<()> {
        let _: serde_json::Value = self
            .send(
                self.api(
                    reqwest::Method::PATCH,
                    token,
                    &repo_path(
                        owner,
                        repo,
                        &format!("/git/refs/heads/{}", encode_path(branch)),
                    ),
                )
                .json(&json!({ "sha": commit, "force": false })),
            )
            .await?;
        Ok(())
    }
}

fn repo_path(owner: &str, repo: &str, rest: &str) -> String {
    format!("/repos/{}/{}{}", encode(owner), encode(repo), rest)
}

/// Percent-encodes everything but unreserved characters.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Like [`encode`] but keeps `/`, for branch names such as `feature/x`.
fn encode_path(value: &str) -> String {
    value.split('/').map(encode).collect::<Vec<_>>().join("/")
}

/// The Git object id of a blob with these bytes.
pub fn git_blob_sha(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", data.len()).as_bytes());
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// Checks the `X-Hub-Signature-256` header of a webhook in constant time.
pub fn verify_signature(secret: &str, body: &[u8], header: &str) -> bool {
    let Some(hex_sig) = header.strip_prefix("sha256=") else {
        return false;
    };
    let Ok(sig) = hex::decode(hex_sig) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&sig).is_ok()
}

/// The `X-Hub-Signature-256` value for a body, for tests and fakes.
pub fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac = match Hmac::<Sha256>::new_from_slice(secret.as_bytes()) {
        Ok(mac) => mac,
        Err(_) => return String::new(),
    };
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// The address GitHub links to a user's profile without revealing theirs.
pub fn noreply_email(user: &GitHubUser) -> String {
    format!("{}+{}@users.noreply.github.com", user.id, user.login)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn blob_ids_match_git() {
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(
            git_blob_sha(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        assert_eq!(
            git_blob_sha(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
    }

    #[test]
    fn signatures() {
        let body = br#"{"zen":"Keep it logically awesome."}"#;
        let header = sign("s3cret", body);
        assert!(verify_signature("s3cret", body, &header));
        assert!(!verify_signature("other", body, &header));
        assert!(!verify_signature("s3cret", b"{}", &header));
        assert!(!verify_signature("s3cret", body, "sha1=abc"));
        assert!(!verify_signature("s3cret", body, "sha256=zz"));
    }

    #[test]
    fn urls_are_encoded() {
        let gh = GitHub::new(GitHubSettings {
            app_slug: "texink".into(),
            client_id: "Iv1.abc".into(),
            client_secret: String::new(),
            api_url: "https://api.github.com/".into(),
            web_url: "https://github.com".into(),
        })
        .unwrap();
        assert_eq!(
            gh.authorize_url("a b", "https://tex.ink/cb?x=1"),
            "https://github.com/login/oauth/authorize?client_id=Iv1.abc&state=a%20b&redirect_uri=https%3A%2F%2Ftex.ink%2Fcb%3Fx%3D1"
        );
        assert_eq!(
            gh.install_url("s"),
            "https://github.com/apps/texink/installations/new?state=s"
        );
        assert_eq!(encode_path("feature/a b"), "feature/a%20b");
    }
}
