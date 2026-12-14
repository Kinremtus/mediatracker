# MediaTracker: backend/client contract для не-HTML клиента (canvas/WASM SPA)

> **Актуально на Phase 0 (2026-12-14).** Часть выводов ниже устарела: `build_router`
> теперь есть (`src/lib.rs`), и `/api/v1` реализован — `bootstrap`, `auth/login`,
> `auth/logout`, `me`. Действующий JSON-контракт: `docs/API-V1-CONTRACT.md`.
> Этот документ остаётся аудитом HTML-поверхности и планом Phase 1 (§9.2).

Репозиторий: `/home/Kinremtus/mediatracker` (Axum 0.8.9, SQLx 0.8, PostgreSQL 17, Askama 0.16, HTMX + Alpine).
Задача: описать, что сервер отдаёт сегодня, и что нужно, чтобы тот же Axum обслуживал canvas-клиент (вариант: WASM SPA, same-origin).

Обозначения:
- `[V]` — проверено по исходнику в этом репозитории (file:line).
- `[V-lib]` — поведение библиотеки/фреймворка, проверено по документации версии из `Cargo.lock` (не по коду репозитория).
- `[I]` — вывод/интерпретация, прямого подтверждения в коде нет.

---

## 1. Как собран сервер: главное для контракта

1. Роутер собирается целиком внутри `src/main.rs` (строки 86–397). В `src/lib.rs` нет `build_router()`/`app()`: экспортируются только модули (`src/lib.rs:1-8`). Значит любой контрактный тест либо дублирует проводку, либо требует рефакторинга `main.rs` в библиотечную функцию `[V]`.
2. Все страницы рендерит Askama на сервере. Единственный JSON-ответ во всём приложении — `/health` (`src/routes/mod.rs:24-26`). Слово `api` в путях (`/api/media/...`) означает **HTML-фрагмент для HTMX**, а не JSON `[V]`.
3. Все POST, у которых есть входные данные, принимают `application/x-www-form-urlencoded` через `axum::extract::Form`. JSON-тело даст 415 Unsupported Media Type `[V-lib]` (axum `Form` rejection `InvalidFormContentType`); невалидные поля — 422 `[V-lib]`.
4. Все редиректы — `Redirect::to`, то есть **303 See Other** `[V-lib]` (док axum 0.8.9: "Create a new Redirect that uses a 303 See Other status code"). В коде это 34 вызова `Redirect::to` в `src/routes` + `src/middleware` `[V]`.
5. Глобальный таймаут 90 с на любой хендлер, при превышении — **408 Request Timeout** (`src/main.rs:388-391`) `[V]`.
6. Middleware-порядок: `security_headers` (внешний) → `metrics` → `TimeoutLayer` → роуты; auth-middleware навешан на `protected_routes` (`src/main.rs:250, 388-393`) `[V]`. `/metrics` собран отдельным роутером и **не** получает ни security-headers, ни metrics-middleware (`src/main.rs:253-255, 397`) `[V]`.
7. CSP применяется ко всем ответам, включая `/static` (`src/middleware/security_headers.rs:26`, `src/main.rs:385, 393`) `[V]`.

---

## 2. Таблица маршрутов

Соглашение: если не указано иное — успешный ответ `200`. Колонка «auth» = требуется cookie `session_id` (иначе 303 на `/login`).

### 2.1 Public (без сессии)

| Метод | Путь | Ответ | Auth | Вход | Коды/особенности |
|---|---|---|---|---|---|
| GET | `/health` | JSON `{"status":"ok"}` | нет | — | 200; единственный JSON `[V src/routes/mod.rs:24-26]` |
| GET | `/metrics` | text/plain (Prometheus) | **нет** | — | 200; вне auth и security-headers `[V src/main.rs:253-255, 397]` |
| GET | `/login` | full HTML | нет | — | 200 `[V src/routes/auth.rs:80-82]` |
| POST | `/login` | 303 → `/` + `Set-Cookie`; при ошибке 401 + HTML | нет | form: `username`, `password` | rate-limit 10/мин/IP `[V src/routes/auth.rs:84-122; src/main.rs:71-91]` |
| GET | `/register` | full HTML | нет | — | 200 |
| POST | `/register` | 303 → `/login`; ошибка 400 + HTML | нет | form: `username`, `email`, `password` | ошибки текстом anyhow (`"Username or email already exists"`) `[V src/routes/auth.rs:128-152]` |
| GET | `/forgot-password` | full HTML | нет | — | 200 |
| POST | `/forgot-password` | full HTML (200) | нет | form: `email` | 503 если нет ни email, ни telegram канала; анти-энумерация `[V src/routes/auth.rs:167-199]` |
| GET | `/reset-password?token=` | full HTML | нет | query: `token` | 400 при невалидном/истёкшем токене `[V src/routes/auth.rs:201-231]` |
| POST | `/reset-password` | 303 → `/login` | нет | form: `token`, `password`, `confirm_password` | 400 на invalid token/weak/mismatch `[V src/routes/auth.rs:233-268]` |
| GET | `/tmdb-image/{*path}` | image bytes | нет | path (wildcard) | 200 + `Cache-Control: public, immutable, max-age=604800`; 502 при сбое upstream `[V src/routes/tmdb_image.rs:10-44]` |
| GET | `/src-image/{host}/{*path}` | image bytes | нет | path + query | 400 неизвестный host; 502 upstream/too large; `Cache-Control: public, max-age=604800` `[V src/routes/source_image.rs:29-110]` |
| GET | `/static/*` | файлы | нет | — | `ServeDir::new("static")`, без Cache-Control `[V src/main.rs:385]` |

Замечание: `/metrics` доступен через тот же ingress, что и всё остальное — ingress-правило матчит только Host, без PathPrefix (`k8s/ingress.yaml:9-13`) `[V]`. То есть метрики торчат наружу без аутентификации.

### 2.2 Auth-protected: страницы

| Метод | Путь | Ответ | Вход | Коды/особенности |
|---|---|---|---|---|
| GET | `/` | full HTML (home) | — | 500 только если упал запрос in-progress; ошибки upcoming/sidebar глотаются `[V src/routes/home.rs:93-146]` |
| POST | `/logout` | 303 → `/login`, cookie гасится `Max-Age=0` | — | сервер удаляет сессию `DELETE FROM sessions` `[V src/routes/home.rs:144-167; src/services/auth.rs:176-183]` |
| GET | `/search` | full HTML | query: `q`, `type`, `flash`, `page` | всегда 200; `type` обязателен для результатов `[V src/routes/search.rs:55-140]` |
| GET | `/media/{provider}/{external_id}` | full HTML | query: `media_type`, `flash` | **200 c телом-строкой `Not found`**, если не нашли `[V src/routes/media.rs:317-389, 388]` |
| GET | `/tracking` | full HTML | query: `status`, `type`, `q` | 500 при ошибке БД `[V src/routes/tracking.rs:251-320]` |
| GET | `/tracking/manual` | full HTML | query: `flash` | 200 `[V src/routes/tracking.rs:322-360]` |
| POST | `/tracking/manual` | 303 → `/media/manual/{uuid}` | form `ManualAddForm` (13 полей) | 303 `?flash=error` при невалидном типе/статусе/дубле `[V src/routes/tracking.rs:362-447]` |
| GET | `/calendar` | full HTML; при `HX-Request: true` — HTML-фрагмент | query: `year`, `month`, `family` | 400 на month вне 1..12 / year вне 1900..2999; ошибка БД → пустой месяц 200 `[V src/routes/calendar.rs:71-185]` |
| GET | `/stats` | full HTML | — | 500 при ошибке БД `[V src/routes/stats.rs:69-139]` |
| GET | `/settings` | full HTML | — | 200 `[V src/routes/settings.rs:61-96]` |
| POST | `/settings/profile` | **full HTML страницы настроек** (не redirect!) | form: `username`, `email`, `default_search_type` | 200 и при успехе, и при ошибке `[V src/routes/settings.rs:98-181]` |
| POST | `/settings/password` | full HTML страницы (не redirect) | form: `current_password`, `new_password`, `confirm_password` | 200; при смене убивает остальные сессии `[V src/routes/settings.rs:197-436]` |
| POST | `/settings/delete-account` | 303 → `/login`; 500 при сбое | **нет тела** (никакого пароля/подтверждения) | каскадное удаление activity/sessions/tracking/user `[V src/routes/settings.rs:438-499]` |
| GET | `/admin` | full HTML | query: `q` | не admin/moderator → **303 на `/`** (не 403) `[V src/routes/admin.rs:200-227, 49-51]` |

