//! `GET /api/v1/search`: type-scoped catalog search, the same pipeline the
//! HTML search page uses (catalog cache first, then live providers).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mediatracker_api_types::{ApiError, SearchResponse, codes};
use serde::Deserialize;

use super::dto;
use super::error;
use crate::app_state::AppState;
use crate::middleware::CurrentUser;
use crate::routes::search::{ITEMS_PER_PAGE, load_results, mark_tracked};

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    #[serde(rename = "type")]
    pub media_type: Option<String>,
    pub page: Option<u32>,
}

/// `GET /api/v1/search?q=&type=&page=`.
///
/// Search is type-scoped and has no default type: `q` and `type` are both
/// required (`422` otherwise), unlike the HTML page which silently treats a
/// missing type as "nothing selected". Page size is the page constant (24);
/// `page` is clamped into `1..=total_pages`.
pub async fn search(
    user: CurrentUser,
    State(state): State<AppState>,
    params: Result<Query<SearchQuery>, QueryRejection>,
) -> Response {
    let Query(params) = match params {
        Ok(params) => params,
        Err(rejection) => {
            return error::response(
                rejection.status(),
                ApiError::new(codes::INVALID_QUERY, rejection.body_text()),
            );
        }
    };

    let raw_query = params.q.unwrap_or_default();
    let query = raw_query.trim();

    let media_types = crate::routes::tracking::manual_media_types();
    let media_type = params
        .media_type
        .as_deref()
        .map(str::trim)
        .unwrap_or_default();

    let mut fields = BTreeMap::new();
    if query.is_empty() {
        fields.insert("q".to_string(), "Required".to_string());
    }
    if !media_types.contains(&media_type) {
        fields.insert(
            "type".to_string(),
            "Required; one of the 14 media type keys".to_string(),
        );
    }
    if !fields.is_empty() {
        return error::response(
            StatusCode::UNPROCESSABLE_ENTITY,
            ApiError::with_fields(codes::VALIDATION, "Invalid search parameters", fields),
        );
    }

    let mut all = load_results(&state, media_type, query).await;
    mark_tracked(&state, user.id, &mut all).await;

    let total_pages = if all.is_empty() {
        1
    } else {
        all.len().div_ceil(ITEMS_PER_PAGE) as u32
    };
    let page = params.page.unwrap_or(1).clamp(1, total_pages);
    let items = all
        .chunks(ITEMS_PER_PAGE)
        .nth((page - 1) as usize)
        .unwrap_or_default()
        .iter()
        .map(dto::search_result_dto)
        .collect();

    Json(SearchResponse {
        items,
        page,
        total_pages,
    })
    .into_response()
}
