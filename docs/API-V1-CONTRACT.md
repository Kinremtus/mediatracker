# `/api/v1` — контракт Phase 0

Дата: 2026-12-14. Сервер: этот репозиторий (AGPL). Клиент живёт отдельно
(`mediatracker-ui`) и ходит сюда только по HTTP; общих крейтов нет, контракт —
только этот JSON.

Реализация: `src/lib.rs` (`build_router`), `src/api/`, `crates/api-types/`.
Тесты: `tests/api_phase0.rs`.

## Общее

- База: `/api/v1`, same-origin. CORS нет.
- Cookie сессии — та же, что у HTML: `session_id`, `HttpOnly; Secure;
  SameSite=Lax; Path=/; Max-Age=2592000`. Cookie, выданная `/login`,
  аутентифицирует `/api/v1`, и наоборот.
- Без валидной сессии защищённые ручки отвечают `401`, **не** редиректом.
  HTML-страницы по-прежнему отвечают `303 → /login`.
- Тело запроса: `Content-Type: application/json`. Иначе `415`.
- Неизвестный путь под `/api/v1`: `404` в том же конверте ошибки.

## Ошибки

Любая ошибка — один конверт:

```json
{"error":{"code":"validation","message":"...","fields":{"password":"..."}}}
```

`fields` присутствует только у `422` и только с непустой картой.

| HTTP | `code` | Когда |
| --- | --- | --- |
| 400 | `invalid_json` | тело не разбирается как JSON |
| 401 | `unauthorized` | нет cookie, сессия неизвестна или истекла |
| 401 | `invalid_credentials` | неверная пара логин/пароль (не говорит, что именно) |
| 404 | `not_found` | неизвестный путь под `/api/v1` |
| 415 | `unsupported_media_type` | не `application/json` |
| 422 | `validation` | поля пустые или тело не совпало со схемой |
| 429 | `rate_limited` | превышен лимит; заголовок `Retry-After` в секундах |
| 500 | `internal` | серверная ошибка, детали только в логе |

Тексты `message` английские и технические — клиент их не показывает.

## `GET /api/v1/bootstrap`

Один запрос на первый экран: пользователь, счётчики сайдбара, реестры,
возможности сервера.

```json
{
  "user": {
    "id": "6f1c3b0e-6a52-4a3f-9a1d-0a2f5c7e8b11",
    "username": "alice",
    "email": "alice@example.com",
    "role": "user",
    "default_search_type": "movie"
  },
  "counts": {"in_progress": 3, "completed": 12, "planned": 7, "dropped": 1},
  "media_types": ["anime", "manga", "manhwa", "manhua", "novel", "comic",
                  "other-comics", "movie", "series", "dramas", "cartoons",
                  "animated-movies", "game", "book"],
  "statuses": ["in_progress", "completed", "planned", "dropped", "paused"],
  "features": {"admin": false, "telegram": true}
}
```

- `media_types` — 14 ключей в порядке реестра; `statuses` — 5 ключей в порядке
  реестра. Подписи и иконки остаются на сервере: ключ — стабильная часть
  контракта, presentation выбирает клиент.
- `user.default_search_type` **отсутствует**, если пользователь ничего не
  выбирал (не `null`, не `""`). Сервер отдаёт поле только со значением.
- `counts` считает записи трекинга по статусам; `paused` в контракте Phase 0
  счётчика не имеет, потому что `TrackingService::get_status_counts` его не
  отдаёт.
- `features.admin` — роль `admin`/`moderator` (та же проверка, что у `/admin`).
- `features.telegram` — на сервере задан `TELEGRAM_BOT_TOKEN`, а не настройка
  конкретного пользователя.
- Ошибки: `401`.

## `POST /api/v1/auth/login`

Запрос:

```json
{"username":"alice","password":"hunter2"}
```

Успех — `200`, `Set-Cookie: session_id=...` (атрибуты выше) и тело:

```json
{"user":{ … как в bootstrap … }}
```

| Статус | Когда |
| --- | --- |
| 200 | пара верна; сессия создана |
| 401 | `invalid_credentials` — пользователя нет или пароль неверен |
| 415 | тело не JSON |
| 422 | пустые `username`/`password` или отсутствует поле; в `fields` — имена |
| 429 | больше `RATE_LIMIT_PER_MIN` попыток с одного IP в минуту |

Лимит общий с HTML-формой `/login`: переключение поверхности не обходит бюджет.
`401` умышленно одинаков для «нет пользователя» и «неверный пароль».

## `POST /api/v1/auth/logout`

Успех — `204` без тела и `Set-Cookie: session_id=; Path=/; HttpOnly; Secure;
SameSite=Lax; Max-Age=0`. Сессия удаляется на сервере до очистки cookie.

Ошибки: `401`, если сессии уже нет (cookie не чистится — клиент удаляет её сам).

## `GET /api/v1/me`

`200 {"user":{...}}` или `401`.

## Чего в Phase 0 нет

Трекинг, медиа-карточка, эпизоды/главы, поиск, календарь, статистика,
настройки, админка, jobs. CSRF-токена нет (`SameSite=Lax` + только
GET/login/logout). Сессия фиксированная, 30 дней, без продления. Rate limit
считается в памяти процесса, то есть умножается на число реплик.

Эндпоинты, которые появятся в Phase 1, описаны в
`docs/research/ui-migration/BACKEND-CONTRACT.md` §9.2; их форма там —
предложение, а не обещание.
