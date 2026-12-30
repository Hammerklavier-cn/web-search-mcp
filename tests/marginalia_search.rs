//! Marginalia adapter (provider-level, wiremock upstream): keyless requests send
//! `API-Key: public` (never the local sentinel, never Authorization), personal
//! keys are sent verbatim in `API-Key`, results are mapped, and local validation
//! rejects invalid parameters before any HTTP call.

#![cfg(feature = "marginalia")]

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::marginalia::{
    ANONYMOUS_KEY, MarginaliaProvider, MarginaliaSearchOptions, validate_options, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MARGINALIA_SEARCH_PATH: &str = "/search";

fn provider(base_url: &str) -> MarginaliaProvider {
    let _ = web_search_mcp::tls::install();
    MarginaliaProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
    )
}

fn provider_with_retries(base_url: &str, max_retries: u32) -> MarginaliaProvider {
    let _ = web_search_mcp::tls::install();
    let cfg = UpstreamConfig {
        max_retries,
        ..UpstreamConfig::default()
    };
    MarginaliaProvider::new(UpstreamClient::new(&cfg).unwrap(), base_url)
}

fn req(query: &str) -> SearchRequest {
    SearchRequest {
        query: query.into(),
        count: None,
        ori_question: None,
        localization: None,
        need_content: false,
        use_cache: None,
        country: None,
        search_lang: None,
        freshness: None,
        safesearch: None,
        offset: None,
    }
}

fn anonymous_key() -> ApiKey {
    ApiKey::new(ANONYMOUS_KEY)
}

fn sample_marginalia_response() -> serde_json::Value {
    json!({
        "query": "rust",
        "license": "CC-BY-NC-SA 4.0",
        "results": [
            {
                "url": "https://www.rust-lang.org/",
                "title": "Rust Programming Language",
                "description": "A language empowering everyone to build reliable software."
            },
            {
                "url": "https://example.com/no-description",
                "title": "Missing Description"
            },
            {
                "url": "   ",
                "title": "Empty URL Should Be Skipped",
                "description": "ignored"
            }
        ]
    })
}

#[tokio::test]
async fn anonymous_sends_public_key_and_query_params_and_maps_results() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "public"))
        .and(query_param("query", "rust"))
        .and(query_param("count", "7"))
        .and(query_param("page", "3"))
        .and(query_param("dc", "3"))
        .and(query_param("nsfw", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_marginalia_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.count = Some(7);
    r.offset = Some(2); // 0-based page index 2 -> 1-based page 3
    r.safesearch = Some("strict".into());
    let opts = MarginaliaSearchOptions {
        max_per_domain: Some(3),
    };
    let resp = provider(&server.uri())
        .search_with_options(&anonymous_key(), &r, &opts)
        .await
        .unwrap();

    // Empty/whitespace-URL item skipped: 2 mapped results remain.
    assert_eq!(resp.results.len(), 2);

    let first = &resp.results[0];
    assert_eq!(first.title, "Rust Programming Language");
    assert_eq!(first.url, "https://www.rust-lang.org/");
    assert_eq!(
        first.snippet,
        "A language empowering everyone to build reliable software."
    );
    assert_eq!(first.summary, first.snippet);
    assert!(first.content.is_empty(), "Marginalia has no page body");
    assert_eq!(first.site_name.as_deref(), Some("www.rust-lang.org"));
    assert!(first.site_icon.is_none());
    assert!(first.date.is_none());
    assert!(first.rerank_score.is_none());
    assert!(first.authority.is_none());

    let second = &resp.results[1];
    assert_eq!(second.title, "Missing Description");
    assert_eq!(second.snippet, "");
    assert_eq!(second.summary, "");
    assert_eq!(second.site_name.as_deref(), Some("example.com"));

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let headers = &requests[0].headers;
    assert_eq!(headers.get("api-key").unwrap().to_str().unwrap(), "public");
    assert!(
        headers.get("authorization").is_none(),
        "anonymous requests must NOT send Authorization upstream"
    );
    let raw_url = requests[0].url.to_string();
    assert!(
        !raw_url.contains(ANONYMOUS_KEY),
        "local sentinel must never be sent upstream: {raw_url}"
    );
    let query = requests[0].url.query().unwrap_or("");
    assert!(
        !query.split('&').any(|p| p.starts_with("q=")),
        "upstream parameter is `query`, not `q`: {query}"
    );
}

#[tokio::test]
async fn anonymous_omits_optional_params_and_maps_defaults() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "public"))
        .and(query_param("query", "plain"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&anonymous_key(), &req("plain"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());

    let requests = server.received_requests().await.unwrap();
    let query = requests[0].url.query().unwrap_or("");
    for param in ["count=", "page=", "dc=", "nsfw="] {
        assert!(
            !query.contains(param),
            "optional param {param} should be omitted when unset: {query}"
        );
    }
}

#[tokio::test]
async fn personal_key_is_sent_verbatim_in_api_key_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "my-personal-key"))
        .and(query_param("query", "rust"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_marginalia_response()))
        .expect(1)
        .mount(&server)
        .await;

    let key = ApiKey::new("my-personal-key");
    let resp = provider(&server.uri())
        .search(&key, &req("rust"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .headers
            .get("api-key")
            .unwrap()
            .to_str()
            .unwrap(),
        "my-personal-key"
    );
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "personal key must be sent as API-Key, not Bearer"
    );
}

