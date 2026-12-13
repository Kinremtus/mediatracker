# Промт: Phase 0 API в публичном mediatracker

Ты работаешь в `/home/Kinremtus/mediatracker`, публичном self-hosted
медиа-трекере на Axum 0.8 + Askama + HTMX под AGPL-3.0. Задача: добавить JSON
API `/api/v1` для отдельного приватного клиента. Клиент живёт в другом
репозитории и ходит сюда только по HTTP. Этот репозиторий остаётся AGPL:
`ui-core` и код клиента сюда не добавляются.

## Сначала прочитай

1. `AGENTS.md`, `README.md`.
2. `docs/research/ui-migration/BACKEND-CONTRACT.md` — что сервер отдаёт
   сегодня и какие поля нужны клиенту.
3. `src/main.rs`, `src/routes/auth.rs`, `src/middleware/auth.rs`,
   `src/services/`, `src/config.rs`.
4. `templates/app_shell.html`, `templates/login.html`, существующие тесты.

## Жёсткие правила

- HTML-маршруты, шаблоны и их тесты не меняются. Новый код только аддитивный:
  `src/api/`, `crates/api-types/`, вынос `build_router()` из `main.rs`.
- Не добавляй `ui-core`, `client/`, wasm и JavaScript. API это JSON.
- Не меняй схему БД и миграции.
- Коммиты локальные, `git push` запрещён.
- Не трогай секреты, `.env`, `k8s/`, `terraform/`, `chart/`.
- `crates/api-types` является частью AGPL-репозитория. Клиент его не
  импортирует; контракт передаётся JSON-ом.

## Что построить

- `build_router(state, limiters) -> Router` в `src/lib.rs`; `main.rs` только
  собирает зависимости и слушает. Поведение HTML-маршрутов не меняется.
- `crates/api-types`: serde DTO для Phase 0, без бизнес-логики.
- `src/api/`: обработчики, вызывающие существующие сервисы; никаких копий
  SQL и структур.
- Префикс `/api/v1`. Ошибки:
  `{"error":{"code":"...","message":"...","fields"?}}`.
  401 вместо 303, 422 на поля, 429 с `Retry-After`.
- Cookie `session_id` та же, что у HTML: `HttpOnly; Secure; SameSite=Lax`.
  Login ставит её, logout чистит, без сессии 401.

Phase 0 endpoints:

| Метод | Путь | Ответ |
| --- | --- | --- |
| GET | `/api/v1/bootstrap` | 200 `{user, counts, media_types, statuses, features}` |
| POST | `/api/v1/auth/login` | 200 `{user}` + `Set-Cookie`; 401 неверные; 422 поля |
| POST | `/api/v1/auth/logout` | 204 + очистка cookie |
| GET | `/api/v1/me` | 200 `{user}` или 401 |

Тесты:

- Тестовая БД, вставленная сессия с известным токеном,
  `Cookie: session_id=...`; проверки кода, `Content-Type`, тела,
  `Set-Cookie`.
- Отдельный тест: каждый `/api/v1/*` без сессии даёт 401, а не редирект.
- Старые тесты и `cargo clippy --all-targets --locked -- -D warnings`
  остаются зелёными.

## Definition of done

- `cargo test --locked`, `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo fmt --check` зелёные.
- HTML-страницы и их тесты не изменились.
- `bash tools/check-no-ui-core.sh` зелёный.
- В отчёте: файлы, таблица endpoints с кодами, тесты и что проверяют,
  блокеры, что предлагаешь в Phase 1, но не начинай.

## Формат ответа

Коротко, по-русски: что сделано и какие файлы; таблица endpoints; тесты;
блокеры; предложение по Phase 1.
