//! `GET /api/v1/me`: who the current `session_id` belongs to.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use mediatracker_api_types::UserResponse;

use super::dto;
use super::error;
use crate::app_state::AppState;
use crate::middleware::CurrentUser;

pub async fn me(user: CurrentUser, State(state): State<AppState>) -> Response {
    // `CurrentUser` carries identity but not the email, so read the row the
    // session points at instead of widening the HTML-facing struct.
    match state.auth.get_user_by_id(user.id).await {
        Ok(user_row) => Json(UserResponse {
            user: dto::user_dto(&user_row),
        })
        .into_response(),
        Err(e) => error::internal("api me: load user", e),
    }
}