#[tokio::test]
async fn safesearch_maps_to_nsfw_values() {
    let server = MockServer::start().await;
    for (level, mapped) in [("off", "0"), ("moderate", "1"), ("strict", "1")] {
        Mock::given(method("GET"))
            .and(path(MARGINALIA_SEARCH_PATH))
            .and(query_param("query", format!("query-{level}")))
            .and(query_param("nsfw", mapped))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": []})))
            .expect(1)
            .mount(&server)
            .await;

        let mut r = req(&format!("query-{level}"));
        r.safesearch = Some(level.into());
        provider(&server.uri())
            .search(&anonymous_key(), &r)
            .await
            .unwrap();
    }
    server.verify().await;
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let default_opts = MarginaliaSearchOptions::default();
    let bad_reqs = vec![
        req(""),
        req("   "),
        req(&"x".repeat(1001)),
        SearchRequest {
            count: Some(51),
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(100),
            ..req("ok")
        },
        SearchRequest {
            safesearch: Some("bogus".into()),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad_reqs {
        let err = p
            .search_with_options(&anonymous_key(), &case, &default_opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    for bad_dc in [0, 101] {
        let opts = MarginaliaSearchOptions {
            max_per_domain: Some(bad_dc),
        };
        let err = p
            .search_with_options(&anonymous_key(), &req("ok"), &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam for max_per_domain={bad_dc}, got {err:?}"
        );
    }

    server.verify().await;
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "invalid params must fail before any upstream call"
    );

    // Valid boundary values pass local validation.
    let mut ok = req("q");
    ok.count = Some(50);
    ok.offset = Some(99);
    ok.safesearch = Some("off".into());
    assert!(validate_request(&ok).is_ok());
    assert!(
        validate_request(&SearchRequest {
            query: "测".repeat(1000),
            ..req("ok")
        })
        .is_ok()
    );
    assert!(
        validate_options(&MarginaliaSearchOptions {
            max_per_domain: Some(100)
        })
        .is_ok()
    );
    assert!(validate_options(&MarginaliaSearchOptions::default()).is_ok());
}

#[tokio::test]
async fn anonymous_429_is_single_attempt_non_retryable_with_shared_quota_hint() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "public"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "60")
                .set_body_string("Too Many Requests"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let started = std::time::Instant::now();
    let err = provider(&server.uri())
        .search(&anonymous_key(), &req("rust"))
        .await
        .unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "shared-key 429 must return quickly without retrying, took {elapsed:?}"
    );

    assert!(!err.is_retryable(), "expected non-retryable error: {err:?}");
    match &err {
        Error::Upstream {
            status,
            retry_after,
            retryable,
            message,
            ..
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*retry_after, Some(std::time::Duration::from_secs(60)));
            assert_eq!(*retryable, Some(false));
            let lower = message.to_lowercase();
            assert!(lower.contains("public"), "{message}");
            assert!(lower.contains("shares a global qpm quota"), "{message}");
            assert!(lower.contains("personal api key"), "{message}");
            assert!(message.contains("MARGINALIA_API_KEY"), "{message}");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    server.verify().await;
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn anonymous_503_quota_limit_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "public"))
        .respond_with(ResponseTemplate::new(503).set_body_string("QPM Limit Exceeded"))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&anonymous_key(), &req("rust"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable(), "expected non-retryable error: {err:?}");
    match &err {
        Error::Upstream {
            status,
            retryable,
            message,
            ..
        } => {
            assert_eq!(*status, 503);
            assert_eq!(*retryable, Some(false));
            let lower = message.to_lowercase();
            assert!(lower.contains("public"), "{message}");
            assert!(lower.contains("shares a global qpm quota"), "{message}");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    server.verify().await;
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn personal_429_is_retried_by_default_policy() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "my-personal-key"))
        .respond_with(ResponseTemplate::new(429).set_body_string("Too Many Requests"))
        .expect(3)
        .mount(&server)
        .await;

    let key = ApiKey::new("my-personal-key");
    let err = provider_with_retries(&server.uri(), 2)
        .search(&key, &req("rust"))
        .await
        .unwrap_err();
    assert!(
        err.is_retryable(),
        "personal-key 429 should stay retryable: {err:?}"
    );
    match &err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(*status, 429);
            assert!(message.to_lowercase().contains("rate limit"), "{message}");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    server.verify().await;
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}
