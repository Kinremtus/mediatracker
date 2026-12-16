//! Game DLC / expansions (`/additions`): DB-first cache, one synchronous
//! provider fetch (RAWG/IGDB) when the cache is empty, same as the HTML drawer.

use axum::Json;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use mediatracker_api_types::{AdditionDto, AdditionsResponse, ApiError, codes};

use super::error;
use crate::app_state::AppState;
use crate::services::additions;

fn path_rejection(rejection: PathRejection) -> Response {
    error::response(
        rejection.status(),
        ApiError::new(codes::INVALID_PATH, rejection.body_text()),
    )
}

/// `GET /api/v1/media/{provider}/{external_id}/additions`.
pub async fn list(
    State(state): State<AppState>,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Response {
    let Path((provider, external_id)) = match path {
        Ok(path) => path,
        Err(rejection) => return path_rejection(rejection),
    };

    let mut rows = match additions::get_additions(&state.db, &provider, &external_id).await {
        Ok(rows) => rows,
        Err(e) => return error::internal("api additions: load cached", e),
    };

    if rows.is_empty() {
        if let Err(e) =
            additions::fetch_and_store(&state.db, &provider, &external_id, &state.rawg, &state.igdb)
                .await
        {
            tracing::warn!(
                provider = %provider,
                external_id = %external_id,
                error = %e,
                "api additions: provider fetch failed"
            );
        }
        rows = match additions::get_additions(&state.db, &provider, &external_id).await {
            Ok(rows) => rows,
            Err(e) => return error::internal("api additions: reload after fetch", e),
        };
    }

    Json(AdditionsResponse {
        items: rows
            .into_iter()
            .map(|row| AdditionDto {
                addition_external_id: row.addition_external_id,
                name: row.name,
                kind: row.kind,
                released: row.released,
            })
            .collect(),
    })
    .into_response()
}
