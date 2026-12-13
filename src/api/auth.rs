//! `POST /api/v1/auth/login` and `POST /api/v1/auth/logout`.
//!
//! Both reuse [`crate::services::auth::AuthService`]; the only differences from
//! the HTML handlers are the response shape and the status codes.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderMap, StatusCode, header::USER_AGENT};
use axum::response::{IntoResponse, Response};
use mediatracker_api_types::{ApiError, LoginRequest, UserResponse, codes};

use super::dto;
use super::error;
use crate::app_state::AppState;
use crate::middleware::CurrentUser;

/// Session lifetime, matching the cookie the HTML login sets (30 days).
const SESSION_MAX_AGE_SECS: &str = "2592000";

/// The exact `session_id` cookie the HTML login writes. The API must be
/// interchangeable with the pages: a cookie issued here has to authenticate
/// `/tracking` and one issued by `/login` has to authenticate `/api/v1`.
fn session_cookie(token: &str) -> String {
    format!(
        "session_id={token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={SESSION_MAX_AGE_SECS}"
    )
}

/// Clearing cookie for logout: same attributes, expired.
const CLEAR_SESSION_COOKIE: &str = "session_id=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0";

/// `POST /api/v1/auth/login` → `200 {"user":{...}}` + `Set-Cookie`.
///
/// `401` never says whether the username or the password was wrong; `422`
/// names the missing/empty fields.
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<LoginRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload {
        Ok(payload) => payload,
        Err(rejection) => return error::json_rejection(rejection),
    };

    // Blank credentials are a field error, not a login attempt: reject before
    // spending an Argon2 verification on them.
    let mut fields = BTreeMap::new();
    if payload.username.trim().is_empty() {
        fields.insert("username".to_string(), "Required".to_string());
    }
    if payload.password.is_empty() {
        fields.insert("password".to_string(), "Required".to_string());
    }
    if !fields.is_empty() {
        return error::response(
            StatusCode::UNPROCESSABLE_ENTITY,
            ApiError::with_fields(
                codes::VALIDATION_FAILED,
                "Username and password are required",
                fields,
            ),
        );
    }

    // Real client IP behind Cloudflare/Traefik, exactly as the HTML login
    // resolves it, so both share one brute-force budget per address.
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|value| value.to_str().ok());
    let ip = crate::utils::client_ip(&headers, None);

    let token = match state
        .auth
        .login(
            &payload.username,
            &payload.password,
            user_agent,
            ip.as_deref(),
        )
        .await
    {
        Ok(token) => token,
        Err(e) => {
            // Routine failure: the service also returns this for an unknown
            // user, which is what keeps the response non-enumerable.
            tracing::debug!(error = %e, "api login rejected");
            return error::response(
                StatusCode::UNAUTHORIZED,
                ApiError::new(codes::INVALID_CREDENTIALS, "Invalid credentials"),
            );
        }
    };

    // The service hands back the token only, so read the session it just
    // created and return the user from the same source of truth.
    let user = match state.auth.get_session(&token).await {
        Ok(session) => match state.auth.get_user_by_id(session.user_id).await {
            Ok(user) => user,
            Err(e) => return error::internal("api login: load user", e),
        },
        Err(e) => return error::internal("api login: read new session", e),
    };

    let mut response = Json(UserResponse {
        user: dto::user_dto(&user),
    })
    .into_response();
    crate::utils::set_set_cookie(&mut response, &session_cookie(&token));
    response
}

/// `POST /api/v1/auth/logout` → `204` + cleared cookie.
///
/// Deletes the session server-side before clearing the cookie, so a captured
/// cookie cannot be replayed after logout.
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    _user: CurrentUser,
) -> Response {
    if let Some(token) = crate::utils::session_cookie(&headers)
        && let Err(e) = state.auth.logout(&token).await
    {
        tracing::warn!(error = %e, "api logout: failed to delete session");
    }

    let mut response = StatusCode::NO_CONTENT.into_response();
    crate::utils::set_set_cookie(&mut response, CLEAR_SESSION_COOKIE);
    response
}
