pub mod api;
pub mod app_state;
pub mod config;
pub mod metrics;
pub mod middleware;
pub mod models;
pub mod routes;
pub mod services;
pub mod utils;

use std::time::Duration;

use axum::Router;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{get, post};
use tower_http::services::ServeDir;

use crate::app_state::AppState;
use crate::middleware::auth_middleware;
use crate::middleware::rate_limit::{RateLimiter, rate_limit_middleware};
use crate::middleware::security_headers::security_headers_middleware;
use crate::routes::{
    admin, auth, calendar, health_check, home, media, search, settings, source_image, stats,
    tmdb_episodes, tmdb_image, tracking,
};

/// In-memory per-IP limiters the router needs.
///
/// They are per process, so the effective budget is `value * replicas`: the
/// numbers are read from the environment in `main.rs` rather than baked in
/// here.
pub struct RouterLimiters {
    /// Brute-force budget for login. The HTML and the JSON login share one
    /// instance, so switching surfaces cannot dodge the limit.
    pub auth: RateLimiter,
    /// More generous budget for routes that fan out to external providers.
    pub search: RateLimiter,
}

impl RouterLimiters {
    pub fn new(auth_per_min: u32, search_per_min: u32) -> Self {
        Self {
            auth: RateLimiter::new(auth_per_min, Duration::from_secs(60)),
            search: RateLimiter::new(search_per_min, Duration::from_secs(60)),
        }
    }
}

