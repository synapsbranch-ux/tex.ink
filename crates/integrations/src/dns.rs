//! TXT lookups over DNS-over-HTTPS (the JSON API that Cloudflare and Google
//! serve), to check the records teams add to prove they own a domain.

use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum DnsError {
    #[error("the DNS resolver could not be reached: {0}")]
    Network(String),
    #[error("the DNS resolver sent an unexpected answer: {0}")]
    Decode(String),
}

/// The TXT strings published at `name`, without their quotes. An empty
/// list when the name has none.
pub async fn txt_records(resolver_url: &str, name: &str) -> Result<Vec<String>, DnsError> {
    let http = reqwest::Client::builder()
        .user_agent("TexInk")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| DnsError::Network(e.to_string()))?;
    let answer: serde_json::Value = http
        .get(resolver_url)
        .query(&[("name", name), ("type", "TXT")])
        .header("accept", "application/dns-json")
        .send()
        .await
        .map_err(|e| DnsError::Network(e.to_string()))?
        .error_for_status()
        .map_err(|e| DnsError::Network(e.to_string()))?
        .json()
        .await
        .map_err(|e| DnsError::Decode(e.to_string()))?;
    Ok(answer["Answer"]
        .as_array()
        .map(|records| {
            records
                .iter()
                .filter(|r| r["type"] == 16)
                .filter_map(|r| r["data"].as_str())
                .map(unquote)
                .collect()
        })
        .unwrap_or_default())
}

/// `"a" "b"` → `ab`: a TXT record split into quoted strings is one value.
fn unquote(data: &str) -> String {
    let data = data.trim();
    if !data.starts_with('"') {
        return data.to_owned();
    }
    data.split('"')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, part)| part)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::unquote;

    #[test]
    fn quoted_parts_join() {
        assert_eq!(unquote("\"texink-verify=abc\""), "texink-verify=abc");
        assert_eq!(unquote("\"texink-\" \"verify=abc\""), "texink-verify=abc");
        assert_eq!(unquote("plain"), "plain");
    }
}
