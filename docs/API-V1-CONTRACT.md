# `/api/v1` — контракт

Дата: 2026-12-14. Сервер: этот репозиторий (AGPL). Клиент живёт отдельно
(`mediatracker-ui`) и ходит сюда только по HTTP; общих крейтов нет, контракт —
только этот JSON.

Реализовано: Phase 0 (`bootstrap`, `auth/login`, `auth/logout`, `me`), срез
трекинга (`GET/PATCH/DELETE /tracking`), поиск (`GET /search`) и медиа-карточка
(`GET /media/{provider}/{external_id}`).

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
| 400 | `invalid_query` | строка запроса не разбирается под параметры ручки |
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
  "counts": {"in_progress": 3, "completed": 12, "planned": 7, "dropped": 1, "paused": 2},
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
- `counts` — по одному счётчику на каждый статус, `paused` включён (клиент
  может его игнорировать: лишние поля в ответах допустимы).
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

## `GET /api/v1/tracking`

Список трекинга пользователя, `updated_at` по убыванию. Пагинации в этом срезе
нет.

Параметры (все необязательные, пустое значение = «все»):

| Параметр | Значения |
| --- | --- |
| `status` | `in_progress`, `completed`, `planned`, `dropped`, `paused` |
| `type` | 14 ключей из `bootstrap.media_types` |
| `q` | подстрока названия, регистронезависимо; по краям обрезается |

Неизвестный `status`/`type` — `422` с `fields`. Ошибки: `401`.

```json
{
  "items": [
    {
      "entry": {
        "id": "0d1f…",
        "status": "in_progress",
        "rating": 8.5,
        "progress": 3,
        "created_at": "2026-12-01T10:00:00Z",
        "updated_at": "2026-12-14T12:30:00Z"
      },
      "media": {
        "provider": "shikimori",
        "external_id": "20",
        "media_type": "anime",
        "title": "Naruto",
        "title_english": "Naruto",
        "title_native": "ナルト",
        "title_russian": "Наруто",
        "poster_url": "/src-image/shikimori/uploads/poster/original/…",
        "media_status": "released",
        "score": 7.9,
        "format_type": "TV",
        "year": 2002,
        "episodes": 220,
        "chapters": null,
        "volumes": null,
        "pages": null,
        "runtime_minutes": null,
        "playtime_hours": null,
        "genres": ["Экшен", "Приключения"]
      },
      "progress": {
        "value": 3,
        "total": 220,
        "unit": "эп.",
        "has_progress": true,
        "can_increment": true,
        "can_decrement": true
      },
      "bonus": null
    }
  ]
}
```

- `progress` не требует запросов к таблицам глав: `value`, `total`, `unit`,
  `can_increment`/`can_decrement` вычисляются из строки трекинга и медиа.
- `bonus` в списке **всегда `null`**: бонусные главы считаются обходом
  `series_chapters`, и делать это на каждый элемент списка — N+1. Полный ряд
  с бонусами отдаёт `PATCH`.
- `total: null` — у типа нет известного общего числа (например, у игры без
  времени прохождения); `has_progress: false` — у типа нет шагового прогресса
  (фильмы, дорамы).

## `PATCH /api/v1/tracking/{id}`

Тело (все поля необязательные, но должно быть хотя бы одно):

```json
{"status": "completed", "rating": 9.5, "progress": 7}
```

| Поле | Смысл |
| --- | --- |
| `status` | ключ статуса; неизвестный → `422` |
| `rating` | `0..=10`; вне диапазона → `422` |
| `progress` | абсолютное значение, `>= 0` |
| `increment` | дельта к текущему прогрессу; итог не уходит ниже нуля |
| `bonus_increment` | шаг отдельного счётчика бонусных глав (`±1`); **должен быть единственным полем** |

Правила сочетаний (нарушение → `422` с `fields`):

- `progress` и `increment` взаимоисключающие;
- `bonus_increment` не сочетается ни с чем: бонусные главы — отдельный
  счётчик, остальные поля были бы молча проигнорированы;
- `status` и `rating` сочетаются с `progress` или `increment`.

Успех — `200 TrackingItem` (та же форма, что элемент списка, но `bonus` —
объект):

```json
{"bonus": {"read": 2, "total": 5, "can_increment": true, "can_decrement": true}}
```

`404` — запись не существует или принадлежит другому пользователю. Сервер
перечитывает запись после обновления: `update_entry` синхронизирует
поэпизодный прогресс, и карточка должна показывать состояние БД.

## `DELETE /api/v1/tracking/{id}`

