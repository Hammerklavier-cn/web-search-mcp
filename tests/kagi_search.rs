#![cfg(feature = "kagi")]

mod common;

use std::time::{Duration, Instant};

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::kagi::{
    KagiProvider, KagiSearchOptions, KagiWorkflow, validate_options, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/api/v1/search";

fn provider(base_url: &str) -> KagiProvider {
    let _ = web_search_mcp::tls::install();
    KagiProvider::new(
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

fn kagi_key() -> ApiKey {
    ApiKey::new("kagi-test-key")
}

fn sample_response() -> serde_json::Value {
    json!({
        "meta": {"trace": "abc123", "ms": 314, "node": "us-east4"},
        "data": {
            "search": [{
                "url": "https://en.wikipedia.org/wiki/Steve_Jobs",
                "title": "Steve Jobs - Wikipedia",
                "snippet": "American businessman and co-founder of Apple.",
                "time": "2012-02-23T07:00:59Z",
                "image": {"url": "https://p.kagi.com/proxy/th?c=abc", "height": 300, "width": 310},
                "props": {
                    "language": "en",
                    "language_probability": 0.96,
                    "group_id": "en.wikipedia.org"
                }
            }]
        }
    })
}

#[tokio::test]
async fn post_with_bearer_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer kagi-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "query": "steve jobs",
            "limit": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("steve jobs");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&kagi_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Steve Jobs - Wikipedia");
    assert_eq!(hit.url, "https://en.wikipedia.org/wiki/Steve_Jobs");
    assert_eq!(hit.snippet, "American businessman and co-founder of Apple.");
    assert_eq!(hit.summary, hit.snippet);
    assert!(
        hit.content.is_empty(),
        "Kagi search returns no full content"
    );
    assert_eq!(hit.site_name.as_deref(), Some("en.wikipedia.org"));
    assert!(hit.site_icon.is_none());
    assert_eq!(hit.date.as_deref(), Some("2012-02-23T07:00:59Z"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());
}

#[tokio::test]
async fn optional_params_forwarded_and_missing_fields_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer kagi-test-key"))
        .and(body_partial_json(json!({
            "query": "q",
            "workflow": "news",
            "page": 3,
            "filters": {
                "region": "CN",
                "after": "2026-01-01",
                "before": "2026-12-31",
                "safe_search": false
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {},
            "data": {}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("q");
    r.country = Some("cn".into()); // lower-case locally, upper-cased upstream
    r.freshness = Some("2026-01-01to2026-12-31".into());
    r.safesearch = Some("off".into());
    r.offset = Some(2); // zero-based -> Kagi page 3
    let opts = KagiSearchOptions {
        workflow: Some(KagiWorkflow::News),
        timeout: Some(2.5),
        lens_id: Some("programming".into()),
    };
    let resp = provider(&server.uri())
        .search_with_options(&kagi_key(), &r, &opts)
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing data buckets default to empty"
    );
}

#[tokio::test]
async fn relative_freshness_and_news_bucket_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(body_partial_json(json!({
            "query": "q",
            "workflow": "news",
            "filters": {"safe_search": true}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "news": [{
                    "url": "https://example.com/news",
                    "title": "Breaking News",
                    "snippet": "News snippet",
                    "props": {"group_id": "example.com"}
                }]
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("q");
    r.freshness = Some("pw".into());
    r.safesearch = Some("strict".into());
    let opts = KagiSearchOptions {
        workflow: Some(KagiWorkflow::News),
        ..Default::default()
    };
    let resp = provider(&server.uri())
        .search_with_options(&kagi_key(), &r, &opts)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert_eq!(resp.results[0].title, "Breaking News");
    assert_eq!(resp.results[0].snippet, "News snippet");
    assert_eq!(resp.results[0].site_name.as_deref(), Some("example.com"));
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
            count: Some(1025), // Kagi max is 1024
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(10), // max 9 -> page 10
            ..req("ok")
        },
        SearchRequest {
            country: Some("USA".into()), // must be 2 letters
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
            search_lang: Some("e".into()),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&kagi_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // Invalid options are also rejected locally.
    for opts in [
        KagiSearchOptions {
            timeout: Some(0.2),
            ..Default::default()
        },
        KagiSearchOptions {
            timeout: Some(5.0),
            ..Default::default()
        },
        KagiSearchOptions {
            lens_id: Some("   ".into()),
            ..Default::default()
        },
    ] {
        let err = p
            .search_with_options(&kagi_key(), &req("ok"), &opts)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::InvalidParam(_)), "{err:?}");
        assert!(validate_options(&opts).is_err());
    }

    server.verify().await;
    server.reset().await;

    // Valid boundary values must pass local validation (not InvalidParam).
    let mut ok = req("q");
    ok.count = Some(1024);
    ok.offset = Some(9);
    ok.country = Some("cn".into());
    ok.freshness = Some("2026-01-01to2026-12-31".into());
    let err = p.search(&kagi_key(), &ok).await.unwrap_err();
    assert!(
        !matches!(err, Error::InvalidParam(_)),
        "valid params rejected: {err}"
    );

    assert!(
        validate_request(&SearchRequest {
            query: "测".repeat(10_000),
            ..req("ok")
        })
        .is_ok()
    );
}

#[tokio::test]
async fn rate_limited_retries_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "1")
                .set_body_json(json!({
                    "meta": {"trace": "t1"},
                    "data": null,
                    "error": [{"code": "rate_limited", "message": "Too many requests"}]
                })),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&server)
        .await;

    let start = Instant::now();
    let resp = provider(&server.uri())
        .search(&kagi_key(), &req("steve jobs"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "must honor Retry-After seconds"
    );
}

#[tokio::test]
async fn unauthorized_401_is_not_retried_and_does_not_leak_key() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "meta": {"trace": "t401"},
            "data": null,
            "error": [{"code": "2", "url": "https://help.kagi.com/api/errors#unauthorized", "message": "Unauthorized"}]
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let key = ApiKey::new("super-secret-kagi-key");
    let err = provider(&server.uri())
        .search(&key, &req("q"))
        .await
        .unwrap_err();
    match err {
        Error::Upstream { status, .. } => assert_eq!(status, 401),
        other => panic!("unexpected: {other:?}"),
    }
    let text = err.to_string();
    assert!(!text.contains("super-secret-kagi-key"), "{text}");
}
