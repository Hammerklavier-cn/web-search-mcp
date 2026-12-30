//! Error types shared across the crate, plus upstream error parsing.
//!
//! Contract for implementers:
//! - DeepSeek (OpenAI-compatible) error bodies:
//!   `{"error": {"message": "...", "type": "...", "param": null, "code": "..."}}`.
//!   Brave error bodies:
//!   `{"type":"ErrorResponse","error":{"id","status":422,"code":"SUBSCRIPTION_TOKEN_INVALID","detail":"..."},"time":0}`.
//!   [`Error::from_upstream`] parses both shapes (message prefers `message`,
//!   then `detail`) and falls back to a truncated raw-body message otherwise.
//! - Retry policy (DeepSeek docs): HTTP 408 / 429 / 5xx and transport/timeout
//!   errors are retryable; all other 4xx are NOT retryable. See [`Error::is_retryable`].
//!   Brave-specific overrides: code `RATE_LIMITED` (429) IS retryable (after
//!   X-RateLimit-Reset seconds), code `QUOTA_LIMITED` (429, monthly quota) is NOT.
//! - Error messages must NEVER contain the API key.

use std::time::Duration;

use thiserror::Error;

/// Crate-wide error type.
#[derive(Debug, Error)]
pub enum Error {
    /// Client supplied an invalid tool parameter (validated before any upstream call).
    #[error("invalid parameter: {0}")]
    InvalidParam(String),

    /// No API key available for this request.
    #[error(
        "missing API key: send `Authorization: Bearer <key>` (HTTP) or set the provider's <NAME>_API_KEY env var (stdio)"
    )]
    MissingCredentials,

    /// Upstream returned a non-2xx HTTP status.
    #[error("upstream HTTP {status}: {message}")]
    Upstream {
        status: u16,
        /// Provider error code, e.g. `invalid_request_error` or Brave's `RATE_LIMITED`.
        code: Option<String>,
        message: String,
        /// Parsed `Retry-After` or `X-RateLimit-Reset` (seconds), if present.
        retry_after: Option<Duration>,
        /// Explicit retry decision when status alone is ambiguous (e.g. Brave's
        /// 429 `QUOTA_LIMITED` vs `RATE_LIMITED`). `None` = decide by status.
        retryable: Option<bool>,
    },

    /// Network/transport failure while talking to the upstream.
    #[error("upstream transport error: {0}")]
    Transport(#[from] reqwest::Error),

    /// Upstream returned 2xx but the body could not be decoded into the expected shape.
    #[error("cannot decode upstream response: {0}")]
    Decode(String),

    /// Local (server-side) rate limiter rejected the request.
    #[error("local rate limit exceeded, retry later")]
    RateLimited,

    /// The upstream request exceeded the configured timeout.
    #[error("upstream request timed out")]
    Timeout,
}

