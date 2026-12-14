//! Conversions from the internal models to the wire types.
//!
//! Registries (media types, statuses) are read from the same functions the
//! HTML templates use, so the client can never see a list the pages do not
//! have.

use mediatracker_api_types::{
    BonusProgressDto, MediaSlimDto, ProgressDto, TrackingEntryDto, TrackingItemDto, UserDto,
};

use crate::models::tracking_entry::TrackingEntryWithMedia;
use crate::models::user::User;
use crate::routes::progress::ProgressRow;

pub(crate) fn user_dto(user: &User) -> UserDto {
    UserDto {
        id: user.id,
        username: user.username.clone(),
        email: user.email.clone(),
        role: user.role.clone(),
        default_search_type: user.default_search_type.clone(),
    }
}

/// Media type keys in the order the pages render them.
pub(crate) fn media_type_keys() -> Vec<String> {
    crate::routes::tracking::manual_media_types()
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// Tracking status keys in the order the pages render them.
pub(crate) fn status_keys() -> Vec<String> {
    crate::routes::tracking::all_status_keys()
        .iter()
        .map(|key| (*key).to_string())
        .collect()
}

/// The role test `/admin` applies, exposed so the client can hide the entry.
pub(crate) fn is_admin(role: &str) -> bool {
    role == "admin" || role == "moderator"
}

/// One tracked entry as the list and `PATCH` return it.
///
/// `bonus` is `Some` only when the caller could afford the chapter walk: one
/// entry on `PATCH`, never the list (walking every item's chapters would be an
/// N+1 over `series_chapters`).
pub(crate) fn tracking_item(
    entry_with_media: &TrackingEntryWithMedia,
    bonus: Option<(i32, i32)>,
) -> TrackingItemDto {
    let row = match bonus {
        Some((read, total)) => ProgressRow::from_entry(entry_with_media).with_bonus(read, total),
        None => ProgressRow::from_entry(entry_with_media),
    };

    TrackingItemDto {
        entry: TrackingEntryDto {
            id: entry_with_media.entry.id,
            status: entry_with_media.entry.status.clone(),
            rating: entry_with_media.entry.rating,
            progress: entry_with_media.entry.progress,
            created_at: entry_with_media.entry.created_at,
            updated_at: entry_with_media.entry.updated_at,
        },
        media: media_slim(entry_with_media),
        progress: ProgressDto {
            value: row.progress_display,
            total: entry_with_media.media.total_count(),
            unit: row.progress_unit.clone(),
            has_progress: row.has_progress,
            can_increment: row.can_increment,
            can_decrement: row.can_decrement,
        },
        bonus: bonus.map(|_| BonusProgressDto {
            read: row.bonus_read,
            total: row.bonus_total,
            can_increment: row.can_increment_bonus,
            can_decrement: row.can_decrement_bonus,
        }),
    }
}

fn media_slim(entry_with_media: &TrackingEntryWithMedia) -> MediaSlimDto {
    let media = &entry_with_media.media;
    MediaSlimDto {
        provider: media.provider.clone(),
        external_id: media.external_id.clone(),
        media_type: media.media_type.clone(),
        title: media.title.clone(),
        title_english: media.title_english.clone(),
        title_native: media.title_native.clone(),
        title_russian: media.title_russian.clone(),
        poster_url: media.poster_url.clone(),
        media_status: media.status.clone(),
        score: media.score,
        format_type: media.format_type.clone(),
        year: media.year,
        episodes: media.episodes,
        chapters: media.chapters,
        volumes: media.volumes,
        pages: media.pages,
        runtime_minutes: media.runtime_minutes,
        playtime_hours: media.playtime_hours,
        genres: media.genres.clone(),
    }
}