### 2.3 Auth-protected: действия и HTMX-фрагменты

| Метод | Путь | Ответ | Вход | Коды/особенности |
|---|---|---|---|---|
| POST | `/tracking` (add) | HTMX: 200 + badge HTML + `HX-Trigger`; иначе 303 на `redirect_to` + `?flash=` | form `AddToTrackingForm` (46 полей) | при ошибке тоже 200 (HTMX, badge «Ошибка») или 303 `flash=error` `[V src/routes/tracking.rs:530-789]` |
| POST | `/tracking/{id}` | 303 → `/tracking` (всегда, и при ошибке) | form: `status?`, `rating?`, `progress?` | обновление только владельцем `[V src/routes/tracking.rs:812-831; src/services/tracking.rs:181-320]` |
| POST | `/tracking/{id}/delete` | 303 → `/tracking` | — | идемпотентно по факту (нет записи — ОК) `[V src/routes/tracking.rs:833-846]` |
| GET | `/tracking/partial` | HTML-фрагмент сетки | query: `status`, `type`, `q`; **обязателен `HX-Request`** | без `HX-Request` — 303 на `/tracking?...` `[V src/routes/tracking.rs:1050-1099]` |
| POST | `/tracking/{id}/htmx` | HTML карточки (или progress-row при `increment`), + `HX-Trigger: trackingUpdated` | form: `status?`, `rating?`, `progress?`, `increment?`, `bonus_increment?` | при ошибке — 303 (HTML-клиент не увидит) `[V src/routes/tracking.rs:944-1010]` |
| GET | `/tracking/{id}/progress-row` | HTML строки прогресса | — | 404 если запись не существует/чужая; 500 на БД `[V src/routes/tracking.rs:1015-1034]` |
| POST | `/tracking/{id}/htmx/delete` | пустое тело + `HX-Trigger: trackingUpdated` | — | удаление; при ошибке 303 `[V src/routes/tracking.rs:1036-1048]` |
| GET | `/api/media/{provider}/{external_id}` | HTML drawer | query: `media_type` (по умолчанию `"movie"`!), `flash` | 200 `Not found` если пусто; может ходить в провайдеры и писать в БД `[V src/routes/media.rs:392-566, 398]` |
| GET | `/api/anime/{provider}/{external_id}/episodes` | HTML список | query: `mal_id`, `episodes`, `all` | окно 5 эпизодов; `all=true` — весь список; при пустой БД синхронный fetch Jikan `[V src/routes/media.rs:691-820]` |
| POST | `/api/anime/{provider}/{external_id}/episodes/{n}/watched` | HTML строки + `HX-Trigger` | form: `watched` (bool) | на любой ошибке — **200 с пустым телом** `[V src/routes/media.rs:831-982, 862,878]` |
| GET | `/api/manga/{provider}/{external_id}/chapters` | HTML список | query: `all`, `all_bonus`, `media_type` | окна по 5 (main и bonus раздельно); resolve/enrich при первом открытии `[V src/routes/media.rs:1036-1309, 248, 1281-1290]` |
| POST | `/api/manga/{provider}/{external_id}/chapters/{n}/read` | HTML строки + `HX-Trigger` | form: `read` (bool) | bulk-семантика; на ошибке 200 пусто `[V src/routes/media.rs:1365-1463, 1388]` |
| GET | `/api/games/{provider}/{external_id}/additions` | HTML | — | DB-first, при пустой БД синхронный fetch RAWG/IGDB `[V src/routes/media.rs:1312-1360]` |
| GET | `/api/tmdb/{external_id}/seasons` | HTML | — | всегда живой TMDB `fetch_seasons`, при пустом — из БД; сезон 0 в конце `[V src/routes/tmdb_episodes.rs:152-169, 86-118]` |
| POST | `/api/tmdb/{external_id}/seasons/{season_number}/watched` | HTML (OOB header) + `HX-Trigger` | form: `watched` | на ошибке 200 пусто; прогресс = сумма просмотренных эпизодов сериала `[V src/routes/tmdb_episodes.rs:171-268, 187]` |
| GET | `/api/tmdb/{external_id}/seasons/{season_number}/episodes` | HTML | — | при пустой БД синхронный fetch TMDB `[V src/routes/tmdb_episodes.rs:327-334, 271-325]` |
| POST | `/api/tmdb/{external_id}/seasons/{n}/episodes/{m}/watched` | HTML строки + OOB header + `HX-Trigger` | form: `watched` | на ошибке 200 пусто `[V src/routes/tmdb_episodes.rs:336-489, 353]` |
| POST | `/settings/profile/htmx` | HTML message-фрагмент + `HX-Trigger: profileUpdated` | как `/settings/profile` | ошибки — 200 с текстом `[V src/routes/settings.rs:505-548]` |
| POST | `/settings/password/htmx` | HTML message + `HX-Trigger: passwordUpdated` | как `/settings/password` | ошибки — 200 `[V src/routes/settings.rs:550-691]` |
| POST | `/settings/telegram/htmx` | HTML message | form: `telegram_chat_id` | `telegram_notifications_enabled = (chat_id != '')` `[V src/routes/settings.rs:693-732]` |
| POST | `/settings/telegram/test` | HTML message | — | синхронный вызов Telegram API `[V src/routes/settings.rs:734-785]` |

### 2.4 Auth-protected: админ (роль admin|moderator)

Все админ-ручки при неверной роли отдают **303 на `/`**, при ошибке БД — **200 с HTML админки и текстом ошибки** (не 500) `[V src/routes/admin.rs:49-51, 206, 275, 482, 589, 615, 646, 711, 753]`.

| Метод | Путь | Ответ | Вход | Особенности |
|---|---|---|---|---|
| POST | `/admin/refresh-details` | HTML админки 200 | form: `media_type?`, `provider?`, `limit?` (clamp 1..500, default 50) | запускает фоновую задачу, single-flight, пауза 1 с/запись `[V src/routes/admin.rs:269-470]` |
| POST | `/admin/enrich-chapters` | HTML админки 200 | form: `provider?`, `external_id?` | фон, пауза 500 мс, single-flight `[V src/routes/admin.rs:476-581]` |
| POST | `/admin/chapters/manual` | HTML админки 200 | form: `provider`, `external_id`, `chapters`, `q?` | ручной счёт глав (ground truth) `[V src/routes/admin.rs:583-607]` |
| POST | `/admin/chapters/reset` | HTML админки 200 | form: `provider`, `external_id`, `q?` | снимает manual-флаг `[V src/routes/admin.rs:609-638]` |
| POST | `/admin/chapters/bind` | HTML админки 200 | form: `provider`, `external_id`, `source`, `source_id`, `q?` | валидирует известный source, затем enrich `[V src/routes/admin.rs:640-703]` |
| POST | `/admin/chapters/unbind` | HTML админки 200 | form: `provider`, `external_id`, `source`, `q?` | `[V src/routes/admin.rs:705-745]` |
| POST | `/admin/chapters/refresh` | HTML админки 200 | form: `provider`, `external_id`, `q?` | force-enrich `[V src/routes/admin.rs:747-793]` |

### 2.5 Коды, которые не пишет приложение, а пишет фреймворк

| Ситуация | Код | Источник |
|---|---|---|
| Нет/битая cookie на protected-роуте | 303 + `Location: /login` | `src/middleware/auth.rs:42-75` `[V]` |
| JSON-тело в Form-ручку | 415 | axum `Form` `[V-lib]` |
| Невалидные поля формы (например `year=abc`) | 422 | axum `Form` `[V-lib]` |
| Битый query/path (например `/tracking/not-a-uuid`) | 400 | axum `Path`/`Query` `[V-lib]` |
| Тело больше 2 MiB | 413 | дефолтный `DefaultBodyLimit` axum (явного лимита в коде нет) `[I]` |
| Неизвестный путь | 404 (пустое тело) | axum fallback `[V-lib]` |
| Неверный метод | 405 | axum `[V-lib]` |
| Превышен rate limit | 429 + `Retry-After` (сек) | `src/middleware/rate_limit.rs:93-100` `[V]` |
| Хендлер дольше 90 с | 408 | `src/main.rs:388-391` `[V]` |
| Ошибка БД на страницах `/`, `/tracking`, `/stats` | 500 `"Internal Server Error"` | `src/routes/mod.rs:5-13`, `tests/error_handling.rs:40-70` `[V]` |

