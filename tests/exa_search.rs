#![cfg(feature = "exa")]

//! Exa search adapter tests (provider-level, wiremock upstream).

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::SearchProvider;
use web_search_mcp::provider::SearchRequest;
use web_search_mcp::provider::exa::{
    ExaProvider, ExaSearchOptions, validate_request, validate_request_with_options,
};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> ExaProvider {
    let _ = web_search_mcp::tls::install();
    ExaProvider::new(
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

fn exa_key() -> ApiKey {
    ApiKey::new("exa-test-key")
}

#[tokio::test]
async fn post_search_with_x_api_key_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .and(header("x-api-key", "exa-test-key"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "numResults": 5,
            "contents": {"highlights": true}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestId": "req-1",
            "results": [{
                "title": "Asynchronous programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "publishedDate": "2026-12-26T00:00:00.000Z",
                "author": "Rust Async Book",
                "favicon": "https://rust-lang.github.io/favicon.png",
                "highlights": ["Learn async Rust.", "Futures and tasks."],
                "text": "Full page body about async Rust.",
                "summary": "A concise summary.",
                "score": 0.91
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&exa_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust.\nFutures and tasks.");
    assert_eq!(hit.summary, "A concise summary.");
    assert!(
        hit.content.is_empty(),
        "content must stay empty unless need_content"
    );
    assert_eq!(hit.site_name.as_deref(), Some("Rust Async Book"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://rust-lang.github.io/favicon.png")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26T00:00:00.000Z"));
    assert!(
        hit.rerank_score.is_none(),
        "Exa score must not map to DeepSeek rerank_score"
    );
    assert!(hit.authority.is_none());

    // Upstream saw x-api-key only — no Authorization/Bearer header.
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn options_forwarded_and_text_fallback_mapping() {
    let server = MockServer::start().await;
    let long_text = format!("{}TAIL", "测".repeat(700));
    Mock::given(method("POST"))
        .and(path("/search"))
        .and(header("x-api-key", "exa-test-key"))
        .and(body_partial_json(json!({
            "query": "semantic search",
            "numResults": 3,
            "type": "auto",
            "category": "news",
            "includeDomains": ["example.com", "example.com/docs"],
            "excludeDomains": ["spam.example"],
            "startPublishedDate": "2025-01-01",
            "endPublishedDate": "2025-12-31T23:59:59Z",
            "userLocation": "US",
            "contents": {
                "highlights": {"maxCharacters": 500},
                "text": {"maxCharacters": 1234},
                "summary": {"query": "key risks"}
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "title": "Result",
                "url": "https://www.example.com/page",
                "text": long_text
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("semantic search");
    r.count = Some(3);
    r.country = Some("us".into()); // uppercased to userLocation "US"
    r.need_content = true;
    let opts = ExaSearchOptions {
        search_type: Some("auto".into()),
        category: Some("news".into()),
        include_domains: Some(vec!["example.com".into(), "example.com/docs".into()]),
        exclude_domains: Some(vec!["spam.example".into()]),
        start_published_date: Some("2025-01-01".into()),
        end_published_date: Some("2025-12-31T23:59:59Z".into()),
        highlights: Some(true),
        highlights_max_characters: Some(500),
        text_max_characters: Some(1234),
        summary: Some(true),
        summary_query: Some("key risks".into()),
    };
    let resp = provider(&server.uri())
        .search_with_options(&exa_key(), &r, &opts)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.content, long_text, "need_content exposes full text");
    // No highlights: snippet is a char-boundary-safe 300-char prefix + ellipsis.
    assert_eq!(hit.snippet.chars().count(), 301);
    assert!(hit.snippet.ends_with('…'));
    assert!(hit.snippet.starts_with('测'));
    // No summary/highlights: summary falls back to a 600-char text excerpt.
    assert_eq!(hit.summary.chars().count(), 601);
    assert!(hit.summary.ends_with('…'));
    assert_eq!(hit.site_name.as_deref(), Some("example.com"));
    assert!(hit.site_icon.is_none());
    assert!(hit.date.is_none());
    assert!(hit.rerank_score.is_none());
}

#[tokio::test]
async fn missing_optional_fields_are_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [
                {"title": "Only title"},
                {
                    "title": "H",
                    "url": "https://foo.test/x",
                    "highlights": ["H1", "", "  H2  "],
                    "text": "Body text"
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&exa_key(), &req("q"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);
    let bare = &resp.results[0];
    assert_eq!(bare.title, "Only title");
    assert_eq!(bare.url, "");
    assert!(bare.snippet.is_empty());
    assert!(bare.summary.is_empty());
    assert!(bare.content.is_empty());
    assert!(bare.site_name.is_none());
    assert!(bare.site_icon.is_none());
    assert!(bare.date.is_none());

    let partial = &resp.results[1];
    assert_eq!(partial.snippet, "H1\nH2");
    assert_eq!(partial.summary, "H1\nH2\n\nBody text");
    assert!(partial.content.is_empty(), "need_content false");
    assert_eq!(partial.site_name.as_deref(), Some("foo.test"));
}

#[tokio::test]
async fn missing_results_defaults_to_empty() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let resp = provider(&server.uri())
        .search(&exa_key(), &req("q"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());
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

    let bad: Vec<(SearchRequest, ExaSearchOptions)> = vec![
        (req(""), ExaSearchOptions::default()),
        (req("   "), ExaSearchOptions::default()),
        (req(&"x".repeat(10_001)), ExaSearchOptions::default()),
        (
            SearchRequest {
                count: Some(0),
                ..req("ok")
            },
            ExaSearchOptions::default(),
        ),
        (
            SearchRequest {
                count: Some(101), // Exa max numResults is 100
                ..req("ok")
            },
            ExaSearchOptions::default(),
        ),
        (
            SearchRequest {
                country: Some("USA".into()),
                ..req("ok")
            },
            ExaSearchOptions::default(),
        ),
        (
            SearchRequest {
                country: Some("ALL".into()),
                ..req("ok")
            },
            ExaSearchOptions::default(),
        ),
        (
            req("ok"),
            ExaSearchOptions {
                search_type: Some("neural".into()),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                category: Some("tweet".into()),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                include_domains: Some(vec!["".into()]),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                exclude_domains: Some(vec!["x".to_string(); 1201]),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                start_published_date: Some("yesterday".into()),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                start_published_date: Some("2025-02-01".into()),
                end_published_date: Some("2025-01-01".into()),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                highlights: Some(false),
                highlights_max_characters: Some(100),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                text_max_characters: Some(100),
                ..Default::default()
            },
        ),
        (
            SearchRequest {
                need_content: true,
                ..req("ok")
            },
            ExaSearchOptions {
                text_max_characters: Some(1_000_001),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                highlights_max_characters: Some(0),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                summary_query: Some("  ".into()),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                summary: Some(false),
                summary_query: Some("q".into()),
                ..Default::default()
            },
        ),
        (
            req("ok"),
            ExaSearchOptions {
                search_type: Some("lite".into()),
                summary: Some(true),
                ..Default::default()
            },
        ),
    ];
    for (r, o) in bad {
        let err = p.search_with_options(&exa_key(), &r, &o).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;

    // Valid boundary values pass local validation.
    let mut max = req(&"测".repeat(10_000));
    max.count = Some(100);
    max.country = Some("US".into());
    let opts = ExaSearchOptions {
        search_type: Some("deep".into()),
        category: Some("personal site".into()),
        include_domains: Some(vec!["example.com".into()]),
        start_published_date: Some("2025-01-01T00:00:00+08:00".into()),
        end_published_date: Some("2025-12-31".into()),
        highlights: Some(true),
        highlights_max_characters: Some(1_000_000),
        ..Default::default()
    };
    assert!(validate_request_with_options(&max, &opts).is_ok());
    assert!(validate_request(&max).is_ok());

    let mut need = req("ok");
    need.need_content = true;
    let text_opts = ExaSearchOptions {
        text_max_characters: Some(1_000_000),
        summary: Some(true),
        ..Default::default()
    };
    assert!(validate_request_with_options(&need, &text_opts).is_ok());
    assert!(
        validate_request_with_options(
            &req("ok"),
            &ExaSearchOptions {
                highlights: Some(false),
                ..Default::default()
            }
        )
        .is_ok()
    );

    // A valid request reaches HTTP.
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;
    let resp = p.search(&exa_key(), &req("ok")).await.unwrap();
    assert!(resp.results.is_empty());
    server.verify().await;
}

#[tokio::test]
async fn error_envelope_401_not_retried_and_no_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "requestId": "req-401",
            "error": "Invalid API key",
            "tag": "INVALID_API_KEY"
        })))
        .expect(1) // never retried
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&exa_key(), &req("x"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(*status, 401);
            assert_eq!(message, "Invalid API key");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.is_retryable());
    assert!(!err.to_string().contains("exa-test-key"));
    server.verify().await;
}

#[tokio::test]
async fn bad_request_error_message_surfaces_and_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "requestId": "req-400",
            "error": "Invalid request body | Validation error: Invalid value for type",
            "tag": "INVALID_REQUEST_BODY"
        })))
        .expect(1) // 400 is not retried
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&exa_key(), &req("x"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 400, .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("Invalid request body"), "{err}");
    server.verify().await;
}

#[tokio::test]
async fn rate_limited_429_is_retried_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "0")
                .set_body_json(json!({
                    "requestId": "req-429",
                    "error": "Rate limit exceeded",
                    "tag": "RATE_LIMIT_EXCEEDED"
                })),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"title": "Recovered", "url": "https://example.com"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&exa_key(), &req("x"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert_eq!(resp.results[0].title, "Recovered");
    server.verify().await;
}
