//! Admin role check and chapter-panel search shared with `/api/v1/admin`.

use sqlx::PgPool;

use crate::middleware::CurrentUser;
use crate::models::media_item::chapter_source_label;

pub(crate) fn require_admin(user: &CurrentUser) -> bool {
    user.role == "admin" || user.role == "moderator"
}

#[derive(Debug, Clone)]
pub struct AdminChapterItem {
    pub provider: String,
    pub external_id: String,
    pub title: String,
    pub media_type: String,
    pub chapters: Option<i32>,
    pub chapters_manual: bool,
    pub source_label: Option<String>,
    pub bindings: Vec<crate::services::source_ids::SourceId>,
}

/// Chapter-capable titles matching `q` (up to 20, newest first) with their
/// manual-count flag and source bindings.
#[allow(clippy::type_complexity)]
pub(crate) async fn search_chapter_items(db: &PgPool, q: Option<&str>) -> Vec<AdminChapterItem> {
    let Some(q) = q else {
        return Vec::new();
    };
    let pattern = format!("%{}%", q);
    let rows: Vec<(String, String, String, String, Option<i32>, bool, Option<String>)> =
        match sqlx::query_as(
            r#"
            SELECT provider, external_id, title, media_type, chapters, chapters_manual, chapters_source
            FROM media_items
            WHERE media_type IN ('manga','manhwa','manhua','novel','other-comics','comic')
              AND (
                title ILIKE $1
                OR title_russian ILIKE $1
                OR title_english ILIKE $1
                OR title_native ILIKE $1
                OR EXISTS (
                  SELECT 1 FROM unnest(associated_titles) AS t(alt)
                  WHERE alt ILIKE $1
                )
              )
            ORDER BY updated_at DESC
            LIMIT 20
            "#,
        )
        .bind(&pattern)
        .fetch_all(db)
        .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(error = %e, "admin chapter search failed");
                return Vec::new();
            }
        };

    let mut items = Vec::with_capacity(rows.len());
    for (provider, external_id, title, media_type, chapters, chapters_manual, source) in rows {
        let bindings = crate::services::source_ids::list_source_ids(db, &provider, &external_id)
            .await
            .unwrap_or_default();
        items.push(AdminChapterItem {
            provider,
            external_id,
            title,
            media_type,
            chapters,
            chapters_manual,
            source_label: chapter_source_label(source.as_deref()).map(str::to_string),
            bindings,
        });
    }
    items
}
