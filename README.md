# MediaTracker

Self-hosted platform for tracking movies, TV shows, anime, manga, books, and games.
Keep a personal log of everything you watch, read, and play in one place.

## Features

- **Unified tracking** — single interface for movies, TV, anime, manga, manhwa, books, games, and more
- **Multiple statuses** — `in_progress`, `completed`, `planned`, `dropped`, `paused`
- **Rich metadata** — posters, descriptions, ratings from external providers
- **External providers** — TMDB (movies/TV), Shikimori, MAL & AniList (anime), MangaUpdates + MangaDex (manga/manhwa/manhua/novels), Comic Vine (western comics), RAWG & IGDB (games), Google Books, OpenLibrary & Hardcover (books)
- **Release schedule** — upcoming episodes/chapters in a calendar view
- **Telegram notifications** — get notified when new episodes are available
- **Search** — unified search across all media types
- **Themes** — light, graphite, dark mode
- **Session-based auth** — Argon2 password hashing, PostgreSQL sessions
- **Browser SPA** — a Rust/WASM client on `ui-core` (private repo `mediatracker-ui`) talks to the same-origin JSON API
- **GitOps deployment** — the image is built by CI and rolled out to k3s with Helm
- **Statistics** — track your consumption over time

## Tech Stack

| Layer | Tech |
|-------|------|
| Language | Rust 1.95 |
| Web framework | Axum 0.8 |
| Database | PostgreSQL 17 via SQLx 0.8 |
| API | JSON `/api/v1` (DTOs in `crates/api-types`) |
| Frontend | Browser SPA (Rust/WASM on `ui-core`, private repo `mediatracker-ui`) |
| Auth | Argon2, session-based (PostgreSQL) |
| Container | Docker (multi-stage build) |
| Runtime | Kubernetes (k3s) + Helm |
| Ingress | Traefik, published through Cloudflare Tunnel |
| Registry | GHCR (`ghcr.io/kinremtus/mediatracker`) |
| CI/CD | GitHub Actions (self-hosted runner) |
| IaC | Terraform (Cloudflare, VULTR, monitoring) |

## Quick Start (development)

```bash
git clone https://github.com/Kinremtus/mediatracker
cd mediatracker
cp .env.example .env   # DATABASE_URL, COOKIE_SECRET, provider keys
cargo run              # requires a reachable PostgreSQL 17
```

The app listens on `http://localhost:8080` and serves `/api/v1`, `/health`, image
proxies and the staged SPA bundle.

The browser client lives in the private `mediatracker-ui` repository. Its build
output (`index.html`, `pkg/*.js`, `pkg/*.wasm`) is not committed here: either
point `SPA_DIR` at a local client build (for example
`/path/to/mediatracker-ui/client/web/www`) or stage it into the gitignored `spa/`
directory. Without `index.html` the server answers `503` on `/`, while
`/api/v1` keeps working.

The bundle is served with `Cache-Control: no-cache` + `ETag` (304 on
`If-None-Match`) and history fallback to `index.html` for client routes; missing
files with an extension and old `/api/*` paths answer `404`, never HTML. The
contract is documented in [`docs/API-V1-CONTRACT.md`](docs/API-V1-CONTRACT.md).

### Environment Variables

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `DATABASE_URL` | Yes | — | PostgreSQL connection string |
| `COOKIE_SECRET` | Yes | — | Secret for session cookies |
| `TMDB_API_KEY` | No | — | For movie/TV metadata |
| `SHIKIMORI_API_KEY` | No | — | For anime metadata |
| `TELEGRAM_BOT_TOKEN` | No | — | For Telegram notifications |
| `RAWG_API_KEY` | No | — | For game metadata |
| `IGDB_CLIENT_ID` | No | — | For game metadata (IGDB) |
| `IGDB_CLIENT_SECRET` | No | — | For game metadata (IGDB) |
| `GOOGLE_BOOKS_API_KEY` | No | — | For book metadata |
| `HARDCOVER_API_KEY` | No | — | Book metadata via Hardcover |
| `MANGAUPDATES_API_KEY` | No | — | For manga metadata |
| `COMIC_VINE_API_KEY` | No | — | For western comic metadata (Comic Vine) |
| `SPA_DIR` | No | `spa` | Directory with the built SPA bundle (`index.html`, `pkg/*`) |

AniList and MangaDex need no API key. MangaDex is a fallback provider in the
manga chain and also enriches chapter titles; AniList is the last-resort
fallback in the anime search chain.

## Deployment

Production runs on k3s (single VPS) and is driven entirely by `git push`:

