//! Admin chapter panel (`/api/v1/admin/*`): `admin` or `moderator` only.
//!
//! The search and the five chapter actions reuse the HTML admin handlers'
//! services. Mutations answer `204` and the client re-reads
//! `GET /api/v1/admin/items?q=` - without `q` the list is empty by design, the
//! same as the HTML search.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mediatracker_api_types::{
    AdminBindRequest, AdminBindingDto, AdminEnrichChaptersRequest, AdminItemDto, AdminItemRequest,
    AdminItemsResponse, AdminManualChaptersRequest, AdminRefreshDetailsRequest, AdminUnbindRequest,
    ApiError, JobAcceptedResponse, codes,
};
use serde::Deserialize;

use super::error;
use crate::app_state::AppState;
use crate::middleware::CurrentUser;

#[derive(Debug, Deserialize)]
pub struct AdminItemsQuery {
    pub q: Option<String>,
}

/// `GET /api/v1/admin/items?q=`: chapter-capable titles matching the title
/// (up to 20, newest first) with their manual-count flag and source bindings.
pub async fn items(
    user: CurrentUser,
    State(state): State<AppState>,
    params: Result<Query<AdminItemsQuery>, QueryRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Query(params) = match params {
        Ok(params) => params,
        Err(rejection) => {
            return error::response(
                rejection.status(),
                ApiError::new(codes::INVALID_QUERY, rejection.body_text()),
            );
        }
    };
    let raw = params.q.unwrap_or_default();
    let q = raw.trim();
    if q.is_empty() {
        return field_error("q", "Required: search a title");
    }

    let rows = crate::routes::admin::search_chapter_items(&state.db, Some(q)).await;
    Json(AdminItemsResponse {
        items: rows.iter().map(item_dto).collect(),
    })
    .into_response()
}

/// `POST /api/v1/admin/chapters/manual`: pin a manual chapter count.
pub async fn manual_chapters(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminManualChaptersRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let mut fields = BTreeMap::new();
    let provider = request.provider.trim();
    let external_id = request.external_id.trim();
    validate_key(&mut fields, provider, external_id);
    if request.chapters < 0 {
        fields.insert("chapters".to_string(), "Must not be negative".to_string());
    }
    if !fields.is_empty() {
        return validation(fields);
    }
    if let Some(response) = ensure_item(&state, provider, external_id).await {
        return response;
    }

    match crate::services::chapters::set_manual_chapters(
        &state.db,
        provider,
        external_id,
        request.chapters,
    )
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error::internal("api admin: set manual chapters", e),
    }
}

/// `POST /api/v1/admin/chapters/reset`: drop the manual pin.
pub async fn reset_chapters(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminItemRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let mut fields = BTreeMap::new();
    let provider = request.provider.trim();
    let external_id = request.external_id.trim();
    validate_key(&mut fields, provider, external_id);
    if !fields.is_empty() {
        return validation(fields);
    }
    if let Some(response) = ensure_item(&state, provider, external_id).await {
        return response;
    }

    match crate::services::chapters::clear_manual_chapters(&state.db, provider, external_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error::internal("api admin: clear manual chapters", e),
    }
}

/// `POST /api/v1/admin/chapters/bind`: bind a known source id, then enrich
/// the chapter count from it (one synchronous provider call).
pub async fn bind(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminBindRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let mut fields = BTreeMap::new();
    let provider = request.provider.trim();
    let external_id = request.external_id.trim();
    let source = request.source.trim();
    let source_id = request.source_id.trim();
    validate_key(&mut fields, provider, external_id);
    if !crate::services::source_ids::is_known_source(source) {
        fields.insert("source".to_string(), "Unknown source".to_string());
    }
    if source_id.is_empty() {
        fields.insert("source_id".to_string(), "Required".to_string());
    }
    if !fields.is_empty() {
        return validation(fields);
    }
    let item = match ensure_item_loaded(&state, provider, external_id).await {
        Ok(Some(item)) => item,
        Ok(None) => return not_found("Media not found"),
        Err(e) => return error::internal("api admin: load item", e),
    };

    if let Err(e) = crate::services::source_ids::set_source_id(
        &state.db,
        provider,
        external_id,
        source,
        source_id,
    )
    .await
    {
        return error::internal("api admin: set source id", e);
    }

    if let Some(new_count) = crate::services::chapter_enrich::enrich_chapter_count(
        &state.db,
        provider,
        external_id,
        &item.media_type,
    )
    .await
    {
        tracing::info!(
            provider,
            external_id,
            source,
            new_count,
            "api admin: chapter count bound"
        );
    }

    StatusCode::NO_CONTENT.into_response()
}

/// `POST /api/v1/admin/chapters/unbind`: remove one source binding.
pub async fn unbind(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminUnbindRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let mut fields = BTreeMap::new();
    let provider = request.provider.trim();
    let external_id = request.external_id.trim();
    let source = request.source.trim();
    validate_key(&mut fields, provider, external_id);
    if source.is_empty() {
        fields.insert("source".to_string(), "Required".to_string());
    }
    if !fields.is_empty() {
        return validation(fields);
    }

    match crate::services::source_ids::delete_source_id(&state.db, provider, external_id, source)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => not_found("Binding not found"),
        Err(e) => error::internal("api admin: delete source id", e),
    }
}