/// Assemble the whole application router.
///
/// `main.rs` only builds dependencies and listens. Tests call this same
/// function, so the middleware order they exercise is the one production runs:
/// security headers → metrics → timeout → routes, with the auth middleware on
/// the protected trees and `/metrics` outside of all of it.
pub fn build_router(state: AppState, limiters: RouterLimiters) -> Router {
    let RouterLimiters {
        auth: auth_limiter,
        search: search_limiter,
    } = limiters;

    let auth_post_routes = Router::new()
        .route("/login", post(auth::post_login))
        .route("/register", post(auth::post_register))
        .route("/forgot-password", post(auth::post_forgot_password))
        .route("/reset-password", post(auth::post_reset_password))
        .route_layer(from_fn_with_state(
            auth_limiter.clone(),
            rate_limit_middleware,
        ));

    // Expensive fan-out routes share the search limiter; everything else keeps
    // the plain auth-protected path.
    let search_routes = Router::new()
        .route("/search", get(search::get_search))
        .route(
            "/api/media/{provider}/{external_id}",
            get(media::get_media_drawer_content),
        )
        .route(
            "/api/manga/{provider}/{external_id}/chapters",
            get(media::get_chapters),
        )
        .route_layer(from_fn_with_state(
            search_limiter.clone(),
            rate_limit_middleware,
        ));

    // Public routes
    let public_routes = Router::new()
        .route("/tmdb-image/{*path}", get(tmdb_image::get_tmdb_image))
        .route(
            "/src-image/{host}/{*path}",
            get(source_image::get_source_image),
        )
        .route("/login", get(auth::get_login))
        .route("/register", get(auth::get_register))
        .route("/forgot-password", get(auth::get_forgot_password))
        .route("/reset-password", get(auth::get_reset_password))
        .merge(auth_post_routes);

    // Protected routes
    let protected_routes = Router::new()
        .route("/", get(home::get_home))
        .route("/logout", axum::routing::post(home::post_logout))
        .merge(search_routes)
        .route(
            "/media/{provider}/{external_id}",
            get(media::get_media_detail),
        )
        .route(
            "/api/anime/{provider}/{external_id}/episodes",
            get(media::get_episodes),
        )
        .route(
            "/api/anime/{provider}/{external_id}/episodes/{n}/watched",
            axum::routing::post(media::set_episode_watched),
        )
        .route(
            "/api/manga/{provider}/{external_id}/chapters/{n}/read",
            axum::routing::post(media::set_chapter_read),
        )
        .route(
            "/api/games/{provider}/{external_id}/additions",
            get(media::get_game_additions),
        )
        .route(
            "/api/tmdb/{external_id}/seasons",
            get(tmdb_episodes::get_tmdb_seasons),
        )
        .route(
            "/api/tmdb/{external_id}/seasons/{season_number}/watched",
            axum::routing::post(tmdb_episodes::post_tmdb_season_watched),
        )
        .route(
            "/api/tmdb/{external_id}/seasons/{season_number}/episodes",
            get(tmdb_episodes::get_tmdb_episodes),
        )
        .route(
            "/api/tmdb/{external_id}/seasons/{season_number}/episodes/{episode_number}/watched",
            axum::routing::post(tmdb_episodes::set_tmdb_episode_watched),
        )
        .route(
            "/tracking",
            get(tracking::get_tracking_list).post(tracking::post_add_to_tracking),
        )
        .route(
            "/tracking/manual",
            get(tracking::get_manual_form).post(tracking::post_manual_add),
        )
        .route(
            "/tracking/{id}",
            axum::routing::post(tracking::post_update_tracking),
        )
        .route(
            "/tracking/{id}/delete",
            axum::routing::post(tracking::post_delete_tracking),
        )
        .route("/tracking/partial", get(tracking::htmx_tracking_partial))
        .route(
            "/tracking/{id}/htmx",
            axum::routing::post(tracking::htmx_update_tracking),
        )
        .route(
            "/tracking/{id}/progress-row",
            get(tracking::get_progress_row),
        )
        .route(
            "/tracking/{id}/htmx/delete",
            axum::routing::post(tracking::htmx_delete_tracking),
        )
        .route("/calendar", get(calendar::get_calendar))
        .route("/stats", get(stats::get_stats))
        .route("/settings", get(settings::get_settings))
        .route(
            "/settings/profile",
            axum::routing::post(settings::post_profile),
        )
        .route(
            "/settings/password",
            axum::routing::post(settings::post_password),
        )
        .route(
            "/settings/delete-account",
            axum::routing::post(settings::post_delete_account),
        )
        .route(
            "/settings/profile/htmx",
            axum::routing::post(settings::htmx_update_profile),
        )
        .route(
            "/settings/password/htmx",
            axum::routing::post(settings::htmx_update_password),
        )
        .route(
            "/settings/telegram/htmx",
            axum::routing::post(settings::htmx_save_telegram_chat_id),
        )
        .route(
            "/settings/telegram/test",
            axum::routing::post(settings::htmx_test_telegram),
        )
        .route("/admin", get(admin::get_admin_panel))
        .route(
            "/admin/refresh-details",
            axum::routing::post(admin::post_refresh_details),
        )
        .route(
            "/admin/enrich-chapters",
            axum::routing::post(admin::post_enrich_chapters),
        )
        .route(
            "/admin/chapters/manual",
            axum::routing::post(admin::post_chapter_manual),
        )
        .route(
            "/admin/chapters/reset",
            axum::routing::post(admin::post_chapter_reset),
        )
        .route(
            "/admin/chapters/bind",
            axum::routing::post(admin::post_chapter_bind),
        )
        .route(
            "/admin/chapters/unbind",
            axum::routing::post(admin::post_chapter_unbind),
        )
        .route(
            "/admin/chapters/refresh",
            axum::routing::post(admin::post_chapter_refresh),
        )
        .layer(from_fn_with_state(state.clone(), auth_middleware));

    // `/api/v1` is its own nested surface: JSON login shares the auth limiter,
    // the protected tree rejects with 401 JSON instead of a redirect to
    // `/login`, and the 404 also speaks JSON. Nesting keeps that fallback from
    // leaking onto the HTML routes.
    let api_public_routes = Router::new()
        .route("/auth/login", post(api::auth::login))
        .route("/auth/register", post(api::auth::register))
        .route("/auth/forgot-password", post(api::auth::forgot_password))
        .route(
            "/auth/reset-password",
            get(api::auth::validate_reset_token).post(api::auth::reset_password),
        )
        .route_layer(from_fn_with_state(
            auth_limiter,
            api::rate_limit::api_rate_limit_middleware,
        ));

    let api_protected_routes = Router::new()
        .route("/bootstrap", get(api::bootstrap::bootstrap))
        .route("/auth/logout", post(api::auth::logout))
        .route("/me", get(api::account::me))
        .route("/calendar", get(api::calendar::calendar))
        .route("/admin/items", get(api::admin::items))
        .route("/admin/chapters/manual", post(api::admin::manual_chapters))
        .route("/admin/chapters/reset", post(api::admin::reset_chapters))
        .route("/admin/chapters/bind", post(api::admin::bind))
        .route("/admin/chapters/unbind", post(api::admin::unbind))
        .route(
            "/admin/chapters/refresh",
            post(api::admin::refresh_chapters),
        )
        .route("/admin/refresh-details", post(api::admin::refresh_details))
        .route("/admin/enrich-chapters", post(api::admin::enrich_chapters))
        .route("/jobs/{id}", get(api::jobs::get_job))
        .route("/stats", get(api::stats::stats))
        .route(
            "/settings",
            get(api::settings::get).patch(api::settings::patch),
        )
        .route("/settings/password", post(api::settings::change_password))
        .route("/settings/telegram", post(api::settings::set_telegram))
        .route(
            "/settings/telegram/test",
            post(api::settings::test_telegram),
        )
        .route("/account", axum::routing::delete(api::account::delete))
        .route("/tracking/manual", post(api::tracking::create_manual))
        .route(
            "/media/{provider}/{external_id}/additions",
            get(api::additions::list),
        )
        .route(
            "/media/{provider}/{external_id}/seasons",
            get(api::seasons::list),
        )
        .route(
            "/media/{provider}/{external_id}/seasons/{season}/episodes",
            get(api::seasons::episodes),
        )
        .route(
            "/media/{provider}/{external_id}/seasons/{season}/watched",
            post(api::seasons::set_season_watched),
        )
        .route(
            "/media/{provider}/{external_id}/seasons/{season}/episodes/{episode}/watched",
            post(api::seasons::set_episode_watched),
        )
        .route(
            "/tracking",
            get(api::tracking::list).post(api::tracking::create),
        )
        .route(
            "/tracking/{id}",
            axum::routing::patch(api::tracking::patch).delete(api::tracking::delete),
        )
        .route(
            "/media/{provider}/{external_id}",
            get(api::media_card::media_card),
        )
        .route(
            "/media/{provider}/{external_id}/episodes",
            get(api::episodes::list),
        )
        .route(
            "/media/{provider}/{external_id}/episodes/{number}/watched",
            post(api::episodes::set_watched),
        )
        .route(
            "/media/{provider}/{external_id}/chapters",
            get(api::chapters::list),
        )
        .route(
            "/media/{provider}/{external_id}/chapters/{number}/read",
            post(api::chapters::set_read),
        )
        .route_layer(from_fn_with_state(state.clone(), api::api_auth_middleware));

    // Search fans out to providers, so it shares the search limiter with the
    // HTML page (an API client cannot dodge the budget by switching surfaces).
    let api_search_routes = Router::new()
        .route("/search", get(api::search::search))
        .route_layer(from_fn_with_state(state.clone(), api::api_auth_middleware))
        .route_layer(from_fn_with_state(
            search_limiter,
            api::rate_limit::api_rate_limit_middleware,
        ));

    let api_routes = api_public_routes
        .merge(api_search_routes)
        .merge(api_protected_routes)
        .fallback(api::not_found);

    // Metrics endpoint (without metrics middleware — recursive counting otherwise)
    let metrics_route = Router::new()
        .route("/metrics", get(metrics::metrics_handler))
        .with_state(state.metrics_handle.clone());

    let app = Router::new()
        .route("/health", get(health_check))
        .merge(public_routes)
        .merge(protected_routes)
        .nest("/api/v1", api_routes)
        .nest_service("/static", ServeDir::new("static"))
        // Last-resort bound on any handler (below Cloudflare's 100 s): a stuck
        // upstream chain must not pin a worker past the client's patience.
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(90),
        ))
        .layer(from_fn(metrics::metrics_middleware))
        .layer(from_fn(security_headers_middleware))
        .with_state(state);

    // Combine: /metrics is not wrapped by the middleware layer
    Router::new().merge(metrics_route).merge(app)
}
