//! Contract tests for the Phase 0 `/api/v1` surface.
//!
//! These exercise the real router (`mediatracker::build_router`) against a real
//! Postgres from the shared harness, with a `sessions` row inserted for a known
//! token instead of the `Extension(CurrentUser)` shortcut the HTML route tests
//! use. That means the auth middleware, the cookie parsing and the error
//! envelope are all on the path under test.
//!
//! What is pinned here, per endpoint: status code, `Content-Type`, the JSON
//! body (deserialized into the shared wire types, so a renamed or dropped field
//! fails the test), and `Set-Cookie` where auth changes state.

mod common;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use mediatracker::models::user::CreateUser;
use mediatracker::services::auth::hash_token;
use mediatracker::{RouterLimiters, build_router};
use mediatracker_api_types::{
    ApiErrorResponse, BootstrapResponse, LoginRequest, UserResponse, codes,
};
use serde::de::DeserializeOwned;
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "correct-horse-battery-staple";
/// The raw token the tests plant in `sessions`; only its sha256 is stored.
const TOKEN: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";

fn router(ctx: &common::TestContext) -> Router {
    build_router(ctx.state.clone(), RouterLimiters::new(10, 30))
}

async fn seed_user(ctx: &common::TestContext, username: &str) -> Uuid {
    let user = ctx
        .state
        .auth
        .register(&CreateUser {
            username: username.to_string(),
            email: format!("{username}@example.com"),
            password: PASSWORD.to_string(),
        })
        .await
        .expect("register the test user through the real service");
    user.id
}

async fn seed_session(ctx: &common::TestContext, user_id: Uuid, raw_token: &str) {
    sqlx::query(
        "INSERT INTO sessions (user_id, token_hash, expires_at) \
         VALUES ($1, $2, NOW() + INTERVAL '30 days')",
    )
    .bind(user_id)
    .bind(hash_token(raw_token))
    .execute(&ctx.pool)
    .await
    .expect("insert a session with a known token");
}

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("build a GET request")
}

fn get_with_cookie(uri: &str, raw_token: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header(header::COOKIE, format!("session_id={raw_token}"))
        .body(Body::empty())
        .expect("build an authenticated GET request")
}

fn post_json(uri: &str, body: &impl serde::Serialize) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(body).expect("serialize the body"),
        ))
        .expect("build a JSON POST request")
}

fn with_cookie(request: Request<Body>, raw_token: &str) -> Request<Body> {
    let (mut parts, body) = request.into_parts();
    parts.headers.insert(
        header::COOKIE,
        format!("session_id={raw_token}")
            .parse()
            .expect("a valid Cookie header"),
    );
    Request::from_parts(parts, body)
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "body is not the expected JSON ({e}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    fn error(&self) -> ApiErrorResponse {
        self.json()
    }

    fn content_type(&self) -> &str {
        self.headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    }

    fn set_cookie(&self) -> &str {
        self.headers
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_else(|| panic!("expected a Set-Cookie header, got {:?}", self.headers))
    }

    /// A JSON API must never answer with a redirect: a client that follows one
    /// ends up with HTML and a `200`.
    fn assert_no_redirect(&self) {
        assert!(
            !self.headers.contains_key(header::LOCATION),
            "JSON endpoints must not redirect, got {:?}",
            self.headers
        );
    }
}

async fn send(app: &Router, request: Request<Body>) -> Reply {
    let response = app
        .clone()
        .oneshot(request)
        .await
        .expect("the router returns a response");
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("read the response body")
        .to_vec();
    Reply {
        status,
        headers,
        body,
    }
}

#[tokio::test]
async fn bootstrap_requires_a_session() {
    let ctx = common::TestContext::new().await;

    let reply = send(&router(&ctx), get("/api/v1/bootstrap")).await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    reply.assert_no_redirect();
    assert!(
        reply.content_type().starts_with("application/json"),
        "401 must be JSON, got {:?}",
        reply.content_type()
    );
    assert_eq!(reply.error().error.code, codes::UNAUTHORIZED);
}

