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

/// The full OpenAPI document: server routes merged with the API crate's.
pub fn document() -> utoipa::openapi::OpenApi {
    let mut doc = ApiDoc::openapi();
    doc.merge(texink_api::ApiDoc::openapi());
    doc.merge(texink_admin::ApiDoc::openapi());
    doc.merge(texink_admin::lifetime::LifetimeDoc::openapi());
    doc
}

/// The OpenAPI document as pretty JSON, used by the drift check in CI.
pub fn document_json() -> String {
    document()
        .to_pretty_json()
        .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn operation_ids_are_unique() {
        // The TypeScript client keys operations by id: a clash silently
        // gives one route the other's types.
        let doc: serde_json::Value =
            serde_json::from_str(&super::document_json()).expect("valid JSON");
        let mut seen = std::collections::HashSet::new();
        for item in doc["paths"].as_object().expect("paths").values() {
            for op in item.as_object().expect("path item").values() {
                if let Some(id) = op.get("operationId").and_then(|v| v.as_str()) {
                    assert!(seen.insert(id.to_owned()), "duplicate operationId {id}");
                }
            }
        }
    }
}
