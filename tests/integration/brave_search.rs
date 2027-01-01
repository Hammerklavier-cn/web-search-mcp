//! Brave Web Search adapter (provider-level, wiremock upstream).
//! Implementer removes the `#[ignore]` attributes when `BraveProvider` is implemented.

use crate::common;

use std::time::{Duration, Instant};

use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::brave::{BraveProvider, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> BraveProvider {
    let _ = web_search_mcp::tls::install();
    BraveProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
    )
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

fn brave_key() -> ApiKey {
    ApiKey::new("brave-test-key")
}

#[tokio::test]
async fn get_with_subscription_token_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .and(header("x-subscription-token", "brave-test-key"))
        .and(query_param("q", "rust async"))
        .and(query_param("count", "5"))
        .and(query_param("result_filter", "web"))
        .and(query_param("text_decorations", "false"))
        .and(query_param("extra_snippets", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_brave_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&brave_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(
        hit.snippet,
        "Learn <strong>async</strong> Rust from the official book."
    );
    assert!(
        hit.summary.contains("Learn <strong>async</strong>"),
        "summary includes description: {}",
        hit.summary
    );
    assert!(
        hit.summary.contains("Futures, tasks, executors"),
        "summary includes extra_snippets: {}",
        hit.summary
    );
    assert!(hit.content.is_empty(), "Brave has no full content");
    assert_eq!(hit.site_name.as_deref(), Some("Rust Async Book"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://rust-lang.github.io/favicon.png")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());
}

#[tokio::test]
async fn optional_params_forwarded_and_missing_fields_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .and(query_param("country", "CN"))
        .and(query_param("search_lang", "zh-hans"))
        .and(query_param("freshness", "pw"))
        .and(query_param("safesearch", "strict"))
        .and(query_param("offset", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "type": "search", "query": {"original": "q"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("q");
    r.country = Some("cn".into()); // lower-case locally, upper-cased to "CN" upstream
    r.search_lang = Some("zh-hans".into());
    r.freshness = Some("pw".into());
    r.safesearch = Some("strict".into());
    r.offset = Some(2);
    let resp = provider(&server.uri())
        .search(&brave_key(), &r)
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing web.results defaults to empty"
    );
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let bad = vec![
        req(""),
        req("   "),
        req(&"x".repeat(601)),
        req(&"w ".repeat(76)), // 76 words > 75
        SearchRequest {
            count: Some(21), // Brave max count is 20
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(10), // max 9
            ..req("ok")
        },
        SearchRequest {
            country: Some("USA".into()), // 2 letters or ALL
            ..req("ok")
        },
        SearchRequest {
            safesearch: Some("bogus".into()),
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("sometime".into()),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("e".into()), // min 2 chars per official docs
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&brave_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;
    // The valid boundary probe below is expected to reach HTTP, so clear the
    // zero-request expectation and its recorded requests first.
    server.reset().await;

    // Valid boundary values must pass local validation (not InvalidParam).
    let mut ok = req("q");
    ok.count = Some(20);
    ok.offset = Some(9);
    ok.country = Some("ALL".into());
    ok.freshness = Some("2026-01-01to2026-12-31".into());
    let err = p.search(&brave_key(), &ok).await.unwrap_err();
    assert!(
        !matches!(err, Error::InvalidParam(_)),
        "valid params rejected: {err}"
    );

    // Upper boundaries (75 words; 600 Unicode chars) are valid.
    let boundary_words = SearchRequest {
        query: "word ".repeat(75).trim().to_string(), // 75 words, 374 chars
        ..req("ok")
    };
    assert!(validate_request(&boundary_words).is_ok());
    let max_chars = SearchRequest {
        query: "测".repeat(600),
        ..req("ok")
    };
    assert!(validate_request(&max_chars).is_ok());
}

#[tokio::test]
async fn rate_limited_retries_after_x_ratelimit_reset() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(429)
            .insert_header("x-ratelimit-reset", "1, 1419704")
            .set_body_json(serde_json::json!({
                "type": "ErrorResponse",
                "error": {"id": "1", "status": 429, "code": "RATE_LIMITED", "detail": "Rate limit exceeded"}
            })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_brave_response()))
        .expect(1)
        .mount(&server)
        .await;

    let start = Instant::now();
    let resp = provider(&server.uri())
        .search(&brave_key(), &req("q"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "must wait X-RateLimit-Reset seconds"
    );
}

#[tokio::test]
async fn quota_limited_429_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(429)
            .insert_header("x-ratelimit-reset", "1, 1419704")
            .set_body_json(serde_json::json!({
                "type": "ErrorResponse",
                "error": {"id": "1", "status": 429, "code": "QUOTA_LIMITED", "detail": "Monthly quota exceeded"}
            })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&brave_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 429, .. }),
        "{err:?}"
    );
}

#[tokio::test]
async fn invalid_key_422_maps_with_code() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(422).set_body_json(serde_json::json!({
            "type": "ErrorResponse",
            "error": {"id": "1", "status": 422, "code": "SUBSCRIPTION_TOKEN_INVALID", "detail": "The subscription token is invalid"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&brave_key(), &req("q"))
        .await
        .unwrap_err();
    match err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 422);
            assert_eq!(code.as_deref(), Some("SUBSCRIPTION_TOKEN_INVALID"));
            assert!(message.contains("invalid"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
}