impl Error {
    /// Whether the automatic retry policy may retry this error.
    ///
    /// DeepSeek: retry on 408 / 429 / 5xx and transport/timeout; never on other 4xx
    /// (402 means "top up the account", 401 means "fix the key" — retrying is useless).
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::Upstream {
                status, retryable, ..
            } => {
                if let Some(explicit) = retryable {
                    return *explicit;
                }
                matches!(status, 408 | 429) || *status >= 500
            }
            Error::Transport(_) | Error::Timeout => true,
            _ => false,
        }
    }

    /// Build an [`Error::Upstream`] from a raw upstream response.
    ///
    /// `body` is the raw response body; `retry_after` should be parsed from the
    /// `Retry-After` header by the caller (seconds form only is fine).
    /// The fallback message is lossy-decoded and truncated to 512 chars so that
    /// huge HTML error pages do not flood tool results or logs.
    pub fn from_upstream(status: u16, retry_after: Option<Duration>, body: &[u8]) -> Self {
        fn as_string(v: &serde_json::Value) -> Option<String> {
            match v {
                serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        }

        fn from_inner(
            inner: &serde_json::Map<String, serde_json::Value>,
        ) -> (Option<String>, Option<String>) {
            let msg = ["message", "detail", "msg"]
                .iter()
                .find_map(|k| inner.get(*k).and_then(as_string))
                .or_else(|| {
                    inner
                        .get("detail")
                        .filter(|d| !d.is_null())
                        .map(|d| d.to_string())
                });
            let code = inner.get("code").and_then(as_string);
            (msg, code)
        }

        fn message_translations(
            obj: &serde_json::Map<String, serde_json::Value>,
        ) -> Option<String> {
            let map = obj.get("messageTranslations")?.as_object()?;
            if let Some(en) = map.get("en").and_then(as_string) {
                return Some(en);
            }
            map.values().find_map(as_string)
        }

        let val = serde_json::from_slice::<serde_json::Value>(body).ok();
        let mut message = None;
        let mut code = None;
        let mut string_error = None;
        let mut message_from_translations = false;
        if let Some(obj) = val.as_ref().and_then(|v| v.as_object()) {
            if let Some(err) = obj.get("error").or_else(|| obj.get("errors")) {
                if let Some(inner) = err.as_object() {
                    let (m, c) = from_inner(inner);
                    message = m;
                    code = c;
                } else if let Some(arr) = err.as_array() {
                    // Kagi style: `"error": [{"code":..., "message":...}]` (or `errors`).
                    if let Some(first) = arr.first() {
                        if let Some(inner) = first.as_object() {
                            let (m, c) = from_inner(inner);
                            message = m;
                            code = c;
                        } else {
                            message = as_string(first);
                        }
                    }
                } else if let Some(s) = as_string(err) {
                    string_error = Some(s.clone());
                    message = Some(s);
                }
            }
            if message.is_none() {
                message = ["message", "msg"]
                    .iter()
                    .find_map(|k| obj.get(*k).and_then(as_string))
                    .or_else(|| obj.get("detail").and_then(as_string))
                    .or_else(|| {
                        obj.get("detail")
                            .and_then(|d| d.get("error"))
                            .and_then(as_string)
                    });
            }
            // MediaWiki error envelope: `"error": "parameter-validation-failed"`
            // is a machine code; the human message lives in `messageTranslations`
            // (`{"en": "..."}`). Use it when no explicit message/detail was found
            // (or when the only message was the string `error` code).
            if (message.is_none() || string_error.is_some())
                && let Some(translated) = message_translations(obj)
            {
                message = Some(translated);
                message_from_translations = true;
            }
            if code.is_none() {
                code = obj.get("code").and_then(as_string);
            }
            if code.is_none() {
                code = obj.get("errorKey").and_then(as_string).or_else(|| {
                    obj.get("error")
                        .and_then(|e| e.get("errorKey"))
                        .and_then(as_string)
                });
            }
            if code.is_none() && message_from_translations {
                code = string_error;
            }
        }
        let (message, code) = match message {
            Some(m) => (m, code),
            None if code.is_some() => (format!("HTTP {status}"), code),
            None => {
                let raw = String::from_utf8_lossy(body);
                let truncated: String = raw.chars().take(512).collect();
                (format!("HTTP {status}: {truncated}"), code)
            }
        };
        // Brave: 429 RATE_LIMITED is per-second (retry after reset); 429 QUOTA_LIMITED
        // is the monthly quota and will not clear (never retry).
        let retryable = match code.as_deref() {
            Some("RATE_LIMITED") => Some(true),
            Some("QUOTA_LIMITED") => Some(false),
            _ => None,
        };
        Error::Upstream {
            status,
            code,
            message,
            retry_after,
            retryable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openai_error_body() {
        let body = br#"{"error":{"message":"'count' must be between 1 and 50","type":"invalid_request_error","param":null,"code":"invalid_request_error"}}"#;
        let err = Error::from_upstream(400, None, body);
        match err {
            Error::Upstream {
                status,
                code,
                message,
                ..
            } => {
                assert_eq!(status, 400);
                assert_eq!(code.as_deref(), Some("invalid_request_error"));
                assert_eq!(message, "'count' must be between 1 and 50");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn parses_brave_error_body_and_retry_semantics() {
        let rate = br#"{"type":"ErrorResponse","error":{"id":"x","status":429,"code":"RATE_LIMITED","detail":"Too many requests"},"time":0}"#;
        assert!(Error::from_upstream(429, None, rate).is_retryable());
        let body = String::from_utf8_lossy(rate);
        assert!(body.contains("Too many requests"));

        let quota = br#"{"type":"ErrorResponse","error":{"id":"x","status":429,"code":"QUOTA_LIMITED","detail":"Monthly quota exceeded"},"time":0}"#;
        let err = Error::from_upstream(429, Some(Duration::from_secs(1)), quota);
        assert!(!err.is_retryable(), "QUOTA_LIMITED must not be retried");
        assert_eq!(err.to_string(), "upstream HTTP 429: Monthly quota exceeded");

        let bad_key = br#"{"type":"ErrorResponse","error":{"id":"x","status":422,"code":"SUBSCRIPTION_TOKEN_INVALID","detail":"Invalid subscription token"},"time":0}"#;
        let err = Error::from_upstream(422, None, bad_key);
        assert!(!err.is_retryable());
        match err {
            Error::Upstream {
                status,
                code,
                message,
                ..
            } => {
                assert_eq!(status, 422);
                assert_eq!(code.as_deref(), Some("SUBSCRIPTION_TOKEN_INVALID"));
                assert_eq!(message, "Invalid subscription token");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn parses_fastapi_and_generic_error_shapes() {
        let detail = br#"{"detail":"Invalid API key"}"#;
        let err = Error::from_upstream(401, None, detail);
        assert_eq!(err.to_string(), "upstream HTTP 401: Invalid API key");

        let top_msg = br#"{"message":"rate exceeded","code":42901}"#;
        let err = Error::from_upstream(429, None, top_msg);
        match err {
            Error::Upstream { code, message, .. } => {
                assert_eq!(code.as_deref(), Some("42901"));
                assert_eq!(message, "rate exceeded");
            }
            other => panic!("unexpected: {other:?}"),
        }

        let arr_err = br#"{"meta":{"version":"v1"},"data":null,"error":[{"code":10201,"message":"Invalid query parameter","location":"query"}]}"#;
        match Error::from_upstream(400, None, arr_err) {
            Error::Upstream { code, message, .. } => {
                assert_eq!(code.as_deref(), Some("10201"));
                assert_eq!(message, "Invalid query parameter");
            }
            other => panic!("unexpected: {other:?}"),
        }
        let arr_errors = br#"{"errors":[{"message":"Too many requests"}]}"#;
        assert_eq!(
            Error::from_upstream(429, None, arr_errors).to_string(),
            "upstream HTTP 429: Too many requests"
        );

        let nested_detail = br#"{"detail":{"error":"Tavily quota exceeded"}}"#;
        assert_eq!(
            Error::from_upstream(429, None, nested_detail).to_string(),
            "upstream HTTP 429: Tavily quota exceeded"
        );

        let str_err = br#"{"error":"bad request"}"#;
        assert_eq!(
            Error::from_upstream(400, None, str_err).to_string(),
            "upstream HTTP 400: bad request"
        );

        let arr_detail = br#"{"detail":[{"loc":["body","query"],"msg":"Field required"}]}"#;
        assert!(
            Error::from_upstream(422, None, arr_detail)
                .to_string()
                .contains("Field required")
        );

        let code_only = br#"{"code":"AUTH_FAILED"}"#;
        assert_eq!(
            Error::from_upstream(401, None, code_only).to_string(),
            "upstream HTTP 401: HTTP 401"
        );
    }

    #[test]
    fn parses_mediawiki_message_translations_and_is_not_retryable() {
        let body = br#"{"error":"parameter-validation-failed","name":"limit","value":"101","failureCode":"outofrange","errorKey":"outofrange","messageTranslations":{"en":"The value \"101\" for parameter \"limit\" must be between 1 and 100."},"httpCode":400,"httpReason":"Bad Request"}"#;
        let err = Error::from_upstream(400, None, body);
        assert!(!err.is_retryable(), "400 must not be retried");
        match &err {
            Error::Upstream {
                status,
                code,
                message,
                ..
            } => {
                assert_eq!(*status, 400);
                assert!(message.contains("The value"), "{message}");
                assert_ne!(message, "parameter-validation-failed");
                assert_eq!(code.as_deref(), Some("outofrange"));
            }
            other => panic!("unexpected: {other:?}"),
        }

        // Explicit message/detail still wins over messageTranslations.
        let explicit =
            br#"{"error":{"message":"explicit error"},"messageTranslations":{"en":"translated"}}"#;
        assert_eq!(
            Error::from_upstream(400, None, explicit).to_string(),
            "upstream HTTP 400: explicit error"
        );

        // Without `en`, fall back to the first string translation value.
        let other_lang = r#"{"error":"bad","messageTranslations":{"zh":"中文错误"}}"#;
        assert_eq!(
            Error::from_upstream(400, None, other_lang.as_bytes()).to_string(),
            "upstream HTTP 400: 中文错误"
        );
    }

    #[test]
    fn fallback_truncates_non_json_body() {
        let body = vec![b'x'; 4096];
        let err = Error::from_upstream(502, None, &body);
        assert!(err.to_string().len() < 600);
    }

    #[test]
    fn retry_policy_matches_docs() {
        for status in [408u16, 429, 500, 503, 504] {
            assert!(
                Error::from_upstream(status, None, b"").is_retryable(),
                "{status}"
            );
        }
        for status in [400u16, 401, 402, 403, 404, 413] {
            assert!(
                !Error::from_upstream(status, None, b"").is_retryable(),
                "{status}"
            );
        }
        assert!(Error::Timeout.is_retryable());
        assert!(!Error::InvalidParam("x".into()).is_retryable());
        assert!(!Error::MissingCredentials.is_retryable());
        assert!(!Error::RateLimited.is_retryable());
        assert!(!Error::Decode("x".into()).is_retryable());
    }
}
