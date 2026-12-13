//! Conversions from the internal models to the wire types.
//!
//! Registries (media types, statuses) are read from the same functions the
//! HTML templates use, so the client can never see a list the pages do not
//! have.

use mediatracker_api_types::{MediaTypeDto, StatusDto, UserDto};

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

pub(crate) fn media_type_dtos() -> Vec<MediaTypeDto> {
    crate::routes::tracking::all_media_type_items()
        .into_iter()
        .map(|item| MediaTypeDto {
            key: item.key,
            icon: item.icon,
            label: item.label,
        })
        .collect()
}

pub(crate) fn status_dtos() -> Vec<StatusDto> {
    crate::routes::tracking::all_status_items()
        .into_iter()
        .map(|(key, label)| StatusDto {
            key: key.to_string(),
            label,
        })
        .collect()
}

/// The role test `/admin` applies, exposed so the client can hide the entry.
pub(crate) fn is_admin(role: &str) -> bool {
    role == "admin" || role == "moderator"
}