---

## 3. Данные экранов: что нужно шаблону и откуда берётся

### 3.1 Общий каркас (`templates/app_shell.html`)
Нужны: `username`, `role`, `stats: SidebarStats`, `active_page`, `media_types`, `default_search_type`, `current_status` `[V templates/app_shell.html:8-160; src/routes/home.rs:10-27]`.
`SidebarStats { in_progress, completed, planned, dropped, role }` считается **отдельным SQL на каждую страницу** (`get_status_counts`, `src/routes/home.rs:44-54; src/services/tracking.rs:339-368`) `[V]`.
Роль управляет видимостью ссылки «Админ-панель» в шаблоне, но серверная проверка роли есть только в `admin.rs` `[V templates/app_shell.html:45-56; src/routes/admin.rs:49-51]`.

### 3.2 Home `/`
Шаблон: `HomeTemplate` `[V src/routes/home.rs:10-27]`.
- `greeting`, `today` — вычисляются на сервере по UTC (`src/routes/home.rs:56-91`) `[V]`.
- `stats` — 1 SQL.
- `in_progress` — `get_user_entries(status="in_progress")` без лимита в SQL, затем `.take(6)` (`src/routes/home.rs:100-105`) `[V]`.
- `upcoming_releases` — `get_upcoming_for_user(user_id, 7)`: это **LIMIT 7 записей**, а не «7 дней» (`src/routes/home.rs:108-116; src/services/release_schedule.rs:277-330`) `[V]`.
- Перед этим `ensure_fresh(&shikimori)`: если в `release_schedule` нет строк свежее 6 часов — синхронный поход в Shikimori и запись в БД прямо в GET (`src/routes/home.rs:108; src/services/release_schedule.rs:263-276`) `[V]`.

### 3.3 Список трекинга `/tracking`
`TrackingQuery { status?, type?, q? }` (`src/routes/tracking.rs:102-107`) `[V]`.
SQL: `WHERE user_id` + опционально `status =`, `media_type =`, `title ILIKE '%q%'`; `ORDER BY tracking_entries.updated_at DESC` (`src/services/tracking.rs:493-521`) `[V]`.
**Пагинации и лимита нет** — возвращаются все записи пользователя `[V]`.
Сортировка только одна (updated_at DESC); других сортировок/фильтров (год, оценка, провайдер) нет `[V]`.
Данные элемента: `TrackingEntryWithMedia` = все поля `TrackingEntry` + `MediaItemSlim` (`src/models/tracking_entry.rs:21-27; src/models/media_item.rs:174-200`) `[V]`.
UI-фильтры статусов: `""`, `in_progress`, `completed`, `planned`, `dropped` (`src/routes/tracking.rs:284-299`) — `paused` в БД допустим, но в фильтрах списка отсутствует `[V]`.
Поиск в списке дублируется HTMX-запросом с debounce 300/500 мс (`templates/tracking_list.html:66-78`) `[V]`.

### 3.4 Ручное добавление `/tracking/manual`
Нужны: `stats`, `media_types` (14 штук), `statuses` (`in_progress|completed|planned|dropped|paused`), `metric_fields` (`episodes|chapters|volumes|pages|runtime_minutes|playtime_hours` с привязкой к типам), `flash_message` из `?flash=error` (`src/routes/tracking.rs:322-360, 107-247`) `[V]`.
Правило: нерелевантные типу метрики обнуляются перед вставкой (`src/routes/tracking.rs:406-423`) `[V]`; дубль по `lower(btrim(title))` + `media_type` блокируется и редиректит на существующую карточку с `flash=duplicate` (`src/routes/tracking.rs:388-398; src/services/tracking.rs:437-459`) `[V]`.

### 3.5 Карточка `/media/{provider}/{external_id}`
`MediaDetailTemplate` (`src/routes/media.rs:82-106`) `[V]`.
Источник данных — `resolve_card_data` (`src/routes/media.rs:186-243`) `[V]`:
1. есть локальная строка `media_items` → отдаём её, без сети;
2. официальный источник без строки → берём payload из `search_catalog` (`find_item`);
3. неизвестный провайдер (`manual`) → только БД;
4. иначе — живой fetch провайдера (0.5–2 с).
Дополнительно: `is_tracked` через `find_entry_by_media`, `parse_description` (Original Novel/Webtoon/Translations), `derived_status_label`, `associated_titles`, `mu_url` (`src/routes/media.rs:331-381`) `[V]`.
`media_type` по умолчанию `"movie"` (`src/routes/media.rs:323`) — ошибка клиента меняет поведение карточки `[V]`.

### 3.6 Drawer `/api/media/{provider}/{external_id}`
`MediaDrawerTemplate` (`src/routes/media.rs:19-66`) `[V]`: те же поля карточки + состояние трекинга (`tracking_id`, `current_status`, `progress`, `rating`), `total_count`, `bonus_count/bonus_read/bonus_total`, `progress_row` (кнопки ±), `star_classes`, `rating_display`.
Побочные эффекты GET (важно для SPA):
- `resolve_and_bind` — поиск по официальным источникам и запись привязки (`src/routes/media.rs:409-431`) `[V]`;
- `enrich_official_meta_for_key`, `merge_mu_duplicates` — запись/слияние глав (`src/routes/media.rs:434-450`) `[V]`;
- `chapter_counts` — агрегат по `series_chapters` (`src/routes/media.rs:255-290`) `[V]`.
То есть открытие drawer — не чтение, а иногда тяжёлая мутация `[V]`.

### 3.7 Поиск `/search`
`SearchQuery { q?, type?, flash?, page? }` (`src/routes/search.rs:46-53`) `[V]`.
- пустой `q` или пустой/неизвестный `type` → результатов нет; при непустом `q` без типа — экран «выберите категорию» (`needs_type`) (`src/routes/search.rs:61-78`) `[V]`;
- `load_results`: сначала каталог `search_catalog::lookup` (TTL 24 ч), промах → `search::live_search` (сначала официальные источники, при пустом ответе — цепочки провайдеров) и запись в каталог (`src/routes/search.rs:144-156; src/services/search_catalog.rs:26; src/services/search.rs:409-420`) `[V]`;
- каталог отдаёт не более 200 строк на запрос (`src/services/search_catalog.rs:41`) `[V]`;
- пагинация: 24 на страницу, `page` клампится в `1..=total_pages` (`src/routes/search.rs:15, 85-98`) `[V]`;
- `is_tracked` — один батчевый запрос на все результаты (`src/routes/search.rs:159-175; src/services/tracking.rs:461-491`) `[V]`;
- официальный fan-out: параллельно по всем «gated» источникам типа, до 7 на тип (пример: manga → mangaplus/comicwalker/mangaup/comici/alphapolis/sundaywebry/yanmaga) (`src/services/official_search.rs:1-70`; тест-ожидания там же) `[V]`.

### 3.8 Календарь `/calendar`
`CalendarQuery { year?, month?, family? }` (`src/routes/calendar.rs:65-69`) `[V]`.
- валидация `month_bounds` (1..12, 1900..2999) → иначе 400 (`src/routes/calendar.rs:83-85, 188-204`) `[V]`;
- неизвестная `family` игнорируется → «Все» (`src/routes/calendar.rs:87-94`) `[V]`;
- `ensure_fresh` (см. 3.2) (`src/routes/calendar.rs:105`) `[V]`;
- `get_calendar_month`: эпизоды из `release_schedule` JOIN tracking (все статусы кроме `dropped`), премьеры из `media_items.aired_from`, dedup «эпизод побеждает премьеру», фильтр по family, ISO-недели, годовая секция `planned` без точной даты, счётчики для вкладок (`src/services/release_schedule.rs:398-646`) `[V]`;
- DTO: `CalendarMonthView { weeks: Vec<WeekGroup>, year_section, year_section_title, family_tabs, is_empty }`; `WeekGroup { label, events }`; `CalendarEvent { provider, external_id, media_type, title, poster_url, date, kind, family, canonical_key, is_past }`; `FamilyTab { key, label, count, href, active }` (`src/models/schedule.rs:65-270`) `[V]`.
- `FamilyTab.href` — готовый серверный URL (`/calendar?year=..&month=..&family=..`) (`src/services/release_schedule.rs:610-636`) `[V]`. Для SPA это надо заменить на данные, а не ссылки.

