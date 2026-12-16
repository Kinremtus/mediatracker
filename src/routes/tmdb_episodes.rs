//! TMDB season rows shared with `/api/v1/media/tmdb/{id}/seasons`.

use uuid::Uuid;

use crate::app_state::AppState;

#[derive(Debug, Clone)]
pub struct TmdbSeasonRowData {
    pub season_number: i32,
    pub name: String,
    pub episode_count: i32,
    pub watched_count: i32,
    pub all_watched: bool,
}

pub(crate) fn season_name(season_number: i32) -> String {
    if season_number == 0 {
        "Спецматериалы".to_string()
    } else {
        format!("Сезон {}", season_number)
    }
}

pub(crate) async fn build_season_rows_from_tmdb(
    state: &AppState,
    external_id: &str,
    user_id: Uuid,
) -> Vec<TmdbSeasonRowData> {
    let seasons = match state.tmdb.fetch_seasons(external_id).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(external_id, error = %e, "failed to fetch TMDB seasons");
            return vec![];
        }
    };

    let watched_counts: std::collections::HashMap<i32, i32> =
        crate::services::tmdb_episodes::get_season_watched_counts(&state.db, external_id, user_id)
            .await
            .map(|v| v.into_iter().collect())
            .unwrap_or_else(|e| {
                tracing::error!(error = %e, "tmdb: failed to load season watched counts");
                std::collections::HashMap::new()
            });

    let mut rows: Vec<TmdbSeasonRowData> = seasons
        .into_iter()
        .filter(|s| s.episode_count > 0)
        .map(|s| {
            let watched_count = watched_counts.get(&s.season_number).copied().unwrap_or(0);
            TmdbSeasonRowData {
                season_number: s.season_number,
                name: season_name(s.season_number),
                episode_count: s.episode_count,
                watched_count,
                all_watched: watched_count >= s.episode_count,
            }
        })
        .collect();

    // season 0 (specials) always at bottom
    rows.sort_by_key(|r| (r.season_number == 0, r.season_number));
    rows
}

pub(crate) async fn build_season_rows_from_db(
    state: &AppState,
    external_id: &str,
    user_id: Uuid,
) -> Vec<TmdbSeasonRowData> {
    let groups =
        crate::services::tmdb_episodes::get_season_group_counts(&state.db, external_id, user_id)
            .await
            .unwrap_or_else(|e| {
                tracing::error!(error = %e, "tmdb: failed to load season group counts");
                Vec::new()
            });

    let mut rows: Vec<TmdbSeasonRowData> = groups
        .into_iter()
        .filter(|(_, total, _)| *total > 0)
        .map(|(season_number, total, watched)| TmdbSeasonRowData {
            season_number,
            name: season_name(season_number),
            episode_count: total,
            watched_count: watched,
            all_watched: watched >= total,
        })
        .collect();

    rows.sort_by_key(|r| (r.season_number == 0, r.season_number));
    rows
}
