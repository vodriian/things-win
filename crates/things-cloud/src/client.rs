//! Async Things Cloud client.
//!
//! Endpoints (from things3-cloud `src/client.rs`, v0.10.1):
//! - `GET  /account/{email}` with `Authorization: Password <pw>` returns `history-key`.
//! - `GET  /history/{key}/items?start-index=N` returns a page of history items.
//! - `POST /history/{key}/commit?ancestor-index=N&_cnt=1` (only with the `writes` feature).
//!
//! The history key works as a bearer token for every `/history` call, so
//! treat it like a password.

use std::{fmt, time::Duration};

use reqwest::{Method, RequestBuilder, StatusCode};
use serde_json::Value;

use crate::{error::Error, identity};

/// Largest single response we accept. Pages are normally far smaller.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// The account's history ID. Grants full access to the account; never log it.
#[derive(Clone, PartialEq, Eq)]
pub struct HistoryKey(String);

impl HistoryKey {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for HistoryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HistoryKey(<redacted>)")
    }
}

/// One page of history.
#[derive(Debug, Clone)]
pub struct Page {
    /// Raw history items in log order, exactly as the server sent them.
    pub items: Vec<Value>,
    /// The server's head index (used as `ancestor-index` for commits).
    pub current_item_index: Option<i64>,
    pub end_total_content_size: i64,
    pub latest_total_content_size: i64,
}

impl Page {
    /// True when no more pages follow this one.
    pub fn is_last(&self) -> bool {
        self.items.is_empty() || self.end_total_content_size >= self.latest_total_content_size
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base_url: String,
    app_instance_id: String,
}

impl Client {
    /// `app_instance_id` should be a stable random ID per installation.
    pub fn new(app_instance_id: impl Into<String>) -> Result<Self, Error> {
        Self::with_base_url(identity::BASE_URL, app_instance_id)
    }

    pub fn with_base_url(
        base_url: impl Into<String>,
        app_instance_id: impl Into<String>,
    ) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .user_agent(identity::USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(90))
            .build()?;
        Ok(Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            app_instance_id: app_instance_id.into(),
        })
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{}", self.base_url, path))
            .header("Accept", "application/json")
            .header("Accept-Charset", "UTF-8")
            .header("things-client-info", identity::CLIENT_INFO)
            .header("App-Id", identity::APP_ID)
            .header("Schema", identity::SCHEMA)
            .header("App-Instance-Id", &self.app_instance_id)
    }

    async fn send(&self, req: RequestBuilder, auth_endpoint: bool) -> Result<Value, Error> {
        let mut resp = req.send().await?;
        let status = resp.status();
        if let Some(len) = resp.content_length()
            && len as usize > MAX_RESPONSE_BYTES
        {
            return Err(Error::Budget(format!("response of {len} bytes")));
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_RESPONSE_BYTES {
                return Err(Error::Budget(format!(
                    "response larger than {MAX_RESPONSE_BYTES} bytes"
                )));
            }
        }
        if !status.is_success() {
            let is_auth = matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
                || (auth_endpoint && status == StatusCode::NOT_FOUND);
            if is_auth {
                return Err(Error::Auth { status: status.as_u16() });
            }
            let body = String::from_utf8_lossy(&body);
            let body: String = body.chars().take(500).collect();
            return Err(Error::Http { status: status.as_u16(), body });
        }
        if body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Object(Default::default()));
        }
        serde_json::from_slice(&body).map_err(|e| Error::Decode(e.to_string()))
    }

    /// Exchanges email and password for the account's history key.
    pub async fn login(&self, email: &str, password: &str) -> Result<HistoryKey, Error> {
        let path = format!("/account/{}", urlencoding::encode(email));
        let req = self
            .request(Method::GET, &path)
            .header("Authorization", format!("Password {}", urlencoding::encode(password)));
        let body = self.send(req, true).await?;
        body.get("history-key")
            .and_then(Value::as_str)
            .map(HistoryKey::new)
            .ok_or_else(|| Error::Decode("login response has no history-key".into()))
    }

    /// Fetches history items starting at `start_index` (a count of items).
    pub async fn fetch_page(&self, key: &HistoryKey, start_index: i64) -> Result<Page, Error> {
        let path = format!(
            "/history/{}/items?start-index={start_index}",
            urlencoding::encode(key.expose())
        );
        let body = self.send(self.request(Method::GET, &path), false).await?;
        parse_page(body)
    }

    /// Commits changes on top of `ancestor_index`; returns the new head index.
    #[cfg(feature = "writes")]
    pub async fn commit(
        &self,
        key: &HistoryKey,
        ancestor_index: i64,
        changes: &[(String, crate::wire::WireObject)],
    ) -> Result<i64, Error> {
        let path = format!(
            "/history/{}/commit?ancestor-index={ancestor_index}&_cnt=1",
            urlencoding::encode(key.expose())
        );
        let payload: serde_json::Map<String, Value> =
            changes.iter().map(|(id, obj)| (id.clone(), obj.to_value())).collect();
        let req = self
            .request(Method::POST, &path)
            .header("Push-Priority", identity::WRITE_PUSH_PRIORITY)
            .header("Content-Type", "application/json; charset=UTF-8")
            .header("Content-Encoding", "UTF-8")
            .body(Value::Object(payload).to_string());
        let body = self.send(req, false).await?;
        body.get("server-head-index")
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::Decode("commit response has no server-head-index".into()))
    }
}

pub(crate) fn parse_page(body: Value) -> Result<Page, Error> {
    let Value::Object(mut map) = body else {
        return Err(Error::Decode("history page is not an object".into()));
    };
    let items = match map.remove("items") {
        Some(Value::Array(items)) => items,
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err(Error::Decode("history page `items` is not an array".into())),
    };
    let int = |name: &str| map.get(name).and_then(Value::as_i64);
    Ok(Page {
        current_item_index: int("current-item-index"),
        end_total_content_size: int("end-total-content-size").unwrap_or(0),
        latest_total_content_size: int("latest-total-content-size").unwrap_or(0),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn page_parsing_and_last_page() {
        let page = parse_page(json!({
            "items": [{"a": {"t": 0}}],
            "current-item-index": 41,
            "end-total-content-size": 10,
            "latest-total-content-size": 20
        }))
        .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.current_item_index, Some(41));
        assert!(!page.is_last());

        let last = parse_page(json!({
            "items": [{"a": {"t": 0}}],
            "end-total-content-size": 20,
            "latest-total-content-size": 20
        }))
        .unwrap();
        assert!(last.is_last());

        let empty = parse_page(json!({"items": []})).unwrap();
        assert!(empty.is_last());
    }

    #[test]
    fn history_key_debug_is_redacted() {
        assert_eq!(format!("{:?}", HistoryKey::new("secret")), "HistoryKey(<redacted>)");
    }
}
