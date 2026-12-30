#![cfg(feature = "zhipu")]

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::zhipu::{
    ZhipuProvider, ZhipuSearchOptions, validate_request, validate_request_with_options,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ZHIPU_SEARCH_PATH: &str = "/api/paas/v4/web_search";

fn provider(base_url: &str) -> ZhipuProvider {
    let _ = web_search_mcp::tls::install();
    ZhipuProvider::new(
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

fn zhipu_key() -> ApiKey {
    ApiKey::new("zhipu-test-key")
}

#[tokio::test]
async fn post_with_bearer_maps_response_fields() {
    let server = MockServer::start().await;
    let long_content: String = "智谱搜索摘要".repeat(50); // 300 chars
    let mut body = json!({
        "id": "task-1",
        "created": 1748261757,
        "request_id": "req-1",
        "search_intent": [{"query": "rust async", "intent": "SEARCH_ALL", "keywords": "rust async"}],
        "search_result": [{
            "title": "Rust Async 指南",
            "content": long_content,
            "link": "https://example.com/rust-async",
            "media": "Example 文档",
            "icon": "https://example.com/favicon.ico",
            "refer": "ref_1",
            "publish_date": "2026-12-30"
        }, {
            "title": "No link result",
            "content": "dropped because link is blank",
            "link": ""
        }]
    });
    body["search_result"][0]["content"] = json!(long_content);

    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .and(header("authorization", "Bearer zhipu-test-key"))
        .and(body_partial_json(json!({
            "search_query": "rust async",
            "search_engine": "search_pro",
            "search_intent": false,
            "count": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&zhipu_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1, "blank-link results are dropped");
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Rust Async 指南");
    assert_eq!(hit.url, "https://example.com/rust-async");
    assert_eq!(hit.snippet.chars().count(), 200);
    assert_eq!(hit.snippet, format!("{}智谱", "智谱搜索摘要".repeat(33)));
    assert_eq!(hit.summary, long_content);
    assert_eq!(hit.summary.chars().count(), 300);
    assert!(hit.content.is_empty(), "Zhipu web_search has no full body");
    assert_eq!(hit.site_name.as_deref(), Some("Example 文档"));
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://example.com/favicon.ico")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-30"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());
    server.verify().await;
}

#[tokio::test]
async fn options_forwarded_and_missing_search_result_is_empty() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .and(header("authorization", "Bearer zhipu-test-key"))
        .and(body_partial_json(json!({
            "search_query": "财经新闻",
            "search_engine": "search_pro_quark",
            "search_intent": false,
            "count": 15,
            "search_recency_filter": "oneWeek",
            "content_size": "high"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "task-2",
            "created": 1748261757,
            "request_id": "req-2"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("财经新闻");
    r.count = Some(15);
    let opts = ZhipuSearchOptions {
        search_engine: Some("search_pro_quark".into()),
        search_recency_filter: Some("oneWeek".into()),
        content_size: Some("high".into()),
    };
    let resp = provider(&server.uri())
        .search_with_options(&zhipu_key(), &r, &opts)
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing search_result defaults to empty"
    );
    server.verify().await;
}

#[tokio::test]
async fn empty_search_result_and_missing_optional_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "task-3",
            "created": 1,
            "search_result": [{
                "title": "Minimal",
                "content": "short",
                "link": "https://example.com/minimal",
                "media": "",
                "publish_date": ""
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&zhipu_key(), &req("minimal"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.snippet, "short");
    assert_eq!(hit.summary, "short");
    assert!(hit.site_name.is_none());
    assert!(hit.site_icon.is_none());
    assert!(hit.date.is_none());

    server.reset().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "task-4",
            "created": 1,
            "search_result": []
        })))
        .expect(1)
        .mount(&server)
        .await;
    let resp = provider(&server.uri())
        .search(&zhipu_key(), &req("empty"))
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
    let key = zhipu_key();
    let defaults = ZhipuSearchOptions::default();

    let bad_requests = vec![
        req(""),
        req("   "),
        req(&"x".repeat(71)), // Zhipu maxLength 70
        req(&"测".repeat(71)),
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            count: Some(51), // Zhipu max 50
            ..req("ok")
        },
    ];
    for case in bad_requests {
        let err = p.search(&key, &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    let bad_options = vec![
        ZhipuSearchOptions {
            search_engine: Some("search_bogus".into()),
            ..Default::default()
        },
        ZhipuSearchOptions {
            search_recency_filter: Some("oneDecade".into()),
            ..Default::default()
        },
        ZhipuSearchOptions {
            content_size: Some("low".into()),
            ..Default::default()
        },
    ];
    for opts in bad_options {
        let err = p
            .search_with_options(&key, &req("ok"), &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // search_pro_sogou only accepts count 10/20/30/40/50.
    let sogou = ZhipuSearchOptions {
        search_engine: Some("search_pro_sogou".into()),
        ..Default::default()
    };
    let mut bad_sogou = req("ok");
    bad_sogou.count = Some(15);
    let err = p
        .search_with_options(&key, &bad_sogou, &sogou)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::InvalidParam(_)),
        "expected InvalidParam, got {err:?}"
    );

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;

    // Valid boundary values pass local validation (no HTTP involved).
    assert!(validate_request(&req("ok")).is_ok());
    let max_query = SearchRequest {
        query: "测".repeat(70),
        count: Some(50),
        ..req("")
    };
    assert!(validate_request(&max_query).is_ok());
    assert!(validate_request_with_options(&max_query, &defaults).is_ok());
    let mut sogou_ok = req("ok");
    sogou_ok.count = Some(30);
    assert!(validate_request_with_options(&sogou_ok, &sogou).is_ok());
    let all_opts = ZhipuSearchOptions {
        search_engine: Some("search_pro_quark".into()),
        search_recency_filter: Some("noLimit".into()),
        content_size: Some("high".into()),
    };
    assert!(validate_request_with_options(&req("ok"), &all_opts).is_ok());
}

#[tokio::test]
async fn upstream_error_envelope_mapped_without_key_leak_and_401_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {"code": "1001", "message": "Header 中未收到 Authentication 参数，无法进行身份验证"}
        })))
        .expect(1) // 401 must not be retried
        .mount(&server)
        .await;

    let secret = "zhipu-super-secret-key-xyz";
    let err = provider(&server.uri())
        .search(&ApiKey::new(secret), &req("x"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 401);
            assert_eq!(code.as_deref(), Some("1001"));
            assert!(message.contains("Authentication"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.is_retryable(), "401 must not be retryable");
    assert!(
        !err.to_string().contains(secret),
        "error must never leak the API key: {err}"
    );
    server.verify().await;
}

#[tokio::test]
async fn numeric_error_code_and_200_error_envelope_handled() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {"code": 1214, "message": "search_query 参数非法"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&zhipu_key(), &req("x"))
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
            assert_eq!(code.as_deref(), Some("1214"));
            assert!(message.contains("search_query"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.is_retryable());
    server.reset().await;

    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "task-err",
            "error": {"code": "1701", "message": "网络搜索并发已达上限，请稍后重试"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&zhipu_key(), &req("x"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 200);
            assert_eq!(code.as_deref(), Some("1701"));
            assert!(message.contains("并发"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.is_retryable());
    server.verify().await;
}
