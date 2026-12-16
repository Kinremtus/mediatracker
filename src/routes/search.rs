//! Search helpers shared with `/api/v1/search`: catalog first, live fallback,
//! and a batched `is_tracked` pass.

use crate::app_state::AppState;
use crate::models::media_item::CreateMediaItem;
use crate::services::{search, search_catalog};

pub(crate) const ITEMS_PER_PAGE: usize = 24;

/// The catalog first: a fresh recorded query answers from the DB; a miss runs
/// the live search (official sources, then the provider chains) and stores the
/// answer so the next search of the same query is instant. A failed lookup or
/// store only costs speed — the live answer is served regardless.
pub(crate) async fn load_results(
    state: &AppState,
    media_type: &str,
    query: &str,
) -> Vec<CreateMediaItem> {
    match search_catalog::lookup(&state.db, media_type, query).await {
        Ok(Some(items)) => return items,
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "search catalog lookup failed, going live"),
    }
    let items = search::live_search(state, media_type, query).await;
    if let Err(e) = search_catalog::store(&state.db, media_type, query, &items).await {
        tracing::warn!(error = %e, "search catalog store failed");
    }
    items
}

/// Fill `is_tracked` for every result with a single batched query instead of
/// one `find_entry_by_media` round-trip per item.
pub(crate) async fn mark_tracked(
    state: &AppState,
    user_id: uuid::Uuid,
    items: &mut [CreateMediaItem],
) {
    let pairs: Vec<(String, String)> = items
        .iter()
        .map(|i| (i.provider.clone(), i.external_id.clone()))
        .collect();
    let tracked = match state.tracking.find_tracked_media(user_id, &pairs).await {
        Ok(set) => set,
        Err(e) => {
            tracing::warn!(error = %e, "search: failed to load tracked media");
            return;
        }
    };
    for item in items {
        if tracked.contains(&(item.provider.clone(), item.external_id.clone())) {
            item.is_tracked = true;
        }
    }
}
