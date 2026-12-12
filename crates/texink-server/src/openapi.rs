use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(title = "TexInk API", description = "TexInk v2 REST API"),
    paths(crate::health::live, crate::health::ready),
    components(schemas(
        crate::health::HealthStatus,
        texink_contracts::ErrorBody,
        texink_contracts::error::ErrorDetail,
        texink_contracts::ErrorCode,
        texink_contracts::ProjectRole,
    ))
)]
pub struct ApiDoc;

/// The OpenAPI document as pretty JSON, used by the drift check in CI.
pub fn document_json() -> String {
    ApiDoc::openapi()
        .to_pretty_json()
        .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
}