### 3.9 Статистика `/stats`
Нужны (`src/routes/stats.rs:69-139`) `[V]`:
- `StatsOverview { total_titles, completed_count, completion_rate, top_category, status_counts }` (`src/services/stats.rs:14-70`);
- `activity_by_day: HashMap<NaiveDate, i32>` за текущий календарный год (`src/services/stats.rs:72-100`);
- `progress: Vec<TitleProgress>` — **LIMIT 10**, `ORDER BY updated_at DESC`, процент считается только по `episodes` (`src/services/stats.rs:102-125`);
- `activity_calendar.html` — готовая HTML-разметка календаря активности (`src/utils/activity_calendar.rs`), а не данные `[V]`.
Готового JSON с «днями активности» нет — SPA нужен либо сырой map, либо пересчёт на клиенте `[V]`.

### 3.10 Настройки `/settings`
Читается строка: `username, email, telegram_chat_id, telegram_notifications_enabled, default_search_type` (`src/routes/settings.rs:61-96`) `[V]`.
Важно: `email_notifications` и `weekly_digest` в шаблоне **всегда false и нигде не сохраняются** (`src/routes/settings.rs:84-85` и далее во всех ветках; `ProfileForm` их не содержит, `src/routes/settings.rs:34-42`) `[V]`. В SPA эти тумблеры реализовывать нечего — бэкенда нет.
Смена пароля инвалидирует все прочие сессии (`src/routes/settings.rs:183-195`) `[V]`.
Удаление аккаунта не требует ни пароля, ни CSRF-токена (`src/routes/settings.rs:438-499`) `[V]`.

### 3.11 Админка `/admin`
`AdminQuery { q }`; поиск по `media_items` только для chapter-типов, `ILIKE` по 4 title-полям + `associated_titles`, `LIMIT 20`, `ORDER BY updated_at DESC` (`src/routes/admin.rs:117-190`) `[V]`.
`AdminChapterItem { provider, external_id, title, media_type, chapters, chapters_manual, source_label, bindings }` (`src/routes/admin.rs:53-63`) `[V]`.
Всё остальное — HTML-страница с сообщением/ошибкой, без JSON и без job-id `[V]`.

---

## 4. Auth / сессия

### 4.1 Cookie
- Имя: `session_id` (`src/utils/mod.rs:141-158`) `[V]`.
- Атрибуты: `Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=2592000` (30 дней) (`src/routes/auth.rs:100-104`) `[V]`.
- Значение — сырой UUID v4; в БД только `sha256` хеш (`src/services/auth.rs:17-21, 109-118`; миграция `017_sessions_token_hash_index.sql`) `[V]`.
- Удаление: `Max-Age=0` при logout и удалении аккаунта (`src/routes/home.rs:144-149; src/routes/settings.rs:489-493`) `[V]`.
- `Secure` всегда: при локальной разработке по `http://` (кроме localhost-исключений браузера) cookie может не сохраниться `[I]`.

### 4.2 Хранилище и срок
- Таблица `sessions`: `user_id, token_hash, device_name, user_agent, ip INET, expires_at, created_at, last_seen_at` (миграция `001_init.sql:16-26`) `[V]`.
- Срок: ровно 30 дней с логина (`src/services/auth.rs:110-111`), **без продления**: `last_seen_at` обновляется не чаще раза в 5 минут, но `expires_at` не сдвигается (`src/services/auth.rs:132-163`) `[V]`.
- Просроченная сессия удаляется при чтении (`src/services/auth.rs:153-166`), плюс общий sweep раз в 6 часов (`src/services/cleanup.rs:18-19, 55-62`) `[V]`.
- Смена пароля удаляет все сессии, кроме текущей (`src/services/auth.rs:185-202`) `[V]`.

### 4.3 CSRF
CSRF-защиты **нет**: ни токена в формах, ни проверки `Origin`/`Referer`, ни `X-Requested-With` (grep по `csrf` пуст; формы без hidden-токена) `[V]`.
Фактическая защита — только `SameSite=Lax` на cookie: cross-site POST не принесёт cookie `[V src/routes/auth.rs:103]`. Ограничения: `Lax` — site-scoped, поэтому POST с соседнего поддомена того же registrable domain пройдёт; любой same-site XSS тоже `[I]`.

### 4.4 Rate limiting
- Два независимых лимитера в памяти процесса: auth 10/мин/IP (`RATE_LIMIT_PER_MIN`, `src/main.rs:71-75`), search-fan-out 30/мин/IP (`SEARCH_RATE_LIMIT_PER_MIN`, `src/main.rs:80-84`) `[V]`.
- Ключ — `cf-connecting-ip` → левый `x-forwarded-for` → (нет fallback в middleware) `"unknown"` (`src/utils/mod.rs:182-225; src/middleware/rate_limit.rs:91`) `[V]`.
- Fixed window, in-memory `HashMap` (`src/middleware/rate_limit.rs:16-86`), значит лимит **на реплику**: в проде 2 реплики (`chart/values.yaml:11`) → эффективно 20/мин auth и 60/мин search `[I, из V]`.
- Под search-лимитером: `/search`, `/api/media/...`, `/api/manga/.../chapters` (`src/main.rs:95-105`) `[V]`. Прочие `/api/*` (эпизоды, TMDB, добавления) не лимитированы `[V]`.
- Заголовок `Retry-After` в секундах (`src/middleware/rate_limit.rs:95-100`) `[V]`.

### 4.5 Регистрация / логин / сброс
- Регистрация открыта всем; роль по умолчанию `user`; валидации пароля/email на регистрации нет (только уникальность в БД) (`src/routes/auth.rs:128-152; src/services/auth.rs:42-77; 001_init.sql:5-13`) `[V]`.
- Логин — по `username`, не по email (`src/services/auth.rs:79-96`) `[V]`.
- Ошибки логина: 401 + HTML с текстом `"Invalid credentials"` (англ.) (`src/routes/auth.rs:109-121`) `[V]`.
- Пароль: Argon2id по умолчанию, хеширование в `spawn_blocking` (`src/services/auth.rs:55-70`) `[V]`; минимум 6 символов проверяется только в смене пароля и сбросе (`src/routes/settings.rs:222-248; src/services/password_reset.rs:114-119`) `[V]`.
- Сброс: токен 1 час, одноразовый (`used_at`), хранится хешем, каналы email (Resend) или Telegram; при отсутствии каналов — 503 (`src/services/password_reset.rs:47-120; 014_password_reset.sql`) `[V]`.
- Анти-энумерация: ответ на forgot-password одинаков для существующего и несуществующего email (`tests/route_auth.rs:243-300`) `[V]`.

### 4.6 Роли
- `role` в БД: `user|admin|moderator` (`001_init.sql:10`) `[V]`.
- `admin`-роуты: `require_admin` = `admin || moderator`, иначе 303 на `/` (`src/routes/admin.rs:49-51, 206`) `[V]`.
- Других серверных проверок роли нет; `CurrentUser.role` кладётся в шаблон для скрытия ссылок (`src/middleware/auth.rs:18-24`) `[V]`.

---

## 5. Ошибки, редиректы и HTMX-специфика

### 5.1 Редиректы вместо кодов
- Нет сессии на любом protected-маршруте (включая `GET /api/...`) → **303 на `/login`**, а не 401 (`src/middleware/auth.rs:42-75`) `[V]`. Для fetch это означает: браузер сам сходит на `/login`, получит 200 HTML и клиент увидит HTML логина как «данные» `[I, из V]`.
- `HX-Redirect`, `HX-Location`, `HX-Refresh` сервер **не выставляет нигде** (grep пуст) `[V]`. HTMX-клиент следует обычному 303 и подставляет итоговый HTML в target `[I]`.
- `post_add_to_tracking` при `HX-Request: true` возвращает 200 + badge HTML + `HX-Trigger: {"trackingUpdated":true,"drawerAdded":true}`; иначе 303 на `redirect_to` с `flash=added|error` (`src/routes/tracking.rs:616-625, 760-787; src/utils/mod.rs:197-209`) `[V]`.

