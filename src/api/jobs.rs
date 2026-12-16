//! `GET /api/v1/jobs/{id}`: poll an admin background job started through
//! `POST /api/v1/admin/refresh-details` or `.../enrich-chapters`.

use axum::Json;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mediatracker_api_types::{ApiError, JobProgressDto, JobResponse, codes};
use uuid::Uuid;

use super::error;
use crate::app_state::AppState;
use crate::middleware::CurrentUser;
use crate::services::jobs::AdminJobRecord;

fn job_response(record: AdminJobRecord) -> JobResponse {
    let result = record.result.and_then(|value| match serde_json::from_value(value) {
        Ok(result) => Some(result),
        Err(e) => {
            tracing::warn!(job_id = %record.id, error = %e, "api jobs: unreadable result payload");
            None
        }
    });
    JobResponse {
        id: record.id,
        kind: record.kind,
        state: record.state,
        progress: JobProgressDto {
            processed: record.processed,
            total: record.total,
        },
        result,
        error: record.error,
    }
}

/// `GET /api/v1/jobs/{id}`: state, progress and result of one admin job.
pub async fn get_job(
    user: CurrentUser,
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    if !crate::routes::admin::require_admin(&user) {
        return error::response(
            StatusCode::FORBIDDEN,
            ApiError::new(codes::FORBIDDEN, "Admin role required"),
        );
    }
    let Path(raw_id) = match path {
        Ok(path) => path,
        Err(rejection) => {
            return error::response(
                rejection.status(),
                ApiError::new(codes::INVALID_PATH, rejection.body_text()),
            );
        }
    };
    let job_id = match Uuid::parse_str(&raw_id) {
        Ok(id) => id,
        Err(_) => {
            return error::response(
                StatusCode::BAD_REQUEST,
                ApiError::new(codes::INVALID_PATH, "Invalid job id"),
            );
        }
    };

    match state.jobs.get(job_id).await {
        Ok(Some(record)) => Json(job_response(record)).into_response(),
        Ok(None) => error::response(
            StatusCode::NOT_FOUND,
            ApiError::new(codes::NOT_FOUND, "Job not found"),
        ),
        Err(e) => error::internal("api jobs: get job", e),
    }
}
