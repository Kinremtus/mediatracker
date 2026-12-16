//! Adding a title straight from an official source binds it to itself: the
//! drawer's enrich looks up `media_source_ids`, so without the self-binding
//! row an official item would never get its chapter list.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use mediatracker::models::user::CreateUser;
use mediatracker::services::auth::hash_token;
use mediatracker::{RouterLimiters, build_router};
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const TOKEN: &str = "official-add-test-token-0000000000000001";

async fn seed_user(ctx: &common::TestContext, username: &str) -> Uuid {
    let user = ctx
        .state
        .auth
        .register(&CreateUser {
            username: username.to_string(),
            email: format!("{username}@example.com"),
            password: "secret123".to_string(),
        })
        .await
        .expect("register the test user");
    sqlx::query(
        "INSERT INTO sessions (user_id, token_hash, expires_at) \
         VALUES ($1, $2, NOW() + INTERVAL '30 days')",
    )
    .bind(user.id)
    .bind(hash_token(TOKEN))
    .execute(&ctx.pool)
    .await
    .expect("insert a session with a known token");
    user.id
}

async fn seed_media(
    pool: &PgPool,
    provider: &str,
    external_id: &str,
    media_type: &str,
    title: &str,
) {
    sqlx::query(
        "INSERT INTO media_items (provider, external_id, media_type, title) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (provider, external_id) DO NOTHING",
    )
    .bind(provider)
    .bind(external_id)
    .bind(media_type)
    .bind(title)
    .execute(pool)
    .await
    .expect("seed media item");
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(request)
        .await
        .expect("the router returns a response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header(header::COOKIE, format!("session_id={TOKEN}"))
        .body(Body::empty())
        .expect("build GET")
}

fn post_json(uri: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::COOKIE, format!("session_id={TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(body).expect("body")))
        .expect("build POST")
}

#[tokio::test]
async fn official_add_creates_the_self_binding() {
    let ctx = common::TestContext::new().await;
    let user_id = seed_user(&ctx, "official-add-test").await;
    // A search-catalog hit is local data: the add needs no provider call.
    sqlx::query(
        "INSERT INTO search_catalog \
            (provider, external_id, media_type, title, title_norm, poster_url, year, score, \
             is_official, payload, last_query, fetched_at) \
         VALUES ('webtoons', '1320', 'other-comics', 'Lore Olympus', 'loreolympus', \
                 '/src-image/webtoon-phinf.pstatic.net/1320.jpg', 2018, NULL, TRUE, $1, 'loreolympus', NOW())",
    )
    .bind(serde_json::json!({
        "provider": "webtoons",
        "external_id": "1320",
        "media_type": "other-comics",
        "title": "Lore Olympus",
        "chapters": 261,
    }))
    .execute(&ctx.pool)
    .await
    .expect("seed catalog row");
    let app = build_router(ctx.state.clone(), RouterLimiters::new(100, 30));

    let (status, _) = send(
        &app,
        post_json(
            "/api/v1/tracking",
            &serde_json::json!({
                "provider": "webtoons",
                "external_id": "1320",
                "media_type": "other-comics",
                "status": "planned"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let binding: Option<String> = sqlx::query_scalar(
        "SELECT source_id FROM media_source_ids \
         WHERE provider = 'webtoons' AND external_id = '1320' AND source = 'webtoons'",
    )
    .fetch_optional(&ctx.pool)
    .await
    .expect("read binding");
    assert_eq!(
        binding.as_deref(),
        Some("1320"),
        "the official item binds to its own source"
    );

    let title: Option<String> = sqlx::query_scalar(
        "SELECT title FROM media_items WHERE provider = 'webtoons' AND external_id = '1320'",
    )
    .fetch_optional(&ctx.pool)
    .await
    .expect("read item");
    assert_eq!(title.as_deref(), Some("Lore Olympus"));

    // The tracked title and the local binding belong to the seeded user.
    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tracking_entries t \
         JOIN media_items m ON m.id = t.media_id \
         WHERE t.user_id = $1 AND m.provider = 'webtoons' AND m.external_id = '1320'",
    )
    .bind(user_id)
    .fetch_one(&ctx.pool)
    .await
    .expect("count entries");
    assert_eq!(owned, 1);
}

#[tokio::test]
async fn non_official_add_creates_no_binding() {
    let ctx = common::TestContext::new().await;
    let _user_id = seed_user(&ctx, "official-add-test").await;
    seed_media(&ctx.pool, "manual", "fixture-1", "manga", "Some Manga").await;
    let app = build_router(ctx.state.clone(), RouterLimiters::new(100, 30));

    let (status, _) = send(
        &app,
        post_json(
            "/api/v1/tracking",
            &serde_json::json!({
                "provider": "manual",
                "external_id": "fixture-1",
                "media_type": "manga",
                "status": "planned"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let bindings: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media_source_ids \
         WHERE provider = 'manual' AND external_id = 'fixture-1'",
    )
    .fetch_one(&ctx.pool)
    .await
    .expect("count bindings");
    assert_eq!(bindings, 0);
}

#[tokio::test]
async fn official_add_ignores_a_foreign_chain() {
    // `webtoons` is not in the `manga` chain: no binding is created there.
    let ctx = common::TestContext::new().await;
    let _user_id = seed_user(&ctx, "official-add-test").await;
    seed_media(&ctx.pool, "webtoons", "9999", "manga", "Odd Chain").await;
    let app = build_router(ctx.state.clone(), RouterLimiters::new(100, 30));

    let (status, _) = send(
        &app,
        post_json(
            "/api/v1/tracking",
            &serde_json::json!({
                "provider": "webtoons",
                "external_id": "9999",
                "media_type": "manga",
                "status": "planned"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let bindings: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media_source_ids \
         WHERE provider = 'webtoons' AND external_id = '9999'",
    )
    .fetch_one(&ctx.pool)
    .await
    .expect("count bindings");
    assert_eq!(bindings, 0);
}

#[test]
fn official_chain_membership_is_the_gate() {
    // Sanity: webtoons serves other-comics and manhwa, not manga.
    use mediatracker::services::official_resolve::official_source_for_media_type;
    assert!(official_source_for_media_type("other-comics").contains(&"webtoons"));
    assert!(official_source_for_media_type("manhwa").contains(&"webtoons"));
    assert!(!official_source_for_media_type("manga").contains(&"webtoons"));
}

/// The card renders an untracked official preview from the search catalog:
/// official sources have no details provider, and without the catalog fallback
/// the card would answer 404. The chapter list keys it under its own id.
#[tokio::test]
async fn official_preview_and_chapters_come_from_the_catalog_and_own_key() {
    let ctx = common::TestContext::new().await;
    let _user_id = seed_user(&ctx, "official-add-test").await;

    sqlx::query(
        "INSERT INTO search_catalog \
            (provider, external_id, media_type, title, title_norm, poster_url, year, score, \
             is_official, payload, last_query, fetched_at) \
         VALUES ('webtoons', '1320', 'other-comics', 'Lore Olympus', 'loreolympus', \
                 '/src-image/webtoon-phinf.pstatic.net/1320.jpg', 2018, NULL, TRUE, $1, 'loreolympus', NOW())",
    )
    .bind(serde_json::json!({
        "provider": "webtoons",
        "external_id": "1320",
        "media_type": "other-comics",
        "title": "Lore Olympus",
        "poster_url": "/src-image/webtoon-phinf.pstatic.net/1320.jpg",
        "description": "A retelling of the Greek myth.",
        "authors": ["Rachel Smythe"],
        "status": "ongoing",
        "genres": ["Fantasy"],
        "year": 2018,
        "chapters": 261,
    }))
    .execute(&ctx.pool)
    .await
    .expect("seed catalog row");
    mediatracker::services::source_ids::set_source_id(
        &ctx.pool, "webtoons", "1320", "webtoons", "1320",
    )
    .await
    .expect("seed binding");
    sqlx::query(
        "INSERT INTO series_chapters \
            (provider, external_id, chapter_number, title_en, is_bonus, origin) \
         VALUES ('webtoons', '1320', 77700, 'Seeded Chapter', FALSE, 'official_webtoons') \
         ON CONFLICT DO NOTHING",
    )
    .execute(&ctx.pool)
    .await
    .expect("seed chapter");

    let app = build_router(ctx.state.clone(), RouterLimiters::new(100, 30));

    let (status, card) = send(&app, get("/api/v1/media/webtoons/1320?type=other-comics")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(card["media"]["title"], "Lore Olympus");
    assert_eq!(
        card["media"]["poster_url"],
        "/src-image/webtoon-phinf.pstatic.net/1320.jpg"
    );

    let (status, chapters) = send(&app, get("/api/v1/media/webtoons/1320/chapters")).await;
    assert_eq!(status, StatusCode::OK);
    let titles: Vec<&str> = chapters["items"]
        .as_array()
        .expect("chapter items")
        .iter()
        .filter_map(|item| item["title_en"].as_str())
        .collect();
    assert!(
        titles.contains(&"Seeded Chapter"),
        "chapter list must resolve the item's own key, got {titles:?}"
    );
}