### 5.2 Flash-сообщения
Только query-параметр `?flash=` и рендер в шаблоне: `added|duplicate|error` на `/media/...` (`src/routes/media.rs:70-73, 340-349`), `added|error` на `/search` (`src/routes/search.rs:100-107`), `error` на `/tracking/manual` (`src/routes/tracking.rs:241-247`). Серверного flash-хранилища нет `[V]`.

### 5.3 HTMX-заголовки и события
Запрос:
- `HX-Request: true` обязателен для фрагмента `/tracking/partial` (иначе 303) (`src/routes/tracking.rs:1056`) `[V]`;
- `HX-Request: true` переключает `/calendar` на фрагмент (`src/routes/calendar.rs:97-117`) `[V]`;
- `HX-Request: true` переключает ответ `/tracking` (add) на badge (`src/routes/tracking.rs:618-622`) `[V]`.

Ответ (`HX-Trigger`), полный список:
| Событие | Где | Payload |
|---|---|---|
| `trackingUpdated` | `POST /tracking` (add), `/tracking/{id}/htmx`, `/tracking/{id}/htmx/delete` | `true` у add; у остальных — «голый» заголовок без detail `[V src/routes/tracking.rs:766-769, 996, 1042]` |
| `drawerAdded` | `POST /tracking` | `true` `[V src/routes/tracking.rs:766-769]` |
| `trackingError` | `POST /tracking` (ошибка) | `true` `[V src/routes/tracking.rs:780]` |
| `progressUpdated` | episode/chapter/tmdb toggles | `{maxWatched|maxRead, progress?, seasonNumber?, mediaId?}` `[V src/routes/media.rs:964-979; src/routes/tmdb_episodes.rs:253-264, 470-486]` |
| `episodesChanged` | episode/tmdb toggles | `{states:[[n,watched],...], seasonNumber?, mediaId?}` `[V src/routes/media.rs:970-977; src/routes/tmdb_episodes.rs:476-486]` |
| `chaptersChanged` | chapter toggle, bonus increment | `{states:[[n,read],...], mediaId?}` `[V src/routes/media.rs:1451-1459; src/routes/tracking.rs:922-940]` |
| `profileUpdated` | `/settings/profile/htmx` | `true` `[V src/routes/settings.rs:533]` |
| `passwordUpdated` | `/settings/password/htmx` | `true` `[V src/routes/settings.rs:669]` |

Out-of-band свопы: заголовок TMDB-сезона рендерится с `hx-swap-oob` (`templates/partials/_tmdb_season_header_oob.html`, `src/routes/tmdb_episodes.rs:31-37`) `[V]`.

### 5.4 «Тихие» ошибки
- `set_episode_watched`: нет `mal_id`, ошибка `set_watched`, ошибка подсчёта — **200 с пустым телом** (`src/routes/media.rs:856-880`) `[V]`.
- `set_chapter_read`: ошибка `set_read` — **200 пусто** (`src/routes/media.rs:1383-1390`) `[V]`.
- `post_tmdb_season_watched` / `set_tmdb_episode_watched`: ошибка — **200 пусто** (`src/routes/tmdb_episodes.rs:181-189, 347-355`) `[V]`.
- `post_update_tracking`: ошибка/пустые поля — 303 на `/tracking`, клиент не отличит успех от провала (`src/routes/tracking.rs:818-830`) `[V]`.
- `get_media_detail`/drawer «не найдено» — **200 + текст `Not found`** (`src/routes/media.rs:388, 564`) `[V]`.
- Календарь при ошибке БД отдаёт пустой месяц 200 (`src/routes/calendar.rs:107-115`) `[V]`.
- Админ-ошибки — 200 + HTML (`src/routes/admin.rs:445-474`) `[V]`.

---

## 6. Image pipeline

| | `/tmdb-image/{*path}` | `/src-image/{host}/{*path}` |
|---|---|---|
| Upstream | `https://image.tmdb.org/t/p/w500/{path}` (`src/routes/tmdb_image.rs:14`) | `https://{host}/{path}?{query}` (`src/routes/source_image.rs:43-48`) |
| Allowlist | только `image.tmdb.org` на каждом хопе (`src/routes/tmdb_image.rs:17-20`) | 8 хостов: webtoon-phinf.pstatic.net, image-comic.pstatic.net, dn-img-page.kakao.com, cdn-public.comici.jp, image-repository-cdn.tappytoon.com, cdn.wuxiaworld.com, cdn-image.alphapolis.co.jp, global-api.manga-up.com (`src/services/source_images.rs:18-31`) |
| Referer/UA | нет | Referer под host + Chrome UA (`src/routes/source_image.rs:50-67`) |
| Redirects | не следуются автоматически, ручной walk ≤4 хопов с ре-валидацией хоста (`src/services/image_proxy.rs:16-93`) | то же |
| Content-Type | из upstream | из upstream, если `image/*`, иначе по расширению (`src/routes/source_image.rs:88-98, 112-126`) |
| Размер | без явного лимита (буферизуется `bytes()`), `[I]` ограничен памятью/таймаутом | ≤ 8 MiB, иначе 502 (`src/routes/source_image.rs:21, 90-96`) |
| Cache | `public, immutable, max-age=604800` (`src/routes/tmdb_image.rs:36-39`) | `public, max-age=604800` (`src/routes/source_image.rs:24, 103-106`) |
| Auth | нет | нет |
| Коды | upstream status как есть; 502 на сбой (`src/routes/tmdb_image.rs:22-31`) | 400 неизвестный host; 502 сбой/too large; upstream non-success как есть (`src/routes/source_image.rs:31-35, 68-76, 82-96`) |

Что важно для canvas:
1. TMDB-постеры в БД уже относительные: `poster_url = /tmdb-image/{path}` (`src/services/external/tmdb.rs:107-109`) → same-origin, canvas не «пачкается» `[V]`.
2. Официальные источники: обложка переписывается на `/src-image/...`, если host в allowlist (`src/services/official_search.rs:78-88; src/services/source_images.rs:43-62`) `[V]`.
3. Shikimori и MangaUpdates отдают **абсолютные внешние URL** (`src/services/external/shikimori.rs:167-175; src/services/external/mangaupdates.rs:144-146`) `[V]`. Для `<img>` это работает (CSP `img-src ... https:`), но `drawImage`/`texImage2D` в canvas без CORS-заголовков upstream делает canvas tainted `[I, сильное следствие V]`. Нужен either новый same-origin прокси с allowlist для этих CDN, либо `crossOrigin` + CORS на стороне CDN (нет).
4. Своих CORS-заголовков прокси не ставят; для same-origin SPA это не нужно `[V]`.
5. CSP: `img-src 'self' data: https:` разрешает внешние картинки, `connect-src 'self'` — только same-origin fetch/XHR/WS (`src/middleware/security_headers.rs:26`) `[V]`.
6. CSP `script-src 'self' 'unsafe-inline' 'unsafe-eval'` — WASM-компиляция разрешена (`'unsafe-eval'`), но `worker-src` не задан и падает в `default-src 'self'` → same-origin воркеры разрешены `[V-lib]`. COOP/COEP **не выставляются** → `SharedArrayBuffer`/WASM-threads недоступны без добавления заголовков `[V, grep]`.

---

## 7. Данные и действия, полезные SPA: что уже есть и что HTML-only

