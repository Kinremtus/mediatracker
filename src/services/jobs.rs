//! Admin background jobs (`refresh-details`, `enrich-chapters`).
//!
//! The HTML admin panel and the `/api/v1` job endpoints share these runners:
//! one single-flight guard per job kind, one Postgres-backed record per run so
//! any replica can answer `GET /api/v1/jobs/{id}` while the job is running.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::models::media_item::CreateMediaItem;
use crate::services::chapters::{
    ChapterTitleGap, enrich_from_mangadex, list_titles_needing_chapter_titles,
};
use crate::services::external::dispatch::{Provider, ProviderClients};

/// Value of `admin_jobs.kind` for the details refresh job.
pub const KIND_REFRESH_DETAILS: &str = "refresh_details";
/// Value of `admin_jobs.kind` for the chapter enrichment job.
pub const KIND_ENRICH_CHAPTERS: &str = "enrich_chapters";

/// Single-flight guard for the long-running "refresh details" admin job.
static REFRESH_DETAILS_RUNNING: AtomicBool = AtomicBool::new(false);

/// Single-flight guard for the long-running "enrich chapters" admin job.
static ENRICH_CHAPTERS_RUNNING: AtomicBool = AtomicBool::new(false);

/// Clears a single-flight flag when the background job finishes (or panics),
/// so a crashed run cannot wedge the button forever.
struct RunGuard(&'static AtomicBool);

impl RunGuard {
    fn acquire(flag: &'static AtomicBool) -> Option<Self> {
        if flag.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(Self(flag))
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Marks a job row as failed if its task is dropped before `complete_job`
/// (for example after a panic), so polling clients do not wait on a record
/// stuck in `running` forever.
struct AbortGuard {
    jobs: JobRegistry,
    job_id: Uuid,
    armed: bool,
}

impl AbortGuard {
    fn new(jobs: JobRegistry, job_id: Uuid) -> Self {
        Self {
            jobs,
            job_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for AbortGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let jobs = self.jobs.clone();
        let job_id = self.job_id;
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                if let Err(e) = jobs.fail(job_id, "Job task aborted").await {
                    tracing::error!(job_id = %job_id, error = %e, "failed to mark aborted job as failed");
                }
            });
        }
    }
}

/// One persisted admin job (`admin_jobs` table).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AdminJobRecord {
    pub id: Uuid,
    pub kind: String,
    pub state: String,
    pub total: i32,
    pub processed: i32,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

/// Postgres-backed job registry stored in [`AppState`].
#[derive(Clone)]
pub struct JobRegistry {
    pool: PgPool,
}

impl JobRegistry {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn create(&self, kind: &str, total: i32) -> Result<Uuid, sqlx::Error> {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO admin_jobs (id, kind, state, total, processed) \
             VALUES ($1, $2, 'running', $3, 0)",
        )
        .bind(id)
        .bind(kind)
        .bind(total)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn set_processed(&self, id: Uuid, processed: i32) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE admin_jobs SET processed = $2 WHERE id = $1 AND state = 'running'")
            .bind(id)
            .bind(processed)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn finish(&self, id: Uuid, result: serde_json::Value) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE admin_jobs \
             SET state = 'done', processed = total, result = $2, finished_at = NOW() \
             WHERE id = $1",
        )
        .bind(id)
        .bind(result)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn fail(&self, id: Uuid, error: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE admin_jobs \
             SET state = 'failed', error = $2, finished_at = NOW() \
             WHERE id = $1",
        )
        .bind(id)
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<AdminJobRecord>, sqlx::Error> {
        sqlx::query_as::<_, AdminJobRecord>(
            "SELECT id, kind, state, total, processed, result, error \
             FROM admin_jobs WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }
}

/// A job that was accepted and is already running in the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartedJob {
    pub job_id: Uuid,
    pub total: i32,
}

/// Why a job could not be started.
#[derive(Debug)]
pub enum StartJobError {
    /// The same job kind is already running in this process.
    AlreadyRunning,
    /// Selecting the rows or creating the job record failed.
    Database(sqlx::Error),
}

impl std::fmt::Display for StartJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning => f.write_str("job already running"),
            Self::Database(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for StartJobError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::AlreadyRunning => None,
            Self::Database(error) => Some(error),
        }
    }
}

impl From<sqlx::Error> for StartJobError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

async fn fetch_details_for_provider(
    state: &AppState,
    provider: &str,
    external_id: &str,
    media_type: &str,
) -> Result<CreateMediaItem, anyhow::Error> {
    let clients = ProviderClients::from_state(state);
    match Provider::from_name(&clients, provider) {
        Some(provider) => provider.fetch(external_id, media_type).await,
        None => Err(anyhow::anyhow!("Unknown provider: {}", provider)),
    }
}

