#![cfg(feature = "firecrawl")]

//! Firecrawl Search adapter (provider-level, wiremock upstream).

mod common;

use std::time::{Duration, Instant};

use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::firecrawl::{FirecrawlProvider, KEYLESS_KEY, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_json, body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/v2/search";

fn provider(base_url: &str) -> FirecrawlProvider {
    let _ = web_search_mcp::tls::install();
    FirecrawlProvider::new(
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

fn firecrawl_key() -> ApiKey {
    ApiKey::new("fc-test-key")
}

#[tokio::test]
async fn posts_bearer_json_and_maps_full_result() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer fc-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(serde_json::json!({
            "query": "rust async",
            "limit": 5,
            "country": "CN",
            "tbs": "qdr:w",
            "safe": true,
            "scrapeOptions": {"formats": ["markdown"]}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": {
                "web": [{
                    "title": "Async Rust",
                    "url": "https://example.com/async",
                    "description": "Query-relevant highlight about async Rust.",
                    "markdown": "# Async Rust\n\nFull page body.",
                    "metadata": {
                        "title": "Meta Title",
                        "description": "Meta description",
                        "siteName": "Example Site",
                        "siteIcon": "https://example.com/icon.png",
                        "publishedTime": "2026-12-01"
                    }
                }]
            },
            "id": "job-1",
            "creditsUsed": 2
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    r.country = Some("cn".into()); // lower-case locally, upper-cased upstream
    r.freshness = Some("pw".into());
    r.safesearch = Some("strict".into());
    r.need_content = true;

    let resp = provider(&server.uri())
        .search(&firecrawl_key(), &r)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Async Rust");
    assert_eq!(hit.url, "https://example.com/async");
    assert_eq!(hit.snippet, "Query-relevant highlight about async Rust.");
    assert_eq!(hit.summary, "Query-relevant highlight about async Rust.");
    assert_eq!(hit.content, "# Async Rust\n\nFull page body.");
    assert_eq!(hit.site_name.as_deref(), Some("Example Site"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://example.com/icon.png")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-01"));
    assert!(hit.rerank_score.is_none());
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
        "Bearer fc-test-key"
    );
}

#[tokio::test]
async fn keyless_search_omits_authorization() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("accept", "application/json"))
        .and(body_partial_json(
            serde_json::json!({"query": "rust async"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": {
                "web": [{
                    "title": "Async Rust",
                    "url": "https://example.com/async",
                    "description": "Query-relevant highlight."
                }]
            }
        })))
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
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "keyless Firecrawl request must omit Authorization completely"
    );
}

#[tokio::test]
async fn keyless_429_fails_fast_without_retry_and_upgrade_hint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "60")
                .set_body_json(serde_json::json!({
                    "success": false,
                    "error": "Rate limit exceeded"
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
    assert!(rendered.contains("Firecrawl keyless"), "{rendered}");
    assert!(rendered.contains("Firecrawl API key"), "{rendered}");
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
}

#[tokio::test]
async fn optional_params_mapped_and_missing_fields_tolerated() {
    let server = MockServer::start().await;
    // Exact body proves `limit` and `scrapeOptions` are omitted when unset.
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(body_json(serde_json::json!({
            "query": "q",
            "tbs": "cdr:1,cd_min:01/01/2026,cd_max:12/31/2026",
            "safe": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": {
                "web": [
                    {
                        "url": "https://example.com/a",
                        "metadata": {"title": "Meta Only Title"}
                    },
                    {
                        "title": null,
                        "url": "https://example.com/b",
                        "description": null,
                        "markdown": "# Only markdown\n\nBody excerpt."
                    }
                ]
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("q");
    r.freshness = Some("2026-01-01to2026-12-31".into());
    r.safesearch = Some("off".into());

    let resp = provider(&server.uri())
        .search(&firecrawl_key(), &r)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);

    let first = &resp.results[0];
    assert_eq!(first.title, "Meta Only Title");
    assert_eq!(first.url, "https://example.com/a");
    assert!(first.snippet.is_empty());
    assert!(first.summary.is_empty());
    assert!(first.content.is_empty());

    let second = &resp.results[1];
    assert_eq!(second.title, "");
    assert_eq!(second.url, "https://example.com/b");
    assert!(second.snippet.contains("Only markdown"));
    assert_eq!(second.summary, "# Only markdown\n\nBody excerpt.");
    assert!(
        second.content.is_empty(),
        "need_content=false must not expose markdown as content"
    );
}

#[tokio::test]
async fn legacy_data_list_and_missing_data_are_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({"query": "legacy"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{
                "title": "Legacy result",
                "url": "https://example.com/legacy",
                "description": "Old v1 shape"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({"query": "empty"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true
        })))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());

    let legacy = p.search(&firecrawl_key(), &req("legacy")).await.unwrap();
    assert_eq!(legacy.results.len(), 1);
    assert_eq!(legacy.results[0].title, "Legacy result");
    assert_eq!(legacy.results[0].snippet, "Old v1 shape");

    let empty = p.search(&firecrawl_key(), &req("empty")).await.unwrap();
    assert!(empty.results.is_empty(), "missing data defaults to empty");
}

#[tokio::test]
async fn success_false_on_200_is_upstream_error_without_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": false,
            "error": "Search is not enabled for this plan",
            "code": "PLAN_LIMIT"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&firecrawl_key(), &req("q"))
        .await
        .unwrap_err();
    let rendered = err.to_string();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 200);
            assert_eq!(code.as_deref(), Some("PLAN_LIMIT"));
            assert!(message.contains("Search is not enabled"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!rendered.contains("fc-test-key"), "{rendered}");
}

#[tokio::test]
async fn non_2xx_maps_to_upstream_error_and_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(serde_json::json!({
            "success": false,
            "error": "Insufficient credits",
            "code": "insufficient_credits"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&firecrawl_key(), &req("q"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 402);
            assert_eq!(code.as_deref(), Some("insufficient_credits"));
            assert!(message.contains("Insufficient credits"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.to_string().contains("fc-test-key"));
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let bad = vec![
        req(""),
        req("   "),
        req(&"x".repeat(501)), // Firecrawl max query length is 500
        SearchRequest {
            count: Some(51), // local cap 50 (upstream max 100)
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            country: Some("USA".into()),
            ..req("ok")
        },
        SearchRequest {
            country: Some("ALL".into()),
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
            freshness: Some("2026-1-1to2026-12-31".into()),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("e".into()),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(1),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&firecrawl_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;
    server.reset().await;

    // Valid boundary values pass local validation (not InvalidParam).
    let mut ok = req(&"测".repeat(500));
    ok.count = Some(50);
    ok.country = Some("US".into());
    ok.search_lang = Some("zh-hans".into());
    ok.freshness = Some("2026-01-01to2026-12-31".into());
    ok.safesearch = Some("moderate".into());
    ok.offset = Some(0);
    assert!(validate_request(&ok).is_ok());

    let err = p.search(&firecrawl_key(), &ok).await.unwrap_err();
    assert!(
        !matches!(err, Error::InvalidParam(_)),
        "valid params rejected: {err}"
    );
}
