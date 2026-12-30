#![cfg(feature = "linkup")]
//! Linkup search adapter (provider-level, wiremock upstream).

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::linkup::{LinkupProvider, LinkupSearchOptions, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LINKUP_SEARCH_PATH: &str = "/v1/search";

fn provider(base_url: &str) -> LinkupProvider {
    let _ = web_search_mcp::tls::install();
    LinkupProvider::new(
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

fn linkup_key() -> ApiKey {
    ApiKey::new("linkup-test-key")
}

fn sample_response() -> serde_json::Value {
    json!({
        "results": [
            {
                "type": "text",
                "name": "Asynchronous programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "content": "Learn async Rust from the official book.",
                "favicon": "https://rust-lang.github.io/favicon.png",
                "publishedAt": "2026-12-26"
            },
            {
                "type": "image",
                "name": "Diagram",
                "url": "https://example.com/diagram.png"
            },
            {
                "type": "html",
                "name": "Example page",
                "url": "https://www.example.com/page",
                "content": "short",
                "favicon": ""
            }
        ]
    })
}

#[tokio::test]
async fn post_with_bearer_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .and(header("authorization", "Bearer linkup-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "q": "rust async",
            "depth": "standard",
            "outputType": "searchResults",
            "maxResults": 5,
            "includeImages": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&linkup_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 2, "image result must be skipped");
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert_eq!(hit.summary, "Learn async Rust from the official book.");
    assert!(
        hit.content.is_empty(),
        "content stays empty unless need_content is set"
    );
    assert_eq!(hit.site_name.as_deref(), Some("rust-lang.github.io"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://rust-lang.github.io/favicon.png")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());

    let second = &resp.results[1];
    assert_eq!(second.title, "Example page");
    assert_eq!(second.site_name.as_deref(), Some("example.com"));
    assert!(second.site_icon.is_none(), "empty favicon maps to None");
    assert!(second.date.is_none());
}

#[tokio::test]
async fn optional_params_forwarded_and_missing_results_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .and(header("authorization", "Bearer linkup-test-key"))
        .and(body_partial_json(json!({
            "q": "microsoft revenue",
            "depth": "deep",
            "outputType": "searchResults",
            "maxResults": 20,
            "includeDomains": ["microsoft.com", "openai.com"],
            "excludeDomains": ["reddit.com"],
            "fromDate": "2025-01-01",
            "toDate": "2025-12-31",
            "maxTokensPerSnippet": 128,
            "includeImages": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("microsoft revenue");
    r.count = Some(20);
    let opts = LinkupSearchOptions {
        depth: Some("deep".into()),
        from_date: Some("2025-01-01".into()),
        to_date: Some("2025-12-31".into()),
        include_domains: vec!["microsoft.com".into(), "openai.com".into()],
        exclude_domains: vec!["reddit.com".into()],
        max_tokens_per_snippet: Some(128),
    };
    let resp = provider(&server.uri())
        .search_with_options(&linkup_key(), &r, &opts)
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing results field defaults to empty"
    );
}

#[tokio::test]
async fn missing_fields_on_result_are_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "name": "Only title and url",
                "url": "https://docs.example.com/x"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&linkup_key(), &req("bare result"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Only title and url");
    assert_eq!(hit.url, "https://docs.example.com/x");
    assert_eq!(hit.snippet, "");
    assert_eq!(hit.summary, "");
    assert_eq!(hit.content, "");
    assert_eq!(hit.site_name.as_deref(), Some("docs.example.com"));
    assert!(hit.site_icon.is_none());
    assert!(hit.date.is_none());
}

#[tokio::test]
async fn long_content_truncated_on_char_boundary_and_need_content_maps() {
    let full = format!("{}tail", "测".repeat(450));
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "type": "text",
                "name": "Long page",
                "url": "https://example.com/long",
                "content": full.clone()
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("long content");
    r.need_content = true;
    let resp = provider(&server.uri())
        .search(&linkup_key(), &r)
        .await
        .unwrap();
    let hit = &resp.results[0];
    assert_eq!(hit.content, full);
    assert_eq!(hit.summary, full);
    assert_eq!(hit.snippet.chars().count(), 200);
    assert_eq!(hit.snippet, "测".repeat(200));
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let key = linkup_key();

    let bad_reqs = vec![
        req(""),
        req("   "),
        req(&"x".repeat(10_001)),
        SearchRequest {
            count: Some(21), // Linkup max maxResults is 20
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
    ];
    for case in bad_reqs {
        let err = p.search(&key, &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    let bad_opts = vec![
        LinkupSearchOptions {
            depth: Some("ultra".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            from_date: Some("2026/01/01".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            from_date: Some("2026-13-01".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            to_date: Some("2026-1-1".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            from_date: Some("1970-01-01".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            from_date: Some("2026-12-31".into()),
            to_date: Some("2026-01-01".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            from_date: Some("2026-01-01".into()),
            to_date: Some("2026-01-01".into()),
            ..Default::default()
        },
        LinkupSearchOptions {
            include_domains: vec!["example.com".into(); 101],
            ..Default::default()
        },
        LinkupSearchOptions {
            include_domains: vec!["".into()],
            ..Default::default()
        },
        LinkupSearchOptions {
            include_domains: vec!["https://example.com".into()],
            ..Default::default()
        },
        LinkupSearchOptions {
            exclude_domains: vec!["bad domain.com".into()],
            ..Default::default()
        },
        LinkupSearchOptions {
            exclude_domains: vec!["example.com/path".into()],
            ..Default::default()
        },
        LinkupSearchOptions {
            max_tokens_per_snippet: Some(0),
            ..Default::default()
        },
    ];
    for opts in bad_opts {
        let err = p
            .search_with_options(&key, &req("ok"), &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;

    // Valid boundary values pass local validation directly (no HTTP).
    let mut ok = req(&"测".repeat(10_000));
    ok.count = Some(20);
    validate_request(&ok).unwrap();
    let mut ok_short = req("q");
    ok_short.count = Some(1);
    validate_request(&ok_short).unwrap();

    for depth in ["flash", "fast", "standard", "deep"] {
        let opts = LinkupSearchOptions {
            depth: Some(depth.into()),
            from_date: Some("1970-01-02".into()),
            to_date: Some("2026-12-31".into()),
            include_domains: vec!["example.com".into(); 100],
            exclude_domains: vec!["reddit.com".into()],
            max_tokens_per_snippet: Some(1),
        };
        opts.validate().unwrap();
    }
}

#[tokio::test]
async fn invalid_key_401_is_not_retried_and_extracts_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .and(header("authorization", "Bearer linkup-test-key"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "statusCode": 401,
            "error": {
                "code": "UNAUTHORIZED",
                "message": "Invalid API key",
                "details": []
            }
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&linkup_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable());
    assert!(!err.to_string().contains("linkup-test-key"));
    match err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 401);
            assert_eq!(code.as_deref(), Some("UNAUTHORIZED"));
            assert!(message.contains("Invalid API key"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
async fn payment_required_402_is_not_retried_and_reads_top_level_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "message": "Payment Required - No API key provided."
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&linkup_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable());
    match err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(status, 402);
            assert!(message.contains("Payment Required"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
async fn rate_limited_429_is_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "statusCode": 429,
            "error": {
                "code": "TOO_MANY_REQUESTS",
                "message": "Too many requests",
                "details": []
            }
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&linkup_key(), &req("q"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);
}
