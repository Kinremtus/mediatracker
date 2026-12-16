-- 035_admin_jobs.sql
-- Admin background jobs (`refresh-details`, `enrich-chapters`): the HTML panel
-- fires them and forgets, but the `/api/v1` client needs a stable id to poll.
-- The row lives in Postgres because the app runs two replicas: the replica that
-- accepted the job writes progress and any replica answers `GET /jobs/{id}`.
-- Single-flight remains per process (same guard the HTML panel always used).

CREATE TABLE IF NOT EXISTS admin_jobs (
    id          UUID PRIMARY KEY,
    kind        TEXT NOT NULL,
    state       TEXT NOT NULL DEFAULT 'running'
                CHECK (state IN ('running', 'done', 'failed')),
    total       INTEGER NOT NULL CHECK (total >= 0),
    processed   INTEGER NOT NULL DEFAULT 0 CHECK (processed >= 0),
    result      JSONB,
    error       TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS admin_jobs_created_at_idx
    ON admin_jobs (created_at DESC);

COMMENT ON TABLE admin_jobs IS
    'admin background jobs polled by /api/v1/jobs/{id}: kind refresh_details|enrich_chapters, state running|done|failed';