#[tokio::test]
async fn bootstrap_returns_the_user_registries_and_counts() {
    let ctx = common::TestContext::new().await;
    let user_id = seed_user(&ctx, "bootstrap-user").await;
    seed_session(&ctx, user_id, TOKEN).await;

    sqlx::query(
        "INSERT INTO media_items (provider, external_id, media_type, title) \
         VALUES ('api-test', 'bootstrap-anime', 'anime', 'Bootstrap Test')",
    )
    .execute(&ctx.pool)
    .await
    .expect("seed a media item");
    sqlx::query(
        "INSERT INTO tracking_entries (user_id, media_id, status) \
         SELECT $1, id, 'in_progress' FROM media_items \
         WHERE provider = 'api-test' AND external_id = 'bootstrap-anime'",
    )
    .bind(user_id)
    .execute(&ctx.pool)
    .await
    .expect("seed a tracking entry");

    let reply = send(&router(&ctx), get_with_cookie("/api/v1/bootstrap", TOKEN)).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.content_type(), "application/json");
    let body: BootstrapResponse = reply.json();
    assert_eq!(body.user.id, user_id);
    assert_eq!(body.user.username, "bootstrap-user");
    assert_eq!(body.user.email, "bootstrap-user@example.com");
    assert_eq!(body.user.role, "user");
    assert_eq!(body.user.default_search_type, None);
    // The seeded entry is the only one, so a swapped counter would show here.
    assert_eq!(body.counts.in_progress, 1);
    assert_eq!(body.counts.completed, 0);
    assert_eq!(body.counts.planned, 0);
    assert_eq!(body.counts.dropped, 0);
    // Registry comes from the same lists the HTML pages render: plain keys, in
    // the order the pages show them.
    assert_eq!(
        body.media_types,
        vec![
            "anime",
            "manga",
            "manhwa",
            "manhua",
            "novel",
            "comic",
            "other-comics",
            "movie",
            "series",
            "dramas",
            "cartoons",
            "animated-movies",
            "game",
            "book",
        ]
    );
    assert_eq!(
        body.statuses,
        vec!["in_progress", "completed", "planned", "dropped", "paused"]
    );
    assert!(!body.features.admin);
    assert!(
        !body.features.telegram,
        "no bot token is configured in tests"
    );

    // The same body must still parse as the struct the client ships; an unset
    // `default_search_type` is omitted, so the client's `default` applies.
    let parsed: client_contract::Bootstrap = reply.json();
    assert_eq!(parsed.user.default_search_type, "");
    assert_eq!(parsed.media_types.len(), 14);
}

#[tokio::test]
async fn bootstrap_flags_an_admin_session() {
    let ctx = common::TestContext::new().await;
    let user_id = seed_user(&ctx, "admin-user").await;
    seed_session(&ctx, user_id, TOKEN).await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE id = $1")
        .bind(user_id)
        .execute(&ctx.pool)
        .await
        .expect("promote the test user");

    let reply = send(&router(&ctx), get_with_cookie("/api/v1/bootstrap", TOKEN)).await;

    assert_eq!(reply.status, StatusCode::OK);
    let body: BootstrapResponse = reply.json();
    assert_eq!(body.user.role, "admin");
    assert!(
        body.features.admin,
        "admin role must unlock the admin panel"
    );
}

#[tokio::test]
async fn me_returns_the_session_owner() {
    let ctx = common::TestContext::new().await;
    let user_id = seed_user(&ctx, "me-user").await;
    seed_session(&ctx, user_id, TOKEN).await;

    let reply = send(&router(&ctx), get_with_cookie("/api/v1/me", TOKEN)).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.content_type(), "application/json");
    let body: UserResponse = reply.json();
    assert_eq!(body.user.id, user_id);
    assert_eq!(body.user.username, "me-user");
}

