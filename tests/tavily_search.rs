#![cfg(feature = "tavily")]

//! Tavily Search adapter (provider-level, wiremock upstream).

mod common;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::tavily::{
    KEYLESS_KEY, TavilyProvider, TavilySearchOptions, validate_options, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/search";

fn provider(base_url: &str) -> TavilyProvider {
    let _ = web_search_mcp::tls::install();
    TavilyProvider::new(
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

fn tavily_key() -> ApiKey {
    ApiKey::new("tavily-test-key")
}

fn sample_tavily_response() -> Value {
    json!({
        "query": "rust async",
        "results": [{
            "title": "Asynchronous programming in Rust",
            "url": "https://rust-lang.github.io/async-book/",
            "content": "Learn async Rust from the official book.",
            "score": 0.91,
            "raw_content": "# Async Rust\n\nFull page body about futures and tasks.",
            "published_date": "2026-12-26T10:00:00Z",
            "favicon": "https://rust-lang.github.io/favicon.png"
        }],
        "images": [],
        "response_time": 0.42,
        "request_id": "req-1"
    })
}

#[tokio::test]
async fn post_search_with_bearer_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer tavily-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "max_results": 5,
            "include_favicon": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_tavily_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&tavily_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert_eq!(hit.summary, "Learn async Rust from the official book.");
    assert!(hit.content.is_empty(), "raw_content only when requested");
    assert_eq!(hit.site_name.as_deref(), Some("rust-lang.github.io"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://rust-lang.github.io/favicon.png")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26T10:00:00Z"));
    assert!(
        hit.rerank_score.is_none(),
        "Tavily score is not rerank_score"
    );
    assert!(hit.authority.is_none());

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap(),
        "Bearer tavily-test-key"
    );
    assert!(
        requests[0].headers.get("x-tavily-access-mode").is_none(),
        "keyed request must not send keyless access-mode header"
    );

    server.verify().await;
}

#[tokio::test]
async fn keyless_search_sends_access_mode_and_no_authorization() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("x-tavily-access-mode", "keyless"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "include_favicon": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_tavily_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&ApiKey::new(KEYLESS_KEY), &req("rust async"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .headers
            .get("x-tavily-access-mode")
            .unwrap()
            .to_str()
            .unwrap(),
        "keyless"
    );
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "keyless request must not send Authorization upstream"
    );

    server.verify().await;
}

#[tokio::test]
async fn keyless_429_fails_fast_without_retry_and_upgrade_hint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "60")
                .set_body_json(json!({
                    "detail": {"error": "Rate limit exceeded"}
                })),
        )
        .expect(1) // keyless 429 must not be retried internally
        .mount(&server)
        .await;

    let start = Instant::now();
    let err = provider(&server.uri())
        .search(&ApiKey::new(KEYLESS_KEY), &req("q"))
        .await
        .unwrap_err();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "keyless 429 must fail after one attempt, took {elapsed:?}"
    );
    assert!(!err.is_retryable(), "{err:?}");
    let rendered = err.to_string();
    assert!(rendered.contains("Tavily keyless"), "{rendered}");
    assert!(rendered.contains("Tavily API key"), "{rendered}");
    assert!(rendered.contains("1,000 credits/month"), "{rendered}");
    match &err {
        Error::Upstream {
            status,
            retry_after,
            retryable,
            ..
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*retry_after, Some(Duration::from_secs(60)));
            assert_eq!(*retryable, Some(false));
        }
        other => panic!("unexpected: {other:?}"),
    }

    server.verify().await;
}

