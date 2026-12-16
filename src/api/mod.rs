//! JSON `/api/v1` surface.
//!
//! Deliberately additive: the HTML routes keep their middleware, templates and
//! `/login` redirects untouched. These handlers expose the same services over
//! a JSON contract — one error envelope, `401` instead of a redirect, `422`
//! with field names, and `429` with `Retry-After`.

pub mod account;
pub mod additions;
pub mod admin;
pub mod auth;
pub mod bootstrap;
pub mod calendar;
pub mod chapters;
mod dto;
pub mod episodes;
mod error;
pub mod jobs;
pub mod media_card;
pub(crate) mod rate_limit;
pub mod search;
pub mod seasons;
pub mod settings;
pub mod stats;
pub mod tracking;

pub(crate) use error::not_found;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use crate::app_state::AppState;
use crate::middleware::CurrentUser;
use crate::models::media_item::CreateMediaItem;

/// Resolve a title from local data only: a `media_items` row (tracked or
/// merely seen) first, then the search catalog entry. `None` means the server
/// has never seen this title; callers decide between 404 and a live resolve.
pub(crate) async fn find_local_media(
    state: &AppState,
    provider: &str,
    external_id: &str,
) -> Result<Option<CreateMediaItem>, anyhow::Error> {
    if let Some(item) = state
        .tracking
        .find_media_item(provider, external_id)
        .await?
    {
        return Ok(Some(CreateMediaItem::from(item)));
    }
    Ok(crate::services::search_catalog::find_item(&state.db, provider, external_id).await?)
}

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
