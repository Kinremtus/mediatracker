//! JSON `/api/v1` surface.
//!
//! Deliberately additive: the HTML routes keep their middleware, templates and
//! `/login` redirects untouched. These handlers expose the same services over
//! a JSON contract — one error envelope, `401` instead of a redirect, `422`
//! with field names, and `429` with `Retry-After`.

pub mod account;
pub mod auth;
pub mod bootstrap;
mod dto;
mod error;
pub mod media_card;
pub(crate) mod rate_limit;
pub mod search;
pub mod tracking;

pub(crate) use error::not_found;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use crate::app_state::AppState;
use crate::middleware::CurrentUser;

/// Authenticate `/api/v1` requests with the same `session_id` cookie the HTML
/// pages use, but reject with `401` JSON instead of redirecting to `/login`.
///
/// A redirect is worse than useless for a JSON client: `fetch` follows it,
/// receives the login page with `200 OK` and treats HTML as data.
pub async fn api_auth_middleware(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(token) = crate::utils::session_cookie(req.headers()) else {
        return error::unauthorized();
    };

    let session = match state.auth.get_session(&token).await {
        Ok(session) => session,
        Err(e) => {
            // Unknown or expired tokens are the routine unauthenticated path
            // (a client polling before login), so keep it at debug level.
            tracing::debug!(error = %e, "api: session rejected");
            return error::unauthorized();
        }
    };

    let user = match state.auth.get_user_by_id(session.user_id).await {
        Ok(user) => user,
        Err(e) => {
            tracing::warn!(error = %e, "api: session user lookup failed");
            return error::unauthorized();
        }
    };

    req.extensions_mut().insert(CurrentUser {
        id: user.id,
        username: user.username,
        role: user.role,
        default_search_type: user.default_search_type,
    });
    next.run(req).await
}
