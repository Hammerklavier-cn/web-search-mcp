#![cfg(feature = "serper")]
//! Serper image-search adapter tests (provider-level, wiremock upstream).

mod common;

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::serper::{
    MAX_COUNT, MAX_QUERY_CHARS, SerperProvider, validate_image_options, validate_image_request,
};
use web_search_mcp::provider::{
    ImageQuery, ImageSearchMode, ImageSearchProvider, ImageSearchRequest,
};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERPER_IMAGES_PATH: &str = "/images";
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

fn t2i(query: &str) -> ImageSearchRequest {
    ImageSearchRequest {
        mode: ImageSearchMode::TextToImage,
        query: Some(query.into()),
        image: None,
        count: None,
        ori_question: None,
        localization: None,
        need_content: false,
        use_cache: None,
    }
}

/// Sample Serper `/images` response (shape per Serper docs / OpenAPI).
fn sample_images_response() -> Value {
    json!({
        "searchParameters": {"q": "apple inc", "type": "images", "num": 5},
        "images": [
            {
                "title": "Apple Inc. - Wikipedia",
                "imageUrl": "https://upload.wikimedia.org/wikipedia/commons/f/fa/Apple_logo_black.svg",
                "imageWidth": 814,
                "imageHeight": 1000,
                "thumbnailUrl": "https://encrypted-tbn0.gstatic.com/images?q=tbn:apple",
                "thumbnailWidth": 403,
                "thumbnailHeight": 496,
                "source": "Wikipedia",
                "domain": "en.wikipedia.org",
                "link": "https://en.wikipedia.org/wiki/Apple_Inc.",
                "googleUrl": "https://www.google.com/imgres?imgurl=apple",
                "position": 1
            },
            {
                "title": "Fallback title only",
                "imageUrl": "https://img.example.com/photo.png",
                "thumbnailUrl": "https://thumb.example.com/photo.jpg",
                "domain": "example.com",
                "link": "https://example.com/gallery"
            }
        ],
        "credits": 1
    })
}

#[tokio::test]
async fn post_images_with_x_api_key_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_IMAGES_PATH))
        .and(header("x-api-key", TEST_KEY))
        .and(body_partial_json(json!({"q": "apple inc", "num": 5})))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_images_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = t2i("apple inc");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .image_search(&key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 2);
    let hit = &resp.results[0];
    assert_eq!(
        hit.image.originurl.as_deref(),
        Some("https://upload.wikimedia.org/wikipedia/commons/f/fa/Apple_logo_black.svg")
    );
    assert_eq!(
        hit.image.url.as_deref(),
        Some("https://upload.wikimedia.org/wikipedia/commons/f/fa/Apple_logo_black.svg"),
        "Serper returns direct image URLs, not expiring temporary links"
    );
    assert_eq!(
        hit.image.thumbnail_url.as_deref(),
        Some("https://encrypted-tbn0.gstatic.com/images?q=tbn:apple")
    );
    assert_eq!(hit.image.image_alt, "Apple Inc. - Wikipedia");
    assert_eq!(hit.title, "Apple Inc. - Wikipedia");
    assert_eq!(
        hit.url, "https://en.wikipedia.org/wiki/Apple_Inc.",
        "url is the source page URL, not the image URL"
    );
    assert_eq!(hit.snippet, "Wikipedia");
    assert!(hit.summary.contains("Wikipedia"), "{}", hit.summary);
    assert!(
        hit.summary.contains("Apple Inc. - Wikipedia"),
        "{}",
        hit.summary
    );
    assert!(hit.content.is_empty());
    assert_eq!(hit.site_name.as_deref(), Some("Wikipedia"));
    assert!(hit.site_icon.is_none());
    assert!(hit.date.is_none());
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());

    // Missing `source` falls back to the title for snippet/summary and to the
    // domain for site_name.
    let second = &resp.results[1];
    assert_eq!(second.title, "Fallback title only");
    assert_eq!(second.image.image_alt, "Fallback title only");
    assert_eq!(second.snippet, "Fallback title only");
    assert_eq!(second.summary, "Fallback title only");
    assert_eq!(second.site_name.as_deref(), Some("example.com"));
    assert_eq!(second.url, "https://example.com/gallery");
}

#[tokio::test]
async fn locale_forwarded_lowercase_and_missing_images_defaults_empty() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_IMAGES_PATH))
        .and(header("x-api-key", TEST_KEY))
        .and(body_partial_json(json!({
            "q": "lion",
            "num": 50,
            "gl": "cn",
            "hl": "zh-cn"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "searchParameters": {"q": "lion"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = t2i("lion");
    r.count = Some(50);
    let resp = provider(&server.uri())
        .image_search_with_options(&key(), &r, Some("CN"), Some("zh-CN"))
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing images defaults to an empty list"
    );
}

#[tokio::test]
async fn image_to_image_and_invalid_params_rejected_before_http() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());

    // ImageToImage is rejected with the exact message, with or without an
    // image attached, and never reaches HTTP.
    let i2i = ImageSearchRequest {
        mode: ImageSearchMode::ImageToImage,
        query: None,
        image: Some(ImageQuery {
            url: Some("https://example.com/a.png".into()),
            base64: None,
            region: None,
        }),
        count: None,
        ori_question: None,
        localization: None,
        need_content: false,
        use_cache: None,
    };
    let err = p.image_search(&key(), &i2i).await.unwrap_err();
    match err {
        Error::InvalidParam(msg) => {
            assert_eq!(msg, "Serper only supports text-to-image search")
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // TextToImage with invalid query/count/image/image modes.
    let mut with_image = t2i("poster");
    with_image.image = Some(ImageQuery {
        url: Some("https://example.com/a.png".into()),
        base64: None,
        region: None,
    });
    let bad = vec![
        ImageSearchRequest {
            query: None,
            ..t2i("x")
        },
        t2i(""),
        t2i("   "),
        t2i(&"x".repeat(MAX_QUERY_CHARS + 1)),
        with_image,
        ImageSearchRequest {
            count: Some(0),
            ..t2i("ok")
        },
        ImageSearchRequest {
            count: Some(MAX_COUNT + 1),
            ..t2i("ok")
        },
    ];
    for case in bad {
        let err = p.image_search(&key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // Locale option validation (applies to the tools/inherent path).
    let ok = t2i("ok");
    for (country, lang) in [
        (Some("USA"), None),
        (Some("ALL"), None),
        (None, Some("e".to_string())),
        (None, Some("en_US".to_string())),
    ] {
        let err = validate_image_options(&ok, country, lang.as_deref()).unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
        let err = p
            .image_search_with_options(&key(), &ok, country, lang.as_deref())
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // Zero HTTP calls were made for any invalid case.
    server.verify().await;

    // Boundaries are valid.
    let mut boundary = t2i(&"测".repeat(MAX_QUERY_CHARS));
    boundary.count = Some(MAX_COUNT);
    assert!(validate_image_request(&boundary).is_ok());
    assert!(validate_image_options(&boundary, Some("us"), Some("zh-cn")).is_ok());
}

#[tokio::test]
async fn forbidden_403_maps_message_without_retry_or_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_IMAGES_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "message": "Unauthorized. Sign up for a free account.",
            "statusCode": 403
        })))
        .expect(1) // 403 is NOT retried
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .image_search(&key(), &t2i("apple"))
        .await
        .unwrap_err();
    let message = err.to_string();
    assert!(message.contains("403"), "{message}");
    assert!(message.contains("Unauthorized"), "{message}");
    assert!(
        !message.contains(TEST_KEY),
        "key leaked in error: {message}"
    );
}
