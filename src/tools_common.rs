//! Shared helpers for provider MCP tool handlers (feature-independent so any
//! provider's tools can use them, e.g. `/brave` without `deepseek` enabled).

use rmcp::model::{CallToolResult, ErrorData};
use rmcp::service::RequestContext;
use rmcp::RoleServer;

use crate::credentials::ApiKey;
use crate::error::Error;

/// Key resolution for provider tool handlers: HTTP mode reads
/// `Authorization: Bearer <key>` from the request parts injected by the
/// streamable HTTP transport; stdio mode uses the static env key.
pub(crate) fn resolve_key(
    static_key: &Option<ApiKey>,
    ctx: &RequestContext<RoleServer>,
) -> Result<ApiKey, Error> {
    if let Some(parts) = ctx.extensions.get::<http::request::Parts>() {
        if let Some(value) = parts.headers.get(http::header::AUTHORIZATION) {
            if let Some(key) = ApiKey::from_bearer_header(value.to_str().unwrap_or("")) {
                return Ok(key);
            }
        }
    }
    static_key.clone().ok_or(Error::MissingCredentials)
}

/// Map crate errors onto MCP failure modes: invalid params / missing key are
/// protocol errors (`Err(ErrorData)`); upstream failures are tool-level errors
/// (`CallToolResult::structured_error`) so the model can read the message.
pub(crate) fn into_tool_result(e: Error) -> Result<CallToolResult, ErrorData> {
    match e {
        Error::InvalidParam(msg) => Err(ErrorData::invalid_params(msg, None)),
        Error::MissingCredentials => Err(ErrorData::invalid_params(e.to_string(), None)),
        other => Ok(CallToolResult::structured_error(
            serde_json::json!({ "message": other.to_string() }),
        )),
    }
}

/// Serialize a provider response into a structured MCP tool result.
pub(crate) fn to_structured<T: serde::Serialize>(resp: &T) -> Result<CallToolResult, ErrorData> {
    let value =
        serde_json::to_value(resp).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    Ok(CallToolResult::structured(value))
}
