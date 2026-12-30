#![cfg(feature = "staan")]

//! Staan Search adapter (provider-level, wiremock upstream).

mod common;

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::staan::{
    StaanProvider, StaanSearchOptions, validate_options, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_json, body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/v2/search/web";

fn provider(base_url: &str) -> StaanProvider {
    let _ = web_search_mcp::tls::install();
    StaanProvider::new(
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

fn staan_key() -> ApiKey {
    ApiKey::new("staan-test-key")
}

fn sample_staan_response() -> Value {
    json!({
        "search_id": "search-1",
        "query": {"q": "rust async"},
        "web": {
            "results": [
                {
                    "title": "Asynchronous programming in Rust",
                    "url": "https://rust-lang.github.io/async-book/",
                    "snippet": "Learn async Rust from the official book.",
                    "display_url": "rust-lang.github.io/async-book",
                    "hostname": "rust-lang.github.io",
                    "favicon_url": "https://rust-lang.github.io/favicon.png"
                },
                {
                    "title": "Tokio",
                    "url": "https://tokio.rs/",
                    "snippet": "An asynchronous runtime for Rust.",
                    "display_url": "tokio.rs",
                    "hostname": "tokio.rs",
                    "favicon_url": "https://tokio.rs/favicon.ico"
                }
            ]
        }
    })
}

#[tokio::test]
async fn post_v2_search_web_with_bearer_and_default_market_exact_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer staan-test-key"))
        .and(header("accept", "application/json"))
        // Exact body: default market, no count field, no offset/safesearch/domains.
        .and(body_json(json!({
            "q": "rust async",
            "market": "en-us"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_staan_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&staan_key(), &req("rust async"))
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 2);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert_eq!(hit.summary, "Learn async Rust from the official book.");
    assert!(hit.content.is_empty(), "search only, no page body");
    assert_eq!(hit.site_name.as_deref(), Some("rust-lang.github.io"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://rust-lang.github.io/favicon.png")
    );
    assert!(hit.date.is_none());
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());

    server.verify().await;
}

#[tokio::test]
async fn options_market_offset_safesearch_and_include_domains_forwarded() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer staan-test-key"))
        .and(body_json(json!({
            "q": "rust",
            "market": "fr-fr",
            "offset": 20,
            "safesearch": "strict",
            "include_domains": ["docs.rs", "github.com/rust-lang"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_staan_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.offset = Some(2); // 0-based page -> upstream offset 20
    r.safesearch = Some("moderate".into()); // mapped to strict
    let opts = StaanSearchOptions {
        market: Some("fr-fr".into()),
        include_domains: Some(vec!["docs.rs".into(), "github.com/rust-lang".into()]),
        exclude_domains: None,
    };
    let resp = provider(&server.uri())
        .search_with_options(&staan_key(), &r, &opts)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);

    server.verify().await;
}

#[tokio::test]
async fn exclude_domains_safesearch_off_and_page_zero_offset_omitted() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(body_json(json!({
            "q": "news",
            "market": "de-de",
            "safesearch": "off",
            "exclude_domains": ["spam.example", "ads.example/path"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_staan_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("news");
    r.offset = Some(0); // page 0 -> offset omitted
    r.safesearch = Some("off".into());
    let opts = StaanSearchOptions {
        market: Some("de-de".into()),
        include_domains: None,
        exclude_domains: Some(vec!["spam.example".into(), "ads.example/path".into()]),
    };
    let resp = provider(&server.uri())
        .search_with_options(&staan_key(), &r, &opts)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);

    server.verify().await;
}

#[tokio::test]
async fn mapping_skips_empty_urls_falls_back_to_url_host_and_truncates_count() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(body_partial_json(json!({"q": "rust"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "search_id": "search-2",
            "web": {
                "results": [
                    {
                        "title": "One",
                        "url": "https://one.example/a",
                        "snippet": "First",
                        "hostname": "one.example",
                        "favicon_url": "https://one.example/favicon.ico"
                    },
                    {
                        "title": "Missing URL",
                        "url": "   ",
                        "snippet": "Skipped"
                    },
                    {
                        "title": "Two",
                        "url": "https://www.two.example/b",
                        "snippet": "Second",
                        "hostname": "",
                        "favicon_url": ""
                    },
                    {
                        "title": "Three",
                        "url": "https://three.example/c",
                        "snippet": "Third"
                    }
                ]
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.count = Some(2);
    let resp = provider(&server.uri())
        .search(&staan_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 2, "count truncates after mapping");
    let one = &resp.results[0];
    assert_eq!(one.title, "One");
    assert_eq!(one.site_name.as_deref(), Some("one.example"));
    assert_eq!(
        one.site_icon.as_deref(),
        Some("https://one.example/favicon.ico")
    );

    // Empty hostname falls back to URL host; empty favicon becomes None.
    let two = &resp.results[1];
    assert_eq!(two.title, "Two");
    assert_eq!(two.url, "https://www.two.example/b");
    assert_eq!(two.snippet, "Second");
    assert_eq!(two.summary, "Second");
    assert_eq!(two.site_name.as_deref(), Some("www.two.example"));
    assert!(two.site_icon.is_none());

    server.verify().await;
}

#[tokio::test]
async fn tolerant_response_shape_and_empty_results() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&staan_key(), &req("q"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());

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
        req(&"x".repeat(401)),
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            count: Some(11), // Staan returns a fixed 10 per page
            ..req("ok")
        },
        SearchRequest {
            offset: Some(4),
            ..req("ok")
        },
        SearchRequest {
            safesearch: Some("bogus".into()),
            ..req("ok")
        },
    ];
    for case in bad_requests {
        let err = p.search(&staan_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    let bad_options = vec![
        StaanSearchOptions {
            market: Some("zh-cn".into()),
            ..Default::default()
        },
        StaanSearchOptions {
            market: Some("en-US".into()),
            ..Default::default()
        },
        StaanSearchOptions {
            include_domains: Some(vec!["a.com".into()]),
            exclude_domains: Some(vec!["b.com".into()]),
            ..Default::default()
        },
        StaanSearchOptions {
            include_domains: Some(vec!["a.com".into(); 21]),
            ..Default::default()
        },
        StaanSearchOptions {
            exclude_domains: Some(vec!["a.com".into(); 21]),
            ..Default::default()
        },
        StaanSearchOptions {
            include_domains: Some(vec!["Example.com".into()]),
            ..Default::default()
        },
        StaanSearchOptions {
            include_domains: Some(vec!["https://example.com".into()]),
            ..Default::default()
        },
        StaanSearchOptions {
            include_domains: Some(vec!["www.example.com".into()]),
            ..Default::default()
        },
        StaanSearchOptions {
            exclude_domains: Some(vec!["bad domain.com".into()]),
            ..Default::default()
        },
        StaanSearchOptions {
            include_domains: Some(vec!["".into()]),
            ..Default::default()
        },
    ];
    for opts in bad_options {
        let err = p
            .search_with_options(&staan_key(), &req("ok"), &opts)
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
    let mut ok = req(&"x".repeat(400));
    ok.count = Some(10);
    ok.offset = Some(3);
    ok.safesearch = Some("strict".into());
    assert!(validate_request(&ok).is_ok());
    assert!(validate_request(&req(&"测".repeat(400))).is_ok());
    assert!(
        validate_options(&StaanSearchOptions {
            market: Some("de-de".into()),
            include_domains: Some(vec!["docs.rs".into(), "example.com/path".into()]),
            exclude_domains: None,
        })
        .is_ok()
    );
    assert!(
        validate_options(&StaanSearchOptions {
            market: Some("en-us".into()),
            include_domains: Some(vec![]),
            exclude_domains: Some(vec!["b.com".into(); 20]),
        })
        .is_ok()
    );
}

#[tokio::test]
async fn non_retryable_4xx_errors_are_returned_after_one_attempt() {
    for status in [400u16, 401, 403] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(SEARCH_PATH))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "error": {"message": "request rejected"}
            })))
            .expect(1) // MUST NOT retry
            .mount(&server)
            .await;

        let err = provider(&server.uri())
            .search(&staan_key(), &req("q"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Upstream { status: s, .. } if s == status),
            "expected {status}, got {err:?}"
        );
        assert!(!err.is_retryable(), "{status} must not be retryable");
        assert!(err.to_string().contains("request rejected"), "{err}");
        server.verify().await;
    }
}

#[tokio::test]
async fn rate_limited_429_retries() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "0")
                .set_body_json(json!({"error": {"message": "Too many requests"}})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_staan_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&staan_key(), &req("rust async"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2);
    server.verify().await;
}
