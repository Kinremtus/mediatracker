//! Conversions from the internal models to the wire types.
//!
//! Registries (media types, statuses) are read from the same functions the
//! HTML templates use, so the client can never see a list the pages do not
//! have.

use mediatracker_api_types::UserDto;

use crate::models::user::User;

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
