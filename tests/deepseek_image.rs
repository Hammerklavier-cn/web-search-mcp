//! DeepSeek image search adapter (M1 provider task).
//! Remove the `#[ignore]` attributes when the adapter is implemented.

mod common;

use web_search_mcp::error::Error;
use web_search_mcp::provider::deepseek::DeepSeekProvider;
use web_search_mcp::provider::{
    ContentBlock, ImageQuery, ImageRegion, ImageSearchMode, ImageSearchProvider, ImageSearchRequest,
};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> DeepSeekProvider {
    let _ = web_search_mcp::tls::install();
    DeepSeekProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
    )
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

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek image search"]
async fn text_to_image_roundtrip_with_content_blocks() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({
            "type": "text_to_image", "query": "DeepSeek V4 发布海报", "count": 5, "need_content": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_image_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = t2i("DeepSeek V4 发布海报");
    r.count = Some(5);
    r.need_content = true;
    let resp = provider(&server.uri())
        .image_search(&common::test_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(
        hit.image.originurl.as_deref(),
        Some("https://img.example.com/deepseek-v4-poster.png")
    );
    assert_eq!(
        hit.image.url.as_deref(),
        Some("https://example.com/image/token")
    );
    assert_eq!(hit.url, "https://example.com/posters/deepseek-v4");
    assert_eq!(hit.content.len(), 3);
    assert!(
        matches!(&hit.content[1], ContentBlock::Image { img_url, .. } if img_url.contains("poster"))
    );
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek image search"]
async fn image_to_image_with_url_and_region() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({
            "type": "image_to_image",
            "image": {
                "url": "https://example.com/q.png",
                "region": {"x_min": 0.15, "y_min": 0.10, "x_max": 0.85, "y_max": 0.90}
            },
            "query": "同风格海报"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;

    let r = ImageSearchRequest {
        mode: ImageSearchMode::ImageToImage,
        query: Some("同风格海报".into()),
        image: Some(ImageQuery {
            url: Some("https://example.com/q.png".into()),
            base64: None,
            region: Some(ImageRegion {
                x_min: Some(0.15),
                y_min: Some(0.10),
                x_max: Some(0.85),
                y_max: Some(0.90),
            }),
        }),
        count: None,
        ori_question: None,
        localization: None,
        need_content: false,
        use_cache: None,
    };
    provider(&server.uri())
        .image_search(&common::test_key(), &r)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek image search"]
async fn image_to_image_with_base64() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({
            "type": "image_to_image", "image": {"base64": "QUJDRA=="}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;

    let r = ImageSearchRequest {
        mode: ImageSearchMode::ImageToImage,
        query: None,
        image: Some(ImageQuery {
            url: None,
            base64: Some("QUJDRA==".into()),
            region: None,
        }),
        count: None,
        ori_question: None,
        localization: None,
        need_content: false,
        use_cache: None,
    };
    provider(&server.uri())
        .image_search(&common::test_key(), &r)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek image search"]
async fn need_content_false_yields_empty_content() {
    let server = MockServer::start().await;
    let mut body = common::sample_image_response();
    body["results"][0]["content"] = serde_json::json!([]);
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .image_search(&common::test_key(), &t2i("poster"))
        .await
        .unwrap();
    assert!(resp.results[0].content.is_empty());
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek image search"]
async fn text_to_image_with_image_is_rejected_locally() {
    let server = MockServer::start().await;
    let mut r = t2i("poster");
    r.image = Some(ImageQuery {
        url: Some("https://example.com/q.png".into()),
        base64: None,
        region: None,
    });
    let err = provider(&server.uri())
        .image_search(&common::test_key(), &r)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidParam(_)), "unexpected: {err:?}");
}