### 7.1 Уже пригодно (есть данные, нет JSON-обёртки)
| Домен | Что есть | Формат сегодня | Что нужно SPA |
|---|---|---|---|
| Список трекинга | фильтры status/type/q, сортировка updated_at | full HTML + HTMX fragment (`/tracking`, `/tracking/partial`) | `GET /api/v1/tracking` + пагинация/сортировка |
| Одна запись | `TrackingEntryWithMedia` | HTML карточка (`/tracking/{id}/htmx`) | `GET/PATCH/DELETE /api/v1/tracking/{id}` |
| Изменение статуса/оценки/прогресса | `update_entry`, `increment`, `bonus_increment` | HTML + HX-Trigger | JSON-патч + возврат обновлённой записи |
| Добавление | `add_to_list` (upsert media+entry+activity) | form 46 полей → 303/HTML | `POST /api/v1/tracking` с DTO |
| Ручное добавление | 13 полей + проверки | form → 303 | `POST /api/v1/tracking/manual` |
| Карточка медиа | `CreateMediaItem` (все поля) | full HTML | `GET /api/v1/media/{p}/{id}` |
| Эпизоды аниме | список + watched + окно | HTML | `GET/PUT .../episodes` |
| Главы | список + read + bonus, шкала x100 | HTML | `GET/PUT .../chapters` |
| TMDB сезоны/эпизоды | сезоны, эпизоды, watched | HTML + OOB | `GET/PUT .../seasons` |
| DLC/дополнения игр | `AdditionRow` | HTML | `GET .../additions` |
| Поиск | каталог + live, 24/стр, is_tracked | full HTML | `GET /api/v1/search` |
| Календарь | `CalendarMonthView` (Serialize) | HTML/fragment | `GET /api/v1/calendar` |
| Статистика | `StatsOverview`, `TitleProgress`, activity map | full HTML (+ HTML-календарь) | `GET /api/v1/stats` |
| Настройки | профиль, telegram, смена пароля | full HTML / fragments | `GET/PATCH /api/v1/settings` |
| Админ | поиск ≤20, 7 действий | HTML страницы | JSON + job-id |
| Health | JSON | JSON | уже есть |

### 7.2 Только HTML, без данных
- Календарь активности в статистике: генерируется как HTML-строка (`src/routes/stats.rs:97-110; src/utils/activity_calendar.rs`) — SPA нужен `activity_by_day` (сейчас `HashMap<NaiveDate,i32>` уже есть в сервисе, `src/services/stats.rs:72-100`) `[V]`.
- Sidebar-счётчики и `role` — только через шаблон; отдельного JSON нет `[V]`.
- `FamilyTab.href` — серверные URL, не данные `[V]`.
- Прогресс-строка drawer (кнопки ±) — вычисляется на сервере `ProgressRow` (`src/routes/progress.rs`), SPA должен повторить правила `can_increment/can_decrement/bonus` `[V]`.

### 7.3 Чего нет вообще (и это не «сломано», а отсутствует)
- Никакого JSON API, OpenAPI, версионирования `[V]`.
- Нет ICS/Atom/RSS календаря: `get_calendar_month` — сервис, рендерится в HTML; поиск по `ics|webcal|rss` роутов не находит (совпадения подстроки в `metrics` не в счёт) `[V]`.
- Нет push/SSE/WebSocket: обновления только через HTMX-события или перезагрузку `[V]`.
- Нет ETag/If-None-Match на HTML/JSON; `Cache-Control` вообще не ставится на страницы `[V]`.
- Нет gzip/br: `tower-http` фичи `fs, trace, cors, timeout` без `compression` (`Cargo.toml:24`) `[V]`. WASM-бандл будет отдаваться несжатым, если прокси не сожмёт `[I]`.
- Нет `build_router()` для тестов `[V]`.

---

## 8. Тесты и CI: что покрыто и что нужно контрактному набору

### 8.1 Как поднимается БД
- `tests/common/mod.rs`: один Postgres 17-alpine контейнер на тестовый бинарь (`testcontainers`), шаблонная БД `tracker_template` с `pgcrypto` и всеми миграциями, затем `CREATE DATABASE ... TEMPLATE` на каждый тест (`tests/common/mod.rs:1-221`) `[V]`.
- Нужен работающий Docker daemon и CLI `docker` (харнесс вызывает `docker rm/ps`). Это **не** docker compose; запрет AGENTS.md на compose локально не блокирует, но Docker обязателен `[V tests/common/mod.rs:42-78; AGENTS.md]`.
- `AppState::new(...)` в тестах — с пустыми API-ключами; сеть в тестах не должна вызываться (календарь тест специально сеет `release_schedule`, чтобы `ensure_fresh` не пошёл в Shikimori) (`tests/route_degradation.rs:110-135`) `[V]`.
- Всего ~261 тест-функция (подсчёт по `#[tokio::test]` + `#[test]` в `tests/*.rs`) `[V]`.

### 8.2 Что реально покрыто (route-level)
| Файл | Покрытие |
|---|---|
| `tests/route_auth.rs` | register/login (303/401/400), anti-enumeration, reset (success/invalid/expired/one-time), 503 без каналов |
| `tests/route_security.rs` | 429 + Retry-After, security headers (CSP/XFO/Referrer/Permissions) |
| `tests/route_health.rs` | `/health` == `{"status":"ok"}` |
| `tests/route_degradation.rs` | `/search` без провайдеров 200; календарь пустой месяц 200; `month=13` 400; `/src-image` чужие хосты 400 |
| `tests/error_handling.rs` | `/tracking`, `/stats` → 500 при закрытом пуле |
| `tests/admin_chapter_management.rs` | GET `/admin?q=`, manual/reset/bind/unbind/refresh — 200 и персистентность; только роль admin |
| `tests/manual_media.rs`, `tests/manual_duplicates.rs`, `tests/official_add_binding.rs` | `/media/...` из БД, manual add, redirect+flash, дубли, self-binding официального источника |
| `tests/integration_test.rs` | auth service round-trip (register/login/get_session/logout) |
| Доменные | chapter/episode persistence, progress isolation, search catalog, release schedule, h12 транзакции, cleanup, миграции |

### 8.3 Пробелы (важно для контракта)
- Нет теста на `auth_middleware` (303 на `/login`, отсутствие cookie). Все route-тесты инжектят `Extension(CurrentUser)` в обход middleware (`tests/route_degradation.rs:29-45`, `tests/manual_media.rs:16-48`) `[V]`.
- Нет теста на не-admin доступ к `/admin/*` (только admin-кейс) `[V]`.
- Нет тестов на `/settings/*`, `/tracking/{id}` (update/delete), `/tracking/{id}/htmx`, `/calendar` HTMX-ветку, `/api/anime|manga|tmdb` контракт, `HX-Trigger` payload, content-type, пагинацию поиска, CSRF `[V]`.
- `tests/app_js_syntax.rs` — самодельный баланс скобок в `app.js` + проверка наличия интеграционных точек в шаблонах; не парсер JS `[V tests/app_js_syntax.rs:1-30]`.
- CI: `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`, `cargo audit` (2 игнора), `validate-k8s-yaml.py`, `helm lint/template` (`.github/workflows/main.yml:31-52`) `[V]`. Docker-build прогоняет `cargo test --release --lib` и `--test app_js_syntax` (`Dockerfile:31-33`) `[V]`.
- E2E/браузерных тестов нет `[V]`.

### 8.4 Что нужно контрактному набору SPA
1. Вынести сборку роутера из `main.rs` в `pub fn build_router(state, limiters) -> Router` (иначе тесты не воспроизводят middleware-порядок и 303-редиректы) `[I, из V]`.
2. Хелпер сессии: вставить `sessions`-строку с известным токеном (sha256) и ходить с `Cookie: session_id=...`; сейчас такого хелпера нет — все тесты обходят auth `[V]`.
3. Ассерты на: `Content-Type`, код (200/201/204/303/400/401/403/404/409/415/422/429), тело (JSON schema), `Set-Cookie`, `Location`, `HX-Trigger`, `Retry-After`.
4. Отдельный набор «redirect-to-login» для каждого `/api/*`, который SPA будет звать: сегодня это 303, после введения JSON API должно стать 401 `[I]`.
5. Фикстуры провайдеров уже есть в `tests/fixtures/*` (HTML/JSON официальных источников) — можно переиспользовать для детерминированных ответов `[V]`.
6. Ограничение AGENTS.md: не запускать docker compose; testcontainers допустим, но требует Docker; в CI self-hosted Docker есть `[V .github/workflows/main.yml:22]`.

---

## 9. Что нужно добавить: endpoint'ы, DTO, риски

### 9.1 Принципы
- Отдельный префикс `/api/v1` (не переиспользовать `/api/*`, там HTML-фрагменты).
- JSON in/out; ошибки в едином конверте `{error:{code,message,fields?}}`; 401 вместо 303, 403 вместо 303 на `/`.
- Cookie оставить `session_id` (same-origin), но добавить CSRF-заголовок (`X-CSRF-Token` double-submit) или проверку `Origin` + `Sec-Fetch-Site` `[I]`.
- Идемпотентность: `PUT` для toggle, `PATCH` для частичного обновления, `DELETE` 204.
- Версионирование контракта и `ETag` на списки/карточки.

