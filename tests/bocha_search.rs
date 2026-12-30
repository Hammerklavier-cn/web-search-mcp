//! Bocha Web Search adapter (provider-level, wiremock upstream).

#![cfg(feature = "bocha")]

mod common;

use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::bocha::{
    BochaProvider, BochaSearchOptions, validate_options, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BOCHA_SEARCH_PATH: &str = "/v1/web-search";

fn provider(base_url: &str) -> BochaProvider {
    let _ = web_search_mcp::tls::install();
    BochaProvider::new(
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

fn bocha_key() -> ApiKey {
    ApiKey::new("bocha-test-key")
}

fn sample_bocha_response() -> serde_json::Value {
    serde_json::json!({
        "code": 200,
        "log_id": "d71841ad20095f61",
        "msg": null,
        "data": {
            "_type": "SearchResponse",
            "queryContext": {"originalQuery": "rust async"},
            "webPages": {
                "webSearchUrl": "https://bochaai.com/search?q=rust",
                "totalEstimatedMatches": 42,
                "someResultsRemoved": false,
                "value": [
                    {
                        "id": null,
                        "name": "Asynchronous programming in Rust",
                        "url": "https://rust-lang.github.io/async-book/",
                        "displayUrl": "https://rust-lang.github.io/async-book/",
                        "snippet": "Learn async Rust from the official book.",
                        "summary": "A long summary about futures, tasks, executors and async/await in Rust.",
                        "siteName": "Rust Async Book",
                        "siteIcon": "https://th.bochaai.com/favicon?domain_url=rust-lang.github.io",
                        "datePublished": "2026-12-26T08:00:00+08:00",
                        "dateLastCrawled": "2026-12-25T00:00:00Z"
                    },
                    {
                        "id": null,
                        "name": "Second result",
                        "url": "https://example.com/second",
                        "displayUrl": "example.com/second",
                        "snippet": "Fallback snippet only.",
                        "summary": null,
                        "siteName": null,
                        "siteIcon": null,
                        "datePublished": null,
                        "dateLastCrawled": "2026-12-24T00:00:00Z"
                    }
                ]
            },
            "images": {"value": []},
            "videos": null
        }
    })
}

#[tokio::test]
async fn post_with_bearer_auth_body_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .and(header("authorization", "Bearer bocha-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(serde_json::json!({
            "query": "rust async",
            "count": 5,
            "summary": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_bocha_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&bocha_key(), &r)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);

    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert_eq!(
        hit.summary,
        "A long summary about futures, tasks, executors and async/await in Rust."
    );
    assert!(hit.content.is_empty(), "Bocha has no full page body");
    assert_eq!(hit.site_name.as_deref(), Some("Rust Async Book"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://th.bochaai.com/favicon?domain_url=rust-lang.github.io")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26T08:00:00+08:00"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());

    // Second result: missing summary falls back to snippet, missing siteName
    // falls back to displayUrl, missing datePublished falls back to dateLastCrawled.
    let hit2 = &resp.results[1];
    assert_eq!(hit2.snippet, "Fallback snippet only.");
    assert_eq!(hit2.summary, "Fallback snippet only.");
    assert_eq!(hit2.site_name.as_deref(), Some("example.com/second"));
    assert!(hit2.site_icon.is_none());
    assert_eq!(hit2.date.as_deref(), Some("2026-12-24T00:00:00Z"));
}

#[tokio::test]
async fn options_forwarded_and_missing_data_tolerated() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({
            "query": "q",
            "count": 50,
            "freshness": "oneWeek",
            "summary": false,
            "include": "qq.com|m.163.com",
            "exclude": "example.com"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "code": 200, "log_id": "x", "msg": null, "data": {}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("q");
    r.count = Some(50);
    r.freshness = Some("oneWeek".into());
    let opts = BochaSearchOptions {
        summary: Some(false),
        include: Some("qq.com|m.163.com".into()),
        exclude: Some("example.com".into()),
    };
    let p = provider(&server.uri());
    let resp = p
        .search_with_options(&bocha_key(), &r, &opts)
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing webPages defaults to empty"
    );

    // Missing `data`, null `webPages`, and null `value` all default to empty.
    for (query, body) in [
        (
            "no data",
            serde_json::json!({"code": 200, "log_id": "x", "msg": null}),
        ),
        (
            "null webpages",
            serde_json::json!({"code": 200, "data": {"webPages": null}}),
        ),
        (
            "null value",
            serde_json::json!({"code": 200, "data": {"webPages": {"value": null}}}),
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(BOCHA_SEARCH_PATH))
            .and(body_partial_json(serde_json::json!({"query": query})))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
        let resp = provider(&server.uri())
            .search(&bocha_key(), &req(query))
            .await
            .unwrap();
        assert!(
            resp.results.is_empty(),
            "{query} should yield empty results"
        );
        server.verify().await;
    }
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
        req(&"x".repeat(10_001)),
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            count: Some(51), // Bocha max count is 50
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("bogus".into()),
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("pd".into()), // Brave vocabulary, not Bocha's
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("2026-1-1".into()),
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("2026-01-01..nope".into()),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&bocha_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // Invalid options are also rejected before any HTTP call.
    let bad_opts = [
        BochaSearchOptions {
            summary: Some(true),
            include: Some("  ".into()),
            exclude: None,
        },
        BochaSearchOptions {
            summary: None,
            include: None,
            exclude: Some(vec!["a.com"; 101].join(",")),
        },
        BochaSearchOptions {
            summary: None,
            include: Some("bad domain.com".into()),
            exclude: None,
        },
    ];
    for opts in bad_opts {
        let err = p
            .search_with_options(&bocha_key(), &req("ok"), &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    server.verify().await;
    // The valid boundary probe below is expected to reach HTTP, so clear the
    // zero-request expectation and its recorded requests first.
    server.reset().await;

    // Valid boundary values must pass local validation (not InvalidParam).
    let mut ok = req("q");
    ok.count = Some(50);
    ok.freshness = Some("2026-01-01..2026-12-31".into());
    let err = p.search(&bocha_key(), &ok).await.unwrap_err();
    assert!(
        !matches!(err, Error::InvalidParam(_)),
        "valid params rejected: {err}"
    );

    // Upper query boundary (10000 Unicode chars) and Bocha freshness forms.
    assert!(validate_request(&req(&"测".repeat(10_000))).is_ok());
    for freshness in [
        "noLimit",
        "oneDay",
        "oneWeek",
        "oneMonth",
        "oneYear",
        "2026-04-06",
        "2026-01-01..2026-04-06",
    ] {
        let r = SearchRequest {
            freshness: Some(freshness.into()),
            ..req("q")
        };
        assert!(
            validate_request(&r).is_ok(),
            "freshness {freshness} rejected"
        );
    }
    assert!(
        validate_options(&BochaSearchOptions {
            summary: Some(true),
            include: Some(
                (0..100)
                    .map(|i| format!("d{i}.com"))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            exclude: Some("bad.com|m.163.com".into()),
        })
        .is_ok()
    );
}

#[tokio::test]
async fn error_bodies_are_clean_and_never_leak_key() {
    // HTTP 400 error envelope uses `message` and string `code`.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "code": "400",
            "message": "Missing parameter query",
            "log_id": "abc123"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&bocha_key(), &req("q"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 400);
            assert_eq!(code.as_deref(), Some("400"));
            assert!(message.contains("Missing parameter query"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.to_string().contains("bocha-test-key"));
    server.verify().await;

    // HTTP 401 invalid key, never retried, never leaks the key.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "code": "401",
            "message": "Invalid API KEY",
            "log_id": "c66aac17eab1bb7e"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let err = provider(&server.uri())
        .search(&bocha_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 401, .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("Invalid API KEY"), "{err}");
    assert!(!err.to_string().contains("bocha-test-key"));

    // HTTP 200 with business code != 200 is detected in the adapter.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "code": "429",
            "msg": "rate limited by plan",
            "log_id": "def456"
        })))
        .expect(1) // no retry: HTTP 200 attempt already completed
        .mount(&server)
        .await;
    let err = provider(&server.uri())
        .search(&bocha_key(), &req("q"))
        .await
        .unwrap_err();
    match err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 429);
            assert_eq!(code.as_deref(), Some("429"));
            assert_eq!(message, "rate limited by plan");
        }
        other => panic!("unexpected: {other:?}"),
    }
}