#[tokio::test]
async fn need_content_and_options_forwarded() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer tavily-test-key"))
        .and(body_partial_json(json!({
            "query": "ai news",
            "max_results": 20,
            "search_depth": "advanced",
            "topic": "news",
            "time_range": "week",
            "include_domains": ["docs.rs", "github.com"],
            "exclude_domains": ["spam.example"],
            "include_raw_content": "markdown",
            "include_favicon": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [
                {
                    "title": "With raw content",
                    "url": "https://www.example.com/a",
                    "content": "Excerpt text",
                    "raw_content": "Full markdown body",
                    "score": 0.8
                },
                {
                    "title": "Sparse result",
                    "url": "not a url",
                    "content": ""
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("ai news");
    r.count = Some(20);
    r.need_content = true;
    let opts = TavilySearchOptions {
        search_depth: Some("advanced".into()),
        topic: Some("news".into()),
        time_range: Some("week".into()),
        include_domains: Some(vec!["docs.rs".into(), "github.com".into()]),
        exclude_domains: Some(vec!["spam.example".into()]),
    };
    let resp = provider(&server.uri())
        .search_with_options(&tavily_key(), &r, &opts)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);

    let hit = &resp.results[0];
    assert_eq!(hit.snippet, "Excerpt text");
    assert_eq!(hit.summary, "Excerpt text");
    assert_eq!(hit.content, "Full markdown body");
    assert_eq!(hit.site_name.as_deref(), Some("example.com"));
    assert!(hit.site_icon.is_none());
    assert!(hit.date.is_none());

    let sparse = &resp.results[1];
    assert_eq!(sparse.title, "Sparse result");
    assert!(sparse.snippet.is_empty());
    assert!(sparse.summary.is_empty());
    assert!(sparse.content.is_empty());
    assert!(sparse.site_name.is_none(), "unparseable URL yields None");
    assert!(sparse.site_icon.is_none());
    assert!(sparse.date.is_none());

    server.verify().await;
}

#[tokio::test]
async fn summary_falls_back_to_truncated_raw_content_and_empty_results_ok() {
    let server = MockServer::start().await;
    let long_raw = "x".repeat(2500);
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "title": "Raw only",
                "url": "https://example.com/raw",
                "content": "",
                "raw_content": long_raw
            }]
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let r = req("q");
    let resp = p.search(&tavily_key(), &r).await.unwrap();
    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert!(hit.content.is_empty(), "need_content false");
    assert_eq!(hit.summary.chars().count(), 2000);
    assert!(hit.snippet.is_empty());

    let empty = p.search(&tavily_key(), &r).await.unwrap();
    assert!(
        empty.results.is_empty(),
        "missing results defaults to empty"
    );

    server.verify().await;
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let bad_requests = vec![
        req(""),
        req("   "),
        req(&"x".repeat(10_001)),
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            count: Some(21), // Tavily max_results is 20
            ..req("ok")
        },
    ];
    for case in bad_requests {
        let err = p.search(&tavily_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    let bad_options = vec![
        TavilySearchOptions {
            search_depth: Some("deep".into()),
            ..Default::default()
        },
        TavilySearchOptions {
            topic: Some("sports".into()),
            ..Default::default()
        },
        TavilySearchOptions {
            time_range: Some("decade".into()),
            ..Default::default()
        },
        TavilySearchOptions {
            include_domains: Some(vec!["a.com".into(); 301]),
            ..Default::default()
        },
        TavilySearchOptions {
            exclude_domains: Some(vec!["a.com".into(); 151]),
            ..Default::default()
        },
        TavilySearchOptions {
            include_domains: Some(vec!["".into()]),
            ..Default::default()
        },
        TavilySearchOptions {
            exclude_domains: Some(vec!["https://example.com".into()]),
            ..Default::default()
        },
    ];
    for opts in bad_options {
        let err = p
            .search_with_options(&tavily_key(), &req("ok"), &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;

    // Valid boundary values must pass local validation.
    let mut ok = req("q");
    ok.count = Some(20);
    assert!(validate_request(&ok).is_ok());
    assert!(validate_request(&req(&"测".repeat(10_000))).is_ok());
    assert!(
        validate_options(&TavilySearchOptions {
            search_depth: Some("ultra-fast".into()),
            topic: Some("finance".into()),
            time_range: Some("m".into()),
            include_domains: Some(vec!["a.com".into(); 300]),
            exclude_domains: Some(vec!["b.com".into(); 150]),
        })
        .is_ok()
    );
}

#[tokio::test]
async fn rate_limited_429_retries_and_honors_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "1")
                .set_body_json(json!({
                    "detail": {"error": "Your request has been blocked due to excessive requests."}
                })),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_tavily_response()))
        .expect(1)
        .mount(&server)
        .await;

    let start = Instant::now();
    let resp = provider(&server.uri())
        .search(&tavily_key(), &req("rust async"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "must honor Retry-After seconds"
    );
}

#[tokio::test]
async fn server_error_500_is_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "detail": {"error": "Internal Server Error"}
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_tavily_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&tavily_key(), &req("rust async"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
}

#[tokio::test]
async fn bad_key_401_not_retried_and_error_is_clean() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "detail": {"error": "Unauthorized: missing or invalid API key."}
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&tavily_key(), &req("q"))
        .await
        .unwrap_err();
    let rendered = err.to_string();
    match err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 401);
            assert_eq!(code, None);
            assert_eq!(message, "Unauthorized: missing or invalid API key.");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(rendered.contains("Unauthorized"), "{rendered}");
    assert!(
        !rendered.contains("tavily-test-key"),
        "error must never leak the API key: {rendered}"
    );
}

#[tokio::test]
async fn bad_request_400_not_retried_with_clean_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "detail": {"error": "Invalid topic. Must be 'general', 'news' or 'finance'."}
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&tavily_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 400, .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("Invalid topic"), "{err}");
}