/// Persist the final result, falling back to `failed` if the update fails.
async fn complete_job(jobs: &JobRegistry, job_id: Uuid, result: serde_json::Value) {
    if let Err(e) = jobs.finish(job_id, result).await {
        tracing::error!(job_id = %job_id, error = %e, "failed to persist admin job result");
        if let Err(e) = jobs.fail(job_id, "Failed to persist job result").await {
            tracing::error!(job_id = %job_id, error = %e, "failed to mark admin job as failed");
        }
    }
}

/// Select the media rows queued for one refresh-details run.
async fn refresh_details_selection(
    db: &PgPool,
    media_type: Option<&str>,
    provider: Option<&str>,
    limit: i64,
) -> Result<Vec<(Uuid, String, String, String)>, sqlx::Error> {
    // Static SQL with optional filters. `$1`/`$2` are NULL when the filter is
    // absent, so there is no dynamic placeholder construction that could drift
    // out of sync with the bind order.
    sqlx::query_as::<_, (Uuid, String, String, String)>(
        r#"
        SELECT id, provider, external_id, media_type
        FROM media_items
        WHERE ($1::text IS NULL OR media_type = $1)
          AND ($2::text IS NULL OR provider = $2)
          AND provider <> 'manual'
        ORDER BY created_at ASC
        LIMIT $3
        "#,
    )
    .bind(media_type)
    .bind(provider)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Start the background details refresh used by the HTML panel and
/// `POST /api/v1/admin/refresh-details`.
pub async fn start_refresh_details(
    state: &AppState,
    media_type: Option<&str>,
    provider: Option<&str>,
    limit: i64,
) -> Result<StartedJob, StartJobError> {
    let limit = limit.clamp(1, 500);
    let rows = refresh_details_selection(&state.db, media_type, provider, limit).await?;

    let total = i32::try_from(rows.len()).unwrap_or(i32::MAX);
    let guard = RunGuard::acquire(&REFRESH_DETAILS_RUNNING).ok_or(StartJobError::AlreadyRunning)?;
    let job_id = state.jobs.create(KIND_REFRESH_DETAILS, total).await?;

    let bg_state = state.clone();
    tokio::spawn(async move {
        let _run_guard = guard;
        let mut abort_guard = AbortGuard::new(bg_state.jobs.clone(), job_id);
        let db: &PgPool = &bg_state.db;
        let mut refreshed = 0i32;
        let mut failed = 0i32;
        let mut processed = 0i32;
        for (id, provider, external_id, media_type) in rows {
            match fetch_details_for_provider(&bg_state, &provider, &external_id, &media_type).await
            {
                Ok(item) => {
                    let res = sqlx::query(
                        r#"
                    UPDATE media_items SET
                        title_english = $2, title_native = $3, title_russian = $4,
                        description = $5, status = $6, score = $7,
                        format_type = $8, details = $9,
                        chapters = CASE
                            WHEN chapters_manual THEN chapters
                            ELSE COALESCE($10, chapters)
                        END,
                        chapters_source = CASE
                            WHEN chapters_manual THEN chapters_source
                            WHEN $10 IS NOT NULL THEN 'auto:' || $42
                            ELSE chapters_source
                        END,
                        volumes = $11, pages = $12,
                        runtime_minutes = $13, playtime_hours = $14,
                        year = $15, aired_from = $16, aired_to = $17,
                        premiered_season = $18, premiered_year = $19, broadcast = $20,
                        completed = $21, licensed = $22,
                        source = $23, duration = $24, rating = $25, rating_votes = $26,
                        authors = $27, artists = $28, studios = $29, producers = $30,
                        licensors = $31, publishers = $32, serialized_in = $33,
                        networks = $34, platforms = $35,
                        genres = $36, themes = $37, demographics = $38, categories = $39,
                        episodes = $40,
                        associated_titles = $41,
                        updated_at = NOW()
                    WHERE id = $1
                    "#,
                    )
                    .bind(id)
                    .bind(&item.title_english)
                    .bind(&item.title_native)
                    .bind(&item.title_russian)
                    .bind(&item.description)
                    .bind(&item.status)
                    .bind(item.score)
                    .bind(&item.format_type)
                    .bind(
                        item.details
                            .unwrap_or(serde_json::Value::Object(Default::default())),
                    )
                    .bind(item.chapters)
                    .bind(item.volumes)
                    .bind(item.pages)
                    .bind(item.runtime_minutes)
                    .bind(item.playtime_hours)
                    .bind(item.year)
                    .bind(item.aired_from)
                    .bind(item.aired_to)
                    .bind(&item.premiered_season)
                    .bind(item.premiered_year)
                    .bind(item.broadcast)
                    .bind(item.completed)
                    .bind(item.licensed)
                    .bind(&item.source)
                    .bind(&item.duration)
                    .bind(&item.rating)
                    .bind(item.rating_votes)
                    .bind(&item.authors)
                    .bind(&item.artists)
                    .bind(&item.studios)
                    .bind(&item.producers)
                    .bind(&item.licensors)
                    .bind(&item.publishers)
                    .bind(&item.serialized_in)
                    .bind(&item.networks)
                    .bind(&item.platforms)
                    .bind(&item.genres)
                    .bind(&item.themes)
                    .bind(&item.demographics)
                    .bind(&item.categories)
                    .bind(item.episodes)
                    .bind(&item.associated_titles)
                    .bind(&provider)
                    .execute(db)
                    .await;
                    match res {
                        Ok(_) => refreshed += 1,
                        Err(e) => {
                            tracing::error!("Failed to update media_items row {}: {}", id, e);
                            failed += 1;
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("get_details failed for {}/{}: {}", provider, external_id, e);
                    failed += 1;
                }
            }
            processed += 1;
            if let Err(e) = bg_state.jobs.set_processed(job_id, processed).await {
                tracing::warn!(job_id = %job_id, error = %e, "refresh-details: progress update failed");
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
        }
        complete_job(
            &bg_state.jobs,
            job_id,
            serde_json::json!({"refreshed": refreshed, "failed": failed}),
        )
        .await;
        abort_guard.disarm();
        tracing::info!(refreshed, failed, total, "refresh-details job finished");
    });

    Ok(StartedJob { job_id, total })
}

/// Select the `(provider, external_id)` pairs queued for one enrich run.
async fn enrich_selection(
    db: &PgPool,
    provider: Option<&str>,
    external_id: Option<&str>,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    match (provider, external_id) {
        (Some(provider), Some(external_id)) => {
            // Single manga-like title.
            sqlx::query_as(
                "SELECT provider, external_id FROM media_items WHERE provider = $1 AND external_id = $2 AND media_type IN ('manga','manhwa','manhua','novel','other-comics','comic')",
            )
            .bind(provider)
            .bind(external_id)
            .fetch_all(db)
            .await
        }
        _ => {
            // All manga-like items without any chapter title. The predicate is
            // evaluated on the RESOLVED key (see
            // `chapters::list_titles_needing_chapter_titles`): bound titles keep
            // their rows under the official source key, so comparing them to the
            // `media_items` key would call every one of them untitled.
            let rows =
                list_titles_needing_chapter_titles(db, None, ChapterTitleGap::NoTitledRows, None)
                    .await?;
            Ok(rows
                .into_iter()
                .map(|(provider, external_id, _title)| (provider, external_id))
                .collect())
        }
    }
}

/// Start the background chapter enrichment used by the HTML panel and
/// `POST /api/v1/admin/enrich-chapters`.
pub async fn start_enrich_chapters(
    state: &AppState,
    provider: Option<&str>,
    external_id: Option<&str>,
) -> Result<StartedJob, StartJobError> {
    let rows = enrich_selection(&state.db, provider, external_id).await?;

    let total = i32::try_from(rows.len()).unwrap_or(i32::MAX);
    let guard = RunGuard::acquire(&ENRICH_CHAPTERS_RUNNING).ok_or(StartJobError::AlreadyRunning)?;
    let job_id = state.jobs.create(KIND_ENRICH_CHAPTERS, total).await?;

    let bg_state = state.clone();
    tokio::spawn(async move {
        let _run_guard = guard;
        let mut abort_guard = AbortGuard::new(bg_state.jobs.clone(), job_id);
        let db: &PgPool = &bg_state.db;
        let mut enriched = 0i32;
        let mut failed = 0i32;
        let mut processed = 0i32;
        for (provider, external_id) in rows {
            match enrich_from_mangadex(db, &provider, &external_id).await {
                Ok(count) => {
                    enriched = enriched.saturating_add(i32::try_from(count).unwrap_or(i32::MAX));
                }
                Err(e) => {
                    tracing::warn!(
                        "enrich_from_mangadex failed for {}/{}: {}",
                        provider,
                        external_id,
                        e
                    );
                    failed += 1;
                }
            }
            processed += 1;
            if let Err(e) = bg_state.jobs.set_processed(job_id, processed).await {
                tracing::warn!(job_id = %job_id, error = %e, "enrich-chapters: progress update failed");
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        complete_job(
            &bg_state.jobs,
            job_id,
            serde_json::json!({"enriched": enriched, "failed": failed}),
        )
        .await;
        abort_guard.disarm();
        tracing::info!(enriched, failed, total, "enrich-chapters job finished");
    });

    Ok(StartedJob { job_id, total })
}