/// `POST /api/v1/admin/chapters/refresh`: re-enrich one item's chapter count
/// and official metadata synchronously.
pub async fn refresh_chapters(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminItemRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let mut fields = BTreeMap::new();
    let provider = request.provider.trim();
    let external_id = request.external_id.trim();
    validate_key(&mut fields, provider, external_id);
    if !fields.is_empty() {
        return validation(fields);
    }
    let item = match ensure_item_loaded(&state, provider, external_id).await {
        Ok(Some(item)) => item,
        Ok(None) => return not_found("Media not found"),
        Err(e) => return error::internal("api admin: load item", e),
    };

    let applied = crate::services::chapter_enrich::enrich_chapter_count(
        &state.db,
        provider,
        external_id,
        &item.media_type,
    )
    .await;
    if let Err(e) = crate::services::chapter_meta_enrich::enrich_official_meta_for_key_force(
        &state.db,
        provider,
        external_id,
        None,
    )
    .await
    {
        tracing::warn!(provider, external_id, error = %e, "api admin: official meta refresh failed");
    }
    tracing::info!(
        provider,
        external_id,
        applied,
        "api admin: chapters refreshed"
    );

    StatusCode::NO_CONTENT.into_response()
}

/// `POST /api/v1/admin/refresh-details`: start the background metadata refresh
/// for media rows matching the optional filters (`provider <> 'manual'`).
pub async fn refresh_details(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminRefreshDetailsRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let media_type = request
        .media_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let provider = request
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut fields = BTreeMap::new();
    if let Some(media_type) = media_type
        && !crate::routes::tracking::manual_media_types().contains(&media_type)
    {
        fields.insert(
            "media_type".to_string(),
            "Unknown media type key".to_string(),
        );
    }
    if !fields.is_empty() {
        return validation(fields);
    }
    let limit = request.limit.unwrap_or(50).clamp(1, 500);

    match crate::services::jobs::start_refresh_details(&state, media_type, provider, limit).await {
        Ok(started) => accepted(started),
        Err(crate::services::jobs::StartJobError::AlreadyRunning) => {
            already_running("A refresh-details job is already running")
        }
        Err(crate::services::jobs::StartJobError::Database(e)) => {
            error::internal("api admin: start refresh-details", e)
        }
    }
}

/// `POST /api/v1/admin/enrich-chapters`: start the background chapter
/// enrichment for all chapter-capable titles or one `provider`/`external_id`.
pub async fn enrich_chapters(
    user: CurrentUser,
    State(state): State<AppState>,
    payload: Result<Json<AdminEnrichChaptersRequest>, JsonRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return forbidden();
    }
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };
    let provider = request
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let external_id = request
        .external_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut fields = BTreeMap::new();
    match (provider, external_id) {
        (Some(_), None) => {
            fields.insert(
                "external_id".to_string(),
                "Required together with provider".to_string(),
            );
        }
        (None, Some(_)) => {
            fields.insert(
                "provider".to_string(),
                "Required together with external_id".to_string(),
            );
        }
        _ => {}
    }
    if !fields.is_empty() {
        return validation(fields);
    }

    match crate::services::jobs::start_enrich_chapters(&state, provider, external_id).await {
        Ok(started) => accepted(started),
        Err(crate::services::jobs::StartJobError::AlreadyRunning) => {
            already_running("An enrich-chapters job is already running")
        }
        Err(crate::services::jobs::StartJobError::Database(e)) => {
            error::internal("api admin: start enrich-chapters", e)
        }
    }
}

fn accepted(started: crate::services::jobs::StartedJob) -> Response {
    (
        StatusCode::ACCEPTED,
        Json(JobAcceptedResponse {
            job_id: started.job_id,
            total: started.total,
        }),
    )
        .into_response()
}

fn already_running(message: &str) -> Response {
    error::response(
        StatusCode::CONFLICT,
        ApiError::new(codes::CONFLICT, message),
    )
}

fn item_dto(item: &crate::routes::admin::AdminChapterItem) -> AdminItemDto {
    AdminItemDto {
        provider: item.provider.clone(),
        external_id: item.external_id.clone(),
        title: item.title.clone(),
        media_type: item.media_type.clone(),
        chapters: item.chapters,
        chapters_manual: item.chapters_manual,
        source_label: item.source_label.clone(),
        bindings: item
            .bindings
            .iter()
            .map(|binding| AdminBindingDto {
                source: binding.source.clone(),
                source_id: binding.source_id.clone(),
            })
            .collect(),
    }
}

fn validate_key(fields: &mut BTreeMap<String, String>, provider: &str, external_id: &str) {
    if provider.is_empty() {
        fields.insert("provider".to_string(), "Required".to_string());
    }
    if external_id.is_empty() {
        fields.insert("external_id".to_string(), "Required".to_string());
    }
}

/// Cheap existence check for the count-only actions.
async fn ensure_item(state: &AppState, provider: &str, external_id: &str) -> Option<Response> {
    match ensure_item_loaded(state, provider, external_id).await {
        Ok(Some(_)) => None,
        Ok(None) => Some(not_found("Media not found")),
        Err(e) => Some(error::internal("api admin: load item", e)),
    }
}

async fn ensure_item_loaded(
    state: &AppState,
    provider: &str,
    external_id: &str,
) -> Result<Option<crate::models::media_item::MediaItem>, anyhow::Error> {
    state.tracking.find_media_item(provider, external_id).await
}

fn forbidden() -> Response {
    error::response(
        StatusCode::FORBIDDEN,
        ApiError::new(codes::FORBIDDEN, "Admin role required"),
    )
}

fn not_found(message: &str) -> Response {
    error::response(
        StatusCode::NOT_FOUND,
        ApiError::new(codes::NOT_FOUND, message),
    )
}

fn field_error(field: &str, message: &str) -> Response {
    let mut fields = BTreeMap::new();
    fields.insert(field.to_string(), message.to_string());
    validation(fields)
}

fn validation(fields: BTreeMap<String, String>) -> Response {
    error::response(
        StatusCode::UNPROCESSABLE_ENTITY,
        ApiError::with_fields(codes::VALIDATION, "Invalid fields", fields),
    )
}
