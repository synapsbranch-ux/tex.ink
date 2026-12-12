//! Content Security Policy for the web app's files.
//!
//! Scripts may only come from this origin, plus the inline bootstrap
//! scripts of `index.html`, allowed by their SHA-256 hash, computed when
//! the server starts. The policy also names the identity provider (token
//! calls) and the object store (presigned uploads), which come from
//! configuration rather than the build. `'wasm-unsafe-eval'` lets the
//! spellchecker compile its WebAssembly module; it does not allow `eval`.

use base64::Engine as _;
use sha2::{Digest, Sha256};
use texink_config::{Config, StorageBackend};

/// Builds the policy for pages served from `index_html`.
pub fn web_policy(config: &Config, index_html: &str) -> String {
    let mut scripts = vec!["'self'".to_owned(), "'wasm-unsafe-eval'".to_owned()];
    for body in inline_scripts(index_html) {
        let hash = Sha256::digest(body.as_bytes());
        scripts.push(format!(
            "'sha256-{}'",
            base64::engine::general_purpose::STANDARD.encode(hash)
        ));
    }
    let mut connect = vec!["'self'".to_owned(), origin(&config.auth.issuer)];
    if config.storage.backend == StorageBackend::S3 {
        match &config.storage.s3.endpoint {
            Some(endpoint) => connect.push(origin(endpoint)),
            None => connect.push("https://*.amazonaws.com".to_owned()),
        }
    }
    // Collaboration sockets go to this origin with ws(s)://.
    let public = origin(&config.server.public_url);
    if let Some(rest) = public.strip_prefix("https://") {
        connect.push(format!("wss://{rest}"));
    } else if let Some(rest) = public.strip_prefix("http://") {
        connect.push(format!("ws://{rest}"));
    }
    connect.dedup();
    [
        "default-src 'self'".to_owned(),
        format!("script-src {}", scripts.join(" ")),
        // Svelte and the component library set inline style attributes.
        "style-src 'self' 'unsafe-inline'".to_owned(),
        // Avatars come from the identity providers; PDFs render to blobs.
        "img-src 'self' data: blob: https:".to_owned(),
        "font-src 'self' data:".to_owned(),
        format!("connect-src {}", connect.join(" ")),
        "worker-src 'self' blob:".to_owned(),
        "object-src 'none'".to_owned(),
        "base-uri 'self'".to_owned(),
        format!("form-action 'self' {}", origin(&config.auth.issuer)),
        "frame-ancestors 'none'".to_owned(),
    ]
    .join("; ")
}

/// The bodies of `<script>` elements without a `src` attribute.
fn inline_scripts(html: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after = &rest[start..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let tag = &after[..tag_end];
        let body_start = tag_end + 1;
        let Some(close) = after[body_start..].find("</script>") else {
            break;
        };
        if !tag.contains("src=") {
            found.push(&after[body_start..body_start + close]);
        }
        rest = &after[body_start + close..];
    }
    found
}

/// `scheme://host[:port]` of a URL.
fn origin(url: &str) -> String {
    let url = url.trim_end_matches('/');
    match url.find("://") {
        Some(scheme_end) => {
            let rest = &url[scheme_end + 3..];
            match rest.find('/') {
                Some(i) => url[..scheme_end + 3 + i].to_owned(),
                None => url.to_owned(),
            }
        }
        None => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_inline_scripts_only() {
        let html = r#"<head><script src="/a.js"></script></head><body><script>
				boot();
			</script></body>"#;
        let mut config = Config::default();
        config.auth.issuer = "https://auth.example.com/".into();
        config.server.public_url = "https://tex.example.com".into();
        let policy = web_policy(&config, html);
        let expected = base64::engine::general_purpose::STANDARD
            .encode(Sha256::digest(b"\n\t\t\t\tboot();\n\t\t\t"));
        assert!(
            policy.contains(&format!(
                "script-src 'self' 'wasm-unsafe-eval' 'sha256-{expected}';"
            )),
            "{policy}"
        );
        assert!(
            policy.contains("connect-src 'self' https://auth.example.com wss://tex.example.com")
        );
        assert!(policy.contains("frame-ancestors 'none'"));
        assert!(!policy.contains("'unsafe-eval'"));
    }
}