#[tokio::test]
async fn me_with_an_unknown_token_is_401_json() {
    let ctx = common::TestContext::new().await;

    let reply = send(
        &router(&ctx),
        get_with_cookie("/api/v1/me", "not-a-real-session-token"),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    reply.assert_no_redirect();
    assert_eq!(reply.error().error.code, codes::UNAUTHORIZED);
}

#[tokio::test]
async fn login_sets_the_html_cookie_and_returns_the_user() {
    let ctx = common::TestContext::new().await;
    seed_user(&ctx, "login-user").await;
    let app = router(&ctx);

    let reply = send(
        &app,
        post_json(
            "/api/v1/auth/login",
            &LoginRequest {
                username: "login-user".to_string(),
                password: PASSWORD.to_string(),
            },
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.content_type(), "application/json");
    let body: UserResponse = reply.json();
    assert_eq!(body.user.username, "login-user");

    // Same attributes as the HTML login in `routes::auth::post_login`: a
    // browser must treat both cookies identically.
    let cookie = reply.set_cookie().to_string();
    assert!(cookie.starts_with("session_id="), "got {cookie}");
    assert!(cookie.contains("Path=/"), "got {cookie}");
    assert!(cookie.contains("HttpOnly"), "got {cookie}");
    assert!(cookie.contains("Secure"), "got {cookie}");
    assert!(cookie.contains("SameSite=Lax"), "got {cookie}");
    assert!(cookie.contains("Max-Age=2592000"), "got {cookie}");

    // The cookie the login handed out authenticates the next request.
    let token = cookie
        .split(';')
        .next()
        .and_then(|pair| pair.strip_prefix("session_id="))
        .expect("a session_id value in the cookie");
    let me = send(&app, get_with_cookie("/api/v1/me", token)).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.json::<UserResponse>().user.username, "login-user");
}

#[tokio::test]
async fn login_rejects_a_wrong_password_without_a_cookie() {
    let ctx = common::TestContext::new().await;
    seed_user(&ctx, "wrong-pass-user").await;

    let reply = send(
        &router(&ctx),
        post_json(
            "/api/v1/auth/login",
            &LoginRequest {
                username: "wrong-pass-user".to_string(),
                password: "definitely-not-it".to_string(),
            },
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert!(
        !reply.headers.contains_key(header::SET_COOKIE),
        "a failed login must not set a session cookie"
    );
    let error = reply.error().error;
    assert_eq!(error.code, codes::INVALID_CREDENTIALS);
    // Non-enumerable: the message never says whether the user exists.
    assert_eq!(error.message, "Invalid credentials");
}

#[tokio::test]
async fn login_rejects_blank_credentials_with_field_errors() {
    let ctx = common::TestContext::new().await;

    let reply = send(
        &router(&ctx),
        post_json(
            "/api/v1/auth/login",
            &LoginRequest {
                username: "   ".to_string(),
                password: String::new(),
            },
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let error = reply.error().error;
    assert_eq!(error.code, codes::VALIDATION);
    let fields = error.fields.expect("422 must name the offending fields");
    assert!(fields.contains_key("username"), "got {fields:?}");
    assert!(fields.contains_key("password"), "got {fields:?}");
}

#[tokio::test]
async fn login_rejects_a_body_that_does_not_match_the_shape() {
    let ctx = common::TestContext::new().await;

    // `password` is missing, so serde rejects the body before any lookup.
    let reply = send(
        &router(&ctx),
        post_json(
            "/api/v1/auth/login",
            &serde_json::json!({ "username": "someone" }),
        ),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.error().error.code, codes::VALIDATION);
}

#[tokio::test]
async fn login_requires_a_json_content_type() {
    let ctx = common::TestContext::new().await;

    let reply = send(
        &router(&ctx),
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from("username=a&password=b"))
            .expect("build a form POST request"),
    )
    .await;

    assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(reply.error().error.code, codes::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn logout_returns_204_clears_the_cookie_and_kills_the_session() {
    let ctx = common::TestContext::new().await;
    let user_id = seed_user(&ctx, "logout-user").await;
    seed_session(&ctx, user_id, TOKEN).await;
    let app = router(&ctx);

    let reply = send(
        &app,
        with_cookie(post_json("/api/v1/auth/logout", &()), TOKEN),
    )
    .await;

    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let cookie = reply.set_cookie();
    assert!(cookie.starts_with("session_id=;"), "got {cookie}");
    assert!(cookie.contains("Max-Age=0"), "got {cookie}");
    assert!(cookie.contains("HttpOnly"), "got {cookie}");

    // Clearing the cookie is not enough: the row must be gone server-side.
    let me = send(&app, get_with_cookie("/api/v1/me", TOKEN)).await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn every_protected_api_endpoint_answers_401_without_a_redirect() {
    let ctx = common::TestContext::new().await;
    let app = router(&ctx);

    let requests = [
        get("/api/v1/bootstrap"),
        get("/api/v1/me"),
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/logout")
            .body(Body::empty())
            .expect("build a logout request"),
    ];

    for request in requests {
        let uri = request.uri().to_string();
        let method = request.method().clone();
        let reply = send(&app, request).await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "{method} {uri} must be 401"
        );
        reply.assert_no_redirect();
        assert_eq!(reply.error().error.code, codes::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn unknown_api_paths_are_404_not_html_redirects() {
    let ctx = common::TestContext::new().await;

    let reply = send(&router(&ctx), get("/api/v1/does-not-exist")).await;

    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    reply.assert_no_redirect();
}

#[tokio::test]
async fn html_routes_keep_redirecting_to_login() {
    let ctx = common::TestContext::new().await;
    let app = router(&ctx);

    let reply = send(&app, get("/")).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(
        reply
            .headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("/login")
    );

    // Same router, JSON surface: a 401 instead of the redirect above.
    let api = send(&app, get("/api/v1/me")).await;
    assert_eq!(api.status, StatusCode::UNAUTHORIZED);
    api.assert_no_redirect();
}

#[tokio::test]
async fn api_login_is_rate_limited_with_retry_after() {
    let ctx = common::TestContext::new().await;
    seed_user(&ctx, "limited-user").await;
    // One attempt per minute for this client address.
    let app = build_router(ctx.state.clone(), RouterLimiters::new(1, 30));
    let attempt = || {
        post_json(
            "/api/v1/auth/login",
            &LoginRequest {
                username: "limited-user".to_string(),
                password: "definitely-not-it".to_string(),
            },
        )
    };

    let first = send(&app, attempt()).await;
    assert_eq!(first.status, StatusCode::UNAUTHORIZED);

    let second = send(&app, attempt()).await;
    assert_eq!(second.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        second.headers.contains_key(header::RETRY_AFTER),
        "429 must carry Retry-After"
    );
    assert_eq!(second.content_type(), "application/json");
    assert_eq!(second.error().error.code, codes::RATE_LIMITED);
}

#[tokio::test]
async fn bootstrap_matches_the_client_phase0_shape() {
    let ctx = common::TestContext::new().await;
    let user_id = seed_user(&ctx, "client-shape-user").await;
    seed_session(&ctx, user_id, TOKEN).await;
    sqlx::query("UPDATE users SET default_search_type = 'movie' WHERE id = $1")
        .bind(user_id)
        .execute(&ctx.pool)
        .await
        .expect("set the header search type");

    let reply = send(&router(&ctx), get_with_cookie("/api/v1/bootstrap", TOKEN)).await;

    assert_eq!(reply.status, StatusCode::OK);
    let parsed: client_contract::Bootstrap = reply.json();
    assert_eq!(parsed.user.username, "client-shape-user");
    assert_eq!(parsed.user.default_search_type, "movie");
    assert_eq!(parsed.user.role, "user");
    assert_eq!(
        parsed.user.email.as_deref(),
        Some("client-shape-user@example.com")
    );
    assert!(!parsed.user.id.is_empty());
    assert_eq!(parsed.counts.in_progress, 0);
    assert_eq!(parsed.counts.completed, 0);
    assert_eq!(parsed.counts.planned, 0);
    assert_eq!(parsed.counts.dropped, 0);
    assert!(parsed.media_types.contains(&"anime".to_string()));
    assert!(parsed.statuses.iter().any(|status| status == "paused"));
    assert!(!parsed.features.admin);
    assert!(!parsed.features.telegram);
}

/// Mirror of the Phase 0 response structs the client keeps in
/// `mediatracker-ui/client/ui/src/api.rs` (commit `e1ed187`).
///
/// The two repositories share the JSON contract, not a crate: the client is
/// proprietary, this one is AGPL, so neither may link the other. Duplicating
/// the shape here is the only way this test can prove the client still parses
/// what the server sends — if a field changes type or disappears, it fails
/// here before the client does.
mod client_contract {
    #[derive(serde::Deserialize)]
    pub struct Bootstrap {
        pub user: User,
        pub counts: Counts,
        pub media_types: Vec<String>,
        pub statuses: Vec<String>,
        pub features: Features,
    }

    #[derive(serde::Deserialize)]
    pub struct User {
        pub id: String,
        pub username: String,
        #[serde(default)]
        pub email: Option<String>,
        #[serde(default)]
        pub role: String,
        #[serde(default)]
        pub default_search_type: String,
    }

    #[derive(serde::Deserialize)]
    pub struct Counts {
        #[serde(default)]
        pub in_progress: i64,
        #[serde(default)]
        pub completed: i64,
        #[serde(default)]
        pub planned: i64,
        #[serde(default)]
        pub dropped: i64,
    }

    #[derive(serde::Deserialize)]
    pub struct Features {
        #[serde(default)]
        pub admin: bool,
        #[serde(default)]
        pub telegram: bool,
    }
}