### 9.2 Минимальный набор endpoint'ов
| Метод | Путь | Вход | Выход | Примечание |
|---|---|---|---|---|
| GET | `/api/v1/bootstrap` | — | `{user, counts, media_types, statuses, features:{admin,telegram}}` | заменяет sidebar-статистику на каждой странице |
| POST | `/api/v1/auth/login` | JSON `{username,password}` | 204 + `Set-Cookie` (или 200 `{user}`) | сохранить anti-enumeration и rate limit |
| POST | `/api/v1/auth/logout` | — | 204 | |
| GET | `/api/v1/me` | — | `UserDto` | 401 если нет сессии |
| GET | `/api/v1/tracking` | `status,type,q,page,per_page,sort` | `{items:[TrackingItem],page,per_page,total}` | нужен `COUNT(*)` или cursor; сейчас `COUNT` нет |
| GET | `/api/v1/tracking/{id}` | — | `TrackingItem` | 404 если чужая |
| POST | `/api/v1/tracking` | `{media: MediaInput, status}` | 201/200 `TrackingItem` | сейчас upsert меняет статус существующей записи — зафиксировать в контракте |
| PATCH | `/api/v1/tracking/{id}` | `{status?,rating?,progress?,increment?,bonus_increment?}` | `TrackingItem` + `progress_row` | 422 на невалидный status; сейчас валидирует только БД |
| DELETE | `/api/v1/tracking/{id}` | — | 204 | |
| POST | `/api/v1/tracking/manual` | `ManualInput` | 201 `TrackingItem` | |
| GET | `/api/v1/media/{provider}/{external_id}` | `media_type` (обязателен!) | `MediaCard` | не повторять дефолт `"movie"`; вынести resolve/enrich в отдельный POST/джобу |
| GET | `/api/v1/media/{provider}/{external_id}/episodes` | `offset,limit` | `{items:[Episode],progress,total}` | сейчас окно 5 и `all=true` |
| PUT | `/api/v1/media/{provider}/{external_id}/episodes/{n}` | `{watched}` | `{episode,progress}` | ошибки — 4xx/5xx, не 200 пусто |
| GET | `/api/v1/media/{provider}/{external_id}/chapters` | `bonus,offset,limit` | `{items:[Chapter],total,main_total,bonus_total}` | `chapter_number` в шкале x100 |
| PUT | `/api/v1/media/{provider}/{external_id}/chapters/{n}` | `{read}` | `{chapter,progress}` | описать bulk-семантику |
| GET | `/api/v1/media/{provider}/{external_id}/seasons` | — | `[Season]` | сейчас всегда живой TMDB |
| GET | `/api/v1/media/{provider}/{external_id}/seasons/{n}/episodes` | — | `[Episode]` | |
| PUT | `/api/v1/media/{provider}/{external_id}/seasons/{n}` | `{watched}` | `{season,progress}` | |
| PUT | `/api/v1/media/{provider}/{external_id}/seasons/{n}/episodes/{m}` | `{watched}` | `{episode,season,progress}` | |
| GET | `/api/v1/media/{provider}/{external_id}/additions` | — | `[Addition]` | |
| GET | `/api/v1/search` | `q,type,page,per_page` | `{items:[MediaSearchItem],page,total_pages}` | per_page ≤ 50; помнить про cap 200 в каталоге |
| GET | `/api/v1/calendar` | `year,month,family` | `{year,month,tabs:[{key,label,count}],weeks:[{label,events}],year_section,is_empty}` | без `href` |
| GET | `/api/v1/stats` | — | `{overview,status_counts,activity:[{date,count}],progress}` | activity — сырые дни, не HTML |
| GET | `/api/v1/settings` | — | `{username,email,default_search_type,telegram_chat_id,telegram_notifications_enabled}` | `email_notifications/weekly_digest` не обещать |
| PATCH | `/api/v1/settings` | `{username?,email?,default_search_type?}` | `SettingsDto` | |
| POST | `/api/v1/settings/password` | `{current,new}` | 204 | |
| POST | `/api/v1/settings/telegram` | `{chat_id}` | 204 | |
| POST | `/api/v1/settings/telegram/test` | — | 202 | |
| DELETE | `/api/v1/account` | `{password}` | 204 | добавить подтверждение паролем (сейчас нет) |
| GET | `/api/v1/admin/items` | `q` | `[AdminChapterItem]` | |
| POST | `/api/v1/admin/refresh-details` | `{media_type?,provider?,limit?}` | 202 `{job_id,total}` | сейчас fire-and-forget без id |
| POST | `/api/v1/admin/enrich-chapters` | `{provider?,external_id?}` | 202 `{job_id,total}` | |
| POST | `/api/v1/admin/chapters/{manual,reset,bind,unbind,refresh}` | как формы | `AdminChapterItem` | |
| GET | `/api/v1/jobs/{id}` | — | `{state,progress,result?}` | нужно для длинных админ-задач |

### 9.3 DTO (формы)
- `UserDto { id, username, email, role, default_search_type }` — все поля уже есть в `User` (`src/models/user.rs:6-17`) `[V]`.
- `TrackingItem { entry: {id,status,rating,progress,created_at,updated_at}, media: MediaSlim }` — `TrackingEntryWithMedia` уже `Serialize` (`src/models/tracking_entry.rs:10-27`) `[V]`.
- `MediaCard` = `CreateMediaItem` + `{is_tracked, tracking: {id,status,rating,progress}?, progress_row:{...}, chapter_counts:{main,bonus}, bonus_progress:{read,total}}` — сервер уже считает это в drawer (`src/routes/media.rs:452-521`) `[V]`.
- `MediaInput` = `AddToTrackingForm` без CSV: массивы как JSON-массивы (сейчас `authors=...join(",")` — ломается на значениях с запятой) `[V src/routes/tracking.rs:463-528]`.
- `Episode { episode_number, title_en?, title_ru?, title_jp?, air_date?, duration_minutes?, watched }` — `StoredEpisode` (`src/services/episodes.rs:10-20`) `[V]`.
- `Chapter { chapter_number, label?, display, volume?, title_en?, title_ru?, release_date?, read, is_bonus }` — `StoredChapter` + `formatted()` (`src/services/chapters.rs:10-45`) `[V]`.
- `Season { season_number, name, episode_count, watched_count, all_watched }` (`src/routes/tmdb_episodes.rs:11-17`) `[V]`.
- `CalendarDto` из `CalendarMonthView` (уже `Serialize` для `CalendarEvent`, `WeekGroup` — нет derive, но структура простая) (`src/models/schedule.rs:65-270`) `[V]`.
- `StatsDto` из `StatsOverview`, `TitleProgress`, `StatusCount` — уже `Serialize` (`src/models/stats.rs:1-29`) `[V]`.
- `ProgressRowDto { progress_display, total_display, unit, can_increment, can_decrement, bonus_read, bonus_total, can_increment_bonus, can_decrement_bonus, status_display }` (`src/routes/progress.rs:35-70`) `[V]`.

