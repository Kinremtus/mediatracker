//! HTTP helpers that remain part of the server surface: health check, image
//! proxies and the pure helpers `/api/v1` handlers reuse.

/// Liveness/readiness endpoint. `src/main.rs` wires this exact function at
/// `/health`, so tests exercise the same handler the server serves.
pub async fn health_check() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({"status": "ok"}))
}

pub mod admin;
pub mod home;
pub mod media;
pub mod progress;
pub mod search;
pub mod source_image;
pub mod tmdb_episodes;
pub mod tmdb_image;
pub mod tracking;
