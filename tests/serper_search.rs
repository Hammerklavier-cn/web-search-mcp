#![cfg(feature = "serper")]
//! Serper web-search adapter tests (provider-level, wiremock upstream).

mod common;

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::serper::{
    MAX_COUNT, MAX_PAGE, MAX_QUERY_CHARS, SerperProvider, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERPER_SEARCH_PATH: &str = "/search";
const TEST_KEY: &str = "serper-test-key";

fn provider(base_url: &str) -> SerperProvider {
    let _ = web_search_mcp::tls::install();
    SerperProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
    )
}

fn key() -> ApiKey {
    ApiKey::new(TEST_KEY)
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

/// Sample Serper `/search` response (shape per Serper docs / OpenAPI).
fn sample_search_response() -> Value {
    json!({
        "searchParameters": {"q": "rust async", "gl": "us", "hl": "en", "type": "search", "num": 5},
        "organic": [
            {
                "title": "Asynchronous programming in Rust",
                "link": "https://www.rust-lang.org/async",
                "snippet": "Async Rust lets you write non-blocking code.",
                "date": "2 days ago",
                "position": 1,
                "sitelinks": [{"title": "Book", "link": "https://rust-lang.github.io/async-book/"}]
            },
            {
                "title": "Result without link or date",
                "snippet": "Only a snippet is present."
            }
        ],
        "peopleAlsoAsk": [
            {"question": "What is async Rust?", "snippet": "A concurrency model.", "title": "Rust", "link": "https://www.rust-lang.org/"}
        ],
        "relatedSearches": [{"query": "rust async book"}],
        "credits": 1
    })
}

#[tokio::test]
async fn post_search_with_x_api_key_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .and(header("x-api-key", TEST_KEY))
        .and(body_partial_json(json!({
            "q": "rust async",
            "num": 5,
            "gl": "us",
            "hl": "en",
            "page": 1
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    r.country = Some("US".into());
    r.search_lang = Some("EN".into());
    r.offset = Some(0);
    let resp = provider(&server.uri()).search(&key(), &r).await.unwrap();

    assert_eq!(resp.results.len(), 2);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://www.rust-lang.org/async");
    assert_eq!(hit.snippet, "Async Rust lets you write non-blocking code.");
    assert_eq!(
        hit.summary, hit.snippet,
        "summary is the Serper snippet (no longer summary available)"
    );
    assert!(hit.content.is_empty(), "Serper has no full page body");
    assert_eq!(
        hit.site_name.as_deref(),
        Some("rust-lang.org"),
        "site_name is the link domain with www. stripped"
    );
    assert!(hit.site_icon.is_none());
    assert_eq!(hit.date.as_deref(), Some("2 days ago"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());

    let second = &resp.results[1];
    assert_eq!(second.title, "Result without link or date");
    assert_eq!(second.url, "");
    assert_eq!(second.snippet, "Only a snippet is present.");
    assert_eq!(second.summary, "Only a snippet is present.");
    assert!(second.site_name.is_none());
    assert!(second.date.is_none());
    assert!(second.content.is_empty());
}

#[tokio::test]
async fn optional_locale_and_pagination_forwarded_and_missing_organic_defaults_empty() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .and(header("x-api-key", TEST_KEY))
        .and(body_partial_json(json!({
            "q": "苹果 发布会",
            "num": 50,
            "gl": "cn",
            "hl": "zh-cn",
            "page": 3
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "searchParameters": {"q": "苹果 发布会"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("苹果 发布会");
    r.count = Some(50);
    r.country = Some("CN".into()); // lowercased to "cn"
    r.search_lang = Some("zh-CN".into()); // lowercased to "zh-cn"
    r.offset = Some(2); // zero-based -> page 3
    let resp = provider(&server.uri()).search(&key(), &r).await.unwrap();
    assert!(
        resp.results.is_empty(),
        "missing organic defaults to an empty list"
    );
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
        req(&"x".repeat(MAX_QUERY_CHARS + 1)),
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            count: Some(MAX_COUNT + 1),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(MAX_PAGE), // max offset is 9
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
            search_lang: Some("e".into()),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("en_US".into()),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;
    server.reset().await;

    // Valid boundary values pass local validation and reach HTTP (wiremock
    // now returns 404 because no mock is mounted -> non-InvalidParam error).
    let mut ok = req("q");
    ok.count = Some(MAX_COUNT);
    ok.offset = Some(MAX_PAGE - 1);
    ok.country = Some("US".into());
    ok.search_lang = Some("zh-cn".into());
    let err = p.search(&key(), &ok).await.unwrap_err();
    assert!(
        !matches!(err, Error::InvalidParam(_)),
        "valid params rejected: {err}"
    );

    // Unicode character boundaries.
    let max_chars = SearchRequest {
        query: "测".repeat(MAX_QUERY_CHARS),
        ..req("ok")
    };
    assert!(validate_request(&max_chars).is_ok());
    let too_long = SearchRequest {
        query: "测".repeat(MAX_QUERY_CHARS + 1),
        ..req("ok")
    };
    assert!(validate_request(&too_long).is_err());
}

#[tokio::test]
async fn forbidden_403_maps_message_without_retry_or_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "message": "Unauthorized. Sign up for a free account.",
            "statusCode": 403
        })))
        .expect(1) // 403 is NOT retried
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&key(), &req("q"))
        .await
        .unwrap_err();
    let message = err.to_string();
    match &err {
        Error::Upstream {
            status,
            code,
            message: upstream_message,
            ..
        } => {
            assert_eq!(*status, 403);
            assert!(code.is_none(), "Serper error body has no code field");
            assert!(
                upstream_message.contains("Unauthorized"),
                "{upstream_message}"
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(!err.is_retryable(), "403 must not be retryable");
    assert!(message.contains("403"), "{message}");
    assert!(
        !message.contains(TEST_KEY),
        "key leaked in error: {message}"
    );
}

#[tokio::test]
async fn rate_limited_429_is_retried_by_default_policy() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "message": "Too many requests",
            "statusCode": 429
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&key(), &req("rust async"))
        .await
        .expect("429 is retried and then succeeds");
    assert_eq!(resp.results.len(), 2);
}