1. **check** — `cargo clippy -D warnings`, `cargo test`, `cargo audit`, plus k8s YAML validation
2. **build** — Docker buildx pushes `ghcr.io/kinremtus/mediatracker:latest` to GHCR
3. **deploy** — the self-hosted runner SSHs to the VPS and runs
   `helm upgrade --install app chart/ -n mediatracker`

PostgreSQL also runs in-cluster: it is a StatefulSet managed by the same Helm
chart, with the image pinned by digest. Monitoring is applied separately from
`terraform/monitoring/` and is intentionally not part of the application deploy
— the deploy only touches `k8s/` directories that actually exist.

## Architecture

```
+---------+   +-------------+   +----------+   +-------------------+
| Browser |-->| Cloudflare  |-->| Traefik  |-->|     Axum          |
| (SPA)   |   |   Tunnel    |   | ingress  |   | /api/v1 + bundle  |
+---------+   +-------------+   +----------+   +--------+----------+
                                                       |
                                                +------v-------+
                                                |  PostgreSQL  |
                                                | (StatefulSet)|
                                                +------+-------+
                                                       |
                                                +------v-------+
                                                |   External   |
                                                |   Providers  |
                                                +--------------+
```

## Project Structure

```
├── src/
│   ├── api/            # JSON /api/v1 handlers (auth, tracking, media, admin, jobs, …)
│   ├── routes/         # Shared helpers + health check + image proxies
│   ├── services/
│   │   ├── external/   # Provider clients (TMDB, Shikimori, MAL, IGDB, …)
│   │   └── notifications/ # Telegram bot
│   ├── spa.rs          # SPA static hosting: SPA_DIR, history fallback, ETag/no-cache
│   ├── models/         # Database models
│   ├── middleware/     # Sessions, security headers, rate limiters
│   └── bin/            # One-off backfill utilities
├── crates/api-types/   # Wire DTOs/error envelope shared by API tests
├── spa/                # Gitignored staging dir for the built SPA bundle (.gitkeep only)
├── migrations/         # SQLx migrations, applied automatically on startup
├── k8s/                # Manifests applied by CI (ingress, backup, cloudflared)
├── chart/              # Helm chart (app, postgres, PDB, network policies)
├── scripts/            # Backup, restore, backfill and deploy helpers
├── terraform/          # Infrastructure as Code (Cloudflare, VULTR, monitoring)
└── thoughts/           # Design docs, plans and session ledgers
```

The private client (`mediatracker-ui`, Rust/WASM on `ui-core`) is built only on
the self-hosted runner during deploy: `stage-spa.sh` copies the compiled bundle
into `spa/` before the Docker build, so no client or framework source is committed
to this public repository.

## Backups

`scripts/backup-db.sh` dumps the cluster database (`pg_dump -Fc`) by running
`kubectl exec` against `statefulset/postgres`, encrypts the dump with `age` and
keeps 7 days of history locally. Restore with `scripts/restore-db.sh`
(requires `CONFIRM=yes`), and prove a dump is usable with
`scripts/restore-drill.sh`, which restores the newest dump into an ephemeral
PostgreSQL 17 container and compares row counts.

In the cluster the same job runs as a CronJob from `k8s/backup/`
(CronJob + PVC + encrypted secret). Retention, RPO/RTO targets and the
open offsite-copy decision are documented in
[`k8s/backup/README.md`](k8s/backup/README.md).

## Infrastructure as Code

The [`terraform/`](terraform/) directory contains IaC for managing cloud infrastructure:

| Provider | Resource | Purpose |
|----------|----------|---------|
| **Cloudflare** | `cloudflare_record.main` | DNS CNAME for Cloudflare Tunnel → InterServer VPS |
| **Cloudflare** | `cloudflare_record.dev` | A-record for ephemeral VULTR test VPS |
| **VULTR** | `vultr_instance`, `vultr_ssh_key` | Full lifecycle of a test VM (Docker, Ubuntu) |
| **Terraform** | `monitoring/` | Prometheus/Grafana stack, applied separately from the app deploy |

Key Terraform patterns used:
- **`terraform import`** — adopt existing resources under management
- **`terraform destroy -target`** — selective teardown of specific resources
- **`user_data`** — bootstrap Docker on VPS at first boot
- **`.terraform.lock.hcl`** — pin provider versions (same as `Cargo.lock`)

All Terraform state is local (`terraform.tfstate`), provider binaries are gitignored.

## License

[AGPL-3.0-only](LICENSE)

Copyright (C) 2026 Kinremtus

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published
by the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.

For commercial licensing options, contact the author.