### 9.4 Риски
1. **Cookie/SameSite.** `SameSite=Lax` + `Secure` работает для same-origin SPA. Для dev-сервера на другом порту (`trunk serve :8080`) cookie не поедет: нужен reverse-proxy на тот же origin или `SameSite=None; Secure` + CORS с credentials (и тогда обязателен CSRF) `[V, src/routes/auth.rs:103]`.
2. **CSRF.** Сейчас отсутствует; при переходе на JSON API и/или `SameSite=None` обязателен. Иначе `DELETE /api/v1/account`, `POST /settings/delete-account`, `POST /tracking/{id}/delete` остаются CSRF-мишенями в пределах site `[V, I]`.
3. **Сессия не продлевается.** Фиксированные 30 дней; SPA с долгими сессиями упрётся в внезапный 401/303 на 30-й день. Нужен либо refresh, либо скользящее окно `[V src/services/auth.rs:110-163]`.
4. **Rate limit на реплику.** 2 пода → фактические лимиты удваиваются; при HPA (`chart/templates/hpa.yaml`) — больше. Нельзя строить клиент на предположении «30/мин на пользователя» `[V chart/values.yaml:11; src/middleware/rate_limit.rs:16-86]`.
5. **Долгие запросы.** `/search` (fan-out до 7 источников), drawer (resolve+enrich+chapter walk), add (fetch деталей + TMDB/RAWG/OpenLibrary backfill), `/calendar` и `/` (`ensure_fresh` → Shikimori). Бюджет: провайдерный HTTP-клиент 20 с на запрос (`src/services/external/mod.rs:52-62`), глобальный потолок 90 с (`src/main.rs:388-391`, комментарий там же — «below Cloudflare's 100 s» на `src/main.rs:387`). SPA нужен `AbortController`, скелетоны и, лучше, вынос этих операций в фоновые job'ы.
6. **Квоты провайдеров.** Wuxiaworld TOC-обход: до 100 страниц по 100 глав, батчами по 8 (`src/services/external/official_wuxiaworld.rs:30-43`) — один drawer может стоить десятки запросов. Официальный поиск — параллельно по всем источникам типа (`src/services/official_search.rs:1-70`). Нельзя делать «предзагрузку» карточек в списке `[V, I]`.
7. **Streaming.** Ни один эндпоинт не стримит; image-прокси буферизуют тело в память (8 MiB cap у `/src-image`), Range не поддерживается `[V]`. Для canvas-превью больших постеров это ок, для видео/аудио — нет.
8. **CORS/taint.** Внешние постеры Shikimori/MU нельзя рисовать в canvas без прокси; same-origin прокси есть только для TMDB и 8 официальных CDN `[V, I]`.
9. **WASM-инфраструктура.** Нет COOP/COEP (нет threads/SAB), нет compression, нет Cache-Control на `/static`, нет SPA-fallback (`ServeDir` без `index.html` fallback), `.wasm` MIME отдаётся `mime_guess` (обычно `application/wasm`) `[V, I]`. Dockerfile копирует только `static/` и `migrations/`, `.dockerignore` исключает `frontend/` — бандл надо класть в `static/` или менять Dockerfile `[V Dockerfile:36-43; .dockerignore:14]`.
10. **Пул БД.** 10 соединений на реплику по умолчанию, 2 реплики (`src/app_state.rs:43-52; chart/values.yaml:11`); SPA с параллельными запросами на каждый экран легко упрётся, если не батчить (`bootstrap` вместо 5 запросов) `[V, I]`.
11. **Совместимость URL.** SPA-роутер не сможет занять `/`, `/tracking`, `/search`, `/calendar`, `/stats`, `/settings`, `/admin`, `/media/:p/:id` — они уже серверные. Либо hash-routing, либо SPA на отдельном префиксе (`/app/*`) с fallback на `index.html` `[V src/main.rs:121-250]`.
12. **`/metrics` публичен.** При переносе на SPA-инфраструктуру не забыть закрыть (auth или отдельный listener) `[V src/main.rs:253-255, 397; k8s/ingress.yaml:9-13]`.

---

## 10. Неочевидная связка с server-rendered HTML (утечёт в клиент)

1. **`/api/*` — это HTML.** Клиент, который «по названию» ждёт JSON, получит HTML-фрагмент с 200. Переиспользовать эти пути под JSON нельзя без смены контракта `[V src/main.rs:95-160]`.
2. **303 вместо 401/403.** Любой fetch на protected-путь без сессии получит HTML логина после редиректа; обработчик `response.ok` будет true `[V src/middleware/auth.rs:42-75; V-lib axum]`.
3. **`media_type` по умолчанию `"movie"`.** Если клиент не передал тип, карточка/drawer ведут себя как фильм: не будет глав, бонусов, официального resolve `[V src/routes/media.rs:323, 398]`.
4. **Шкала глав x100 в URL.** `chapter_number` — целое `chapter*100` (1050 = 10.5); клиент обязан конвертировать, иначе отметит не ту главу `[V src/services/chapters.rs:41-60; templates/partials/_chapter_item.html:5]`.
5. **Bulk-семантика чекбоксов.** «Прочитано N» отмечает 1..N; «снять N» снимает N..max; прогресс пересчитывается как max `[V src/routes/media.rs:1361-1363; src/services/chapters.rs:453-455, 460-605]`. SPA не должен слать `read=true` на каждую главу.
6. **Прогресс-каскад.** `set_watched` пересчитывает `tracking_entries.progress = max(progress, max_watched)`; `update_entry(progress)` синхронизирует per-episode rows (снимает отметки выше прогресса) `[V src/routes/media.rs:882-917; src/services/tracking.rs:255-320]`. Любой PATCH прогресса меняет чекбоксы.
7. **TMDB-прогресс — сумма по сериалу.** `post_tmdb_season_watched` ставит прогресс = общее число просмотренных эпизодов всех сезонов, а не «прогресс сезона» `[V src/routes/tmdb_episodes.rs:193-205]`.
8. **`/tracking/partial` требует `HX-Request`.** Иначе 303. А `/api/media` — не требует. Разнобой придётся либо сохранять, либо унифицировать `[V src/routes/tracking.rs:1056; src/routes/media.rs:392]`.
9. **`/calendar` требует `HX-Request` для фрагмента** и при этом делает `ensure_fresh` (сеть+запись) `[V src/routes/calendar.rs:97-117, 105]`.
10. **Flash — только query-параметр.** Клиент должен сам удалять `flash` из URL и показывать toast; серверных flash-cookie нет `[V src/routes/tracking.rs:792-798; src/routes/media.rs:70-73]`.
11. **Формы настроек отвечают полной HTML-страницей.** `POST /settings/profile|password` — не redirect и не JSON, а целая страница; для SPA нужны только `*/htmx`-варианты (фрагмент) или новые JSON-ручки `[V src/routes/settings.rs:98-181, 197-436]`.
12. **Мёртвые тумблеры.** `email_notifications`/`weekly_digest` рендерятся, но не сохраняются; не переносить в SPA как «фичу» `[V src/routes/settings.rs:84-85, 137-138, ...]`.
13. **CSV-массивы в add-форме.** `authors`, `genres`, ... передаются строкой через запятую; значения с запятой ломаются. JSON-DTO должен быть массивами `[V src/routes/tracking.rs:463-528; templates/media_detail.html:167-181]`.
14. **`redirect_to` — часть контракта add.** Сервер санитизирует путь (`safe_redirect_path`) и добавляет `flash`; SPA должен либо присылать путь, либо получать 200/201 `[V src/routes/tracking.rs:616; src/utils/mod.rs:95-141]`.
15. **`paused` — статус-сирота.** В БД и `get_status_label` есть, в фильтрах списка и в чипах drawer нет `[V src/routes/tracking.rs:89-100, 284-299; src/models/media_item.rs:577-590]`.
16. **Роль и sidebar.** Видимость админки — шаблонная; серверная защита только на `/admin/*`. Если SPA покажет админку по `role`, это косметика, а не безопасность `[V templates/app_shell.html:45-56; src/routes/admin.rs:49-51]`.
17. **`/media/...` помечает `active_page="search"`** — мелочь, но показывает, что навигационное состояние сейчас серверное `[V src/routes/media.rs:350]`.
18. **Никакого `Vary`, ETag, Cache-Control на HTML.** Прокси/браузер ведут себя непредсказуемо; SPA-клиент не должен рассчитывать на кэш `[V, grep]`.

---

## 11. Краткий вердикт

- Сервер сегодня — **чистый server-rendered HTMX-монолит**: HTML + 303 + `HX-Trigger`. JSON есть только у `/health`.
- Для same-origin canvas-SPA технически достаточно cookie-сессии (SameSite=Lax), но контракт придётся строить заново: **~30 JSON-эндпоинтов** (см. 9.2), единый формат ошибок и 401 вместо 303.
- Самые дорогие риски: неявные мутации/сеть в GET (`/api/media`, `/calendar`, `/`), длинные запросы без job-модели, отсутствие CSRF при самой сильной операции (`delete-account` без пароля), фиксированная 30-дневная сессия, per-replica rate limit, canvas-taint от внешних постеров и полное отсутствие WASM-инфраструктуры (COOP/COEP, compression, SPA-fallback, кэш).
- Дешёвый первый шаг: `GET /api/v1/bootstrap` + `GET /api/v1/tracking` + `PATCH /api/v1/tracking/{id}` + `GET /api/v1/media/{p}/{id}` + `GET /api/v1/search`; всё остальное (календарь, статистика, настройки, админка) — вторым эшелоном.
