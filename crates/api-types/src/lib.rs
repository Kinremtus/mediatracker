//! Wire types shared by the server and the contract tests of `/api/v1`.
//!
//! Nothing here touches the database, the router or any service: these are
//! plain serde structs that name the JSON shapes once instead of in every
//! handler and test. The private client lives in another repository and
//! mirrors these shapes from the HTTP contract, it does not import this crate.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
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
    /// The query string does not match the endpoint's parameters.
    pub const INVALID_QUERY: &str = "invalid_query";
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
    pub paused: i32,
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

/// One tracked entry, as the list returns it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackingEntryDto {
    pub id: Uuid,
    pub status: String,
    pub rating: Option<f64>,
    pub progress: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The media a tracking card is drawn from: enough to paint poster, title,
/// score and progress without a second request. Heavy fields (description,
/// people, tags) belong to the media card endpoint, not the grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaSlimDto {
    pub provider: String,
    pub external_id: String,
    pub media_type: String,
    pub title: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub title_russian: Option<String>,
    pub poster_url: Option<String>,
    /// Release status from the provider (`ongoing`, `released`, ...).
    pub media_status: Option<String>,
    pub score: Option<f64>,
    pub format_type: Option<String>,
    pub year: Option<i16>,
    pub episodes: Option<i32>,
    pub chapters: Option<i32>,
    pub volumes: Option<i32>,
    pub pages: Option<i32>,
    pub runtime_minutes: Option<i32>,
    pub playtime_hours: Option<i32>,
    pub genres: Vec<String>,
}

/// Main progress row: what the card draws and whether `+`/`−` apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressDto {
    pub value: i32,
    /// `None` when the media type has no known total.
    pub total: Option<i32>,
    /// Localised unit: `эп.`, `гл.`, `стр.`, `ч.`, `мин.`, `ед.`.
    pub unit: String,
    /// `false` for media types without step-by-step progress (movies).
    pub has_progress: bool,
    pub can_increment: bool,
    pub can_decrement: bool,
}

/// Bonus-chapter counter. Only endpoints that can afford the chapter walk fill
/// it; a `None` next to the progress means "not computed here", not "zero".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusProgressDto {
    pub read: i32,
    pub total: i32,
    pub can_increment: bool,
    pub can_decrement: bool,
}

/// One item of `GET /api/v1/tracking` and the body of `PATCH` responses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackingItemDto {
    pub entry: TrackingEntryDto,
    pub media: MediaSlimDto,
    pub progress: ProgressDto,
    /// `Some` on `PATCH` (one entry, chapter walk is affordable); `None` in the
    /// list, where walking every entry's chapters would be an N+1.
    pub bonus: Option<BonusProgressDto>,
}

/// `GET /api/v1/tracking` body. No pagination in this slice; the list is
/// ordered by `updated_at` descending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackingListResponse {
    pub items: Vec<TrackingItemDto>,
}

/// `PATCH /api/v1/tracking/{id}` body.
///
/// `progress` and `increment` are mutually exclusive; `bonus_increment` is
/// exclusive with both. `status` and `rating` combine with either.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackingPatch {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub rating: Option<f64>,
    #[serde(default)]
    pub progress: Option<i32>,
    #[serde(default)]
    pub increment: Option<i32>,
    #[serde(default)]
    pub bonus_increment: Option<i32>,
}
