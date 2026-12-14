//! Wire types shared by the server and the contract tests of `/api/v1`.
//!
//! Nothing here touches the database, the router or any service: these are
//! plain serde structs that name the JSON shapes once instead of in every
//! handler and test. The private client lives in another repository and
//! mirrors these shapes from the HTTP contract, it does not import this crate.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Stable, machine-readable error codes.
///
/// Clients branch on these strings, so they are part of the contract: never
/// reuse a code for a different meaning, add a new one instead.
pub mod codes {
    /// No `session_id` cookie, or the session is unknown/expired.
    pub const UNAUTHORIZED: &str = "unauthorized";
    /// Wrong username or password. The message never says which one.
    pub const INVALID_CREDENTIALS: &str = "invalid_credentials";
    /// Fields failed validation; `fields` names the offending ones.
    pub const VALIDATION: &str = "validation";
    /// The body could not be parsed as the declared JSON shape.
    pub const INVALID_JSON: &str = "invalid_json";
    /// `Content-Type: application/json` was not sent.
    pub const UNSUPPORTED_MEDIA_TYPE: &str = "unsupported_media_type";
    /// Over the per-IP limit; `Retry-After` carries the wait in seconds.
    pub const RATE_LIMITED: &str = "rate_limited";
    /// No handler is mounted at this `/api/v1` path.
    pub const NOT_FOUND: &str = "not_found";
    /// Server-side failure. The detail stays in the server log.
    pub const INTERNAL: &str = "internal";
}

/// The single error envelope of `/api/v1`: `{"error":{...}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiErrorResponse {
    pub error: ApiError,
}

/// Body of the error envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    /// One of [`codes`].
    pub code: String,
    /// Human-readable text; safe to show but not meant for branching.
    pub message: String,
    /// Field name to problem description, present only for validation errors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, String>>,
}

impl ApiError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            fields: None,
        }
    }

    pub fn with_fields(
        code: impl Into<String>,
        message: impl Into<String>,
        fields: BTreeMap<String, String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            fields: Some(fields),
        }
    }
}

impl From<ApiError> for ApiErrorResponse {
    fn from(error: ApiError) -> Self {
        Self { error }
    }
}

/// The signed-in user as `/api/v1` exposes it. Never carries the password hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDto {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    /// `user`, `admin` or `moderator`.
    pub role: String,
    /// Media type preselected in the search selector; the field is absent when
    /// the user has never picked one, so a client must default it itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_search_type: Option<String>,
}

/// Sidebar counters, one per tracked status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusCountsDto {
    pub in_progress: i32,
    pub completed: i32,
    pub planned: i32,
    pub dropped: i32,
}

/// What the server can actually do, so the client can hide dead controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeaturesDto {
    /// The user may open the admin panel (`admin` or `moderator`).
    pub admin: bool,
    /// A Telegram bot token is configured, so Telegram settings can work.
    pub telegram: bool,
}

/// `GET /api/v1/bootstrap`: everything a first paint needs, in one round trip.
///
/// The two registries are plain key lists in the order the pages render them.
/// Icons and Russian labels stay server-side: the client is a canvas UI with
/// its own presentation, and a key is the stable part of the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapResponse {
    pub user: UserDto,
    pub counts: StatusCountsDto,
    /// Every media type key, in registry order (`anime` first).
    pub media_types: Vec<String>,
    /// Every tracking status key, in registry order (`in_progress` first).
    pub statuses: Vec<String>,
    pub features: FeaturesDto,
}

/// `POST /api/v1/auth/login` body.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// `POST /api/v1/auth/login` and `GET /api/v1/me` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserResponse {
    pub user: UserDto,
}