`204` без тела. `404` — записи нет или она чужая. Повторный `DELETE` даёт
`404`. Запись удаляется из БД, счётчики `bootstrap` меняются.

## `GET /api/v1/search?q=&type=&page=`

Поиск по каталогу, всегда в разрезе одного типа. В отличие от HTML-страницы,
и `q`, и `type` **обязательны**: без них `422` с `fields`, а не «выберите
категорию». `page` — с 1, размер страницы фиксирован (24), `page` клампится в
`1..=total_pages`; пустой результат — одна страница.

```json
{
  "items": [
    {
      "provider": "shikimori",
      "external_id": "20",
      "media_type": "anime",
      "title": "Naruto",
      "title_english": "Naruto",
      "title_native": "ナルト",
      "title_russian": "Наруто",
      "poster_url": "/src-image/…",
      "media_status": "released",
      "score": 7.9,
      "format_type": "TV",
      "year": 2002,
      "episodes": 220,
      "chapters": null,
      "description": "…",
      "is_tracked": false
    }
  ],
  "page": 1,
  "total_pages": 2
}
```

- `is_tracked` — у пользователя уже есть запись трекинга по этой паре
  `provider/external_id`.
- `description` очищен (без провайдерных футеров и markdown-ссылок), может
  быть `null`.
- Ручка делит rate limit с HTML-страницей `/search` (тот же счётчик на IP):
  `429` + `Retry-After`.
- Ошибки: `401`; `422` на пустой `q` / неизвестный `type`; `400 invalid_query`;
  `429`.

## `GET /api/v1/media/{provider}/{external_id}?type=`

Медиа-карточка. `type` обязателен (`422` без него — дефолта «movie» нет).
Карточка читает **только локальные данные**: строку `media_items` (если титул
уже известен/отслеживается) или запись каталога поиска; живого запроса к
провайдеру, официального resolve и enrich здесь нет — это будущие job'ы, а не
GET. Если ни строки, ни каталога нет — `404`.

```json
{
  "media": {
    "provider": "shikimori", "external_id": "20", "media_type": "anime",
    "title": "Naruto", "title_english": "Naruto", "title_native": "ナルト",
    "title_russian": "Наруто", "poster_url": "/src-image/…",
    "media_status": "released", "score": 7.9, "format_type": "TV", "year": 2002,
    "episodes": 220, "chapters": null, "volumes": null, "pages": null,
    "runtime_minutes": null, "playtime_hours": null,
    "genres": ["Экшен"], "themes": [], "description": "…",
    "authors": [], "artists": [], "studios": ["Pierrot"], "publishers": [],
    "aired_from": "2002-10-03", "aired_to": "2007-02-08",
    "premiered_season": "fall", "premiered_year": 2002,
    "broadcast": null, "source": "manga", "duration": "23 мин.",
    "completed": true, "licensed": true,
    "mal_id": 20, "shikimori_id": 20, "seasons": null
  },
  "tracking": {"id": "…", "status": "in_progress", "rating": 8.5, "progress": 3,
               "created_at": "…", "updated_at": "…"},
  "progress": {"value": 3, "total": 220, "unit": "эп.", "has_progress": true,
               "can_increment": true, "can_decrement": true},
  "bonus": null,
  "chapter_counts": null
}
```

- `tracking` — `null`, если титул не отслеживается; тогда `progress.value = 0`,
  но границы `+`/`−` всё равно посчитаны по `total`.
- `progress.total` — эффективный счётчик: для главных типов он поднимается по
  строкам глав (официальные главы выше устаревшего счётчика провайдера), ручной
  счёт из админки не перебивается. `media.chapters`/`media.episodes` — то, что
  записано у провайдера.
- `bonus` и `chapter_counts` есть только у главных типов (`manga`, `manhwa`,
  `manhua`, `novel`, `other-comics`, `comic`); у остальных — `null`.
- `media.description` очищен; списки людей/жанров — массивы (пустой массив =
  нет данных).
- Ошибки: `401`; `404`; `422` на отсутствующий/неизвестный `type`;
  `400 invalid_query`.

## Чего пока нет

Эпизоды/главы и сезоны (списки и переключатели), добавление в трекинг через
API, календарь, статистика, настройки, админка, job'ы. CSRF-токена нет
(`SameSite=Lax` + только GET/login/logout/tracking). Сессия фиксированная,
30 дней, без продления. Rate limit считается в памяти процесса, то есть
умножается на число реплик.

Эндпоинты, которые появятся дальше, описаны в
`docs/research/ui-migration/BACKEND-CONTRACT.md` §9.2; их форма там —
предложение, а не обещание.
