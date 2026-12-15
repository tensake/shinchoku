# REST API v1

The API uses JSON and HTTP Basic Auth with a UTF-8 username and credential. Clients of accounts enrolled in password-based encryption derive the credential locally as described in [Telemetry](/docs/telemetry). Send `Authorization: Basic <base64(username:password)>` on every authenticated request. Use HTTPS for any remote instance. API access is tied to the account whose credentials are supplied. The public profile endpoint is available without credentials when the owner enables sharing.

`curl -u learner` prompts for a password. To record two and a half hours of watching:

```sh
curl -u learner --json '{
  "metric": "watch_time",
  "amount": 2.5,
  "source": "miiru",
  "language": "ja",
  "occurred_at": "2026-11-16T13:00:00Z",
  "external_id": "watch-session-42"
}' https://learn.example.org/api/v1/logs
```

### Authentication, settings, and account management

All paths in the tables are relative to `/api/v1` unless otherwise specified.

| Method and path | Request and response |
| --- | --- |
| `GET /me` | Profile with UUID, username, display name, role, preferences, and `must_change_password` |
| `POST /me/password` | `{"current_password":"...","password":"..."}`. Returns 204. Use the temporary/recovery password in both Basic Auth and `current_password` during initial setup. |
| `GET /me/settings` | Current portable settings JSON |
| `PUT /me/settings` | Import a complete settings object. Returns the updated settings. |
| `GET /me/settings/export` | Portable settings JSON attachment |
| `PUT /me/sharing` | `{"public_share":true}` or `{"public_share":false}`. Returns the updated profile. |
| `GET /me/export` | ZIP of account data |
| `GET /public/{id}` | Public UUID, display name, dashboard language, and aggregate metrics for that language. Returns 404 if unavailable. |
| `GET /admin/users` | User profiles. Supports `max` and `offset`. |
| `POST /admin/users` | `{"username":"learner","display_name":"Learner","password":"temporary-password"}`. Returns the new profile with HTTP 201. |
| `GET /admin/users/{id}/stats` | User profile and metric totals. Supports the filters below. |
| `DELETE /admin/users/{id}` | Delete the learner's account and associated records. Returns 204. |

A settings object looks like `{"version":1,"display_name":"Learner","theme":"system","language":"ja","progress_preset":"tenset"}`. Supported themes are `system`, `light`, `dark`, `rose-pine`, `catppuccin`, `github`, `tokyo-night`, and `gruvbox`. Only identification and password replacement are available with temporary or recovery credentials.

### Client sync

Clients can opt in to storing JSON snapshots for the authenticated account. Client and category names are 1–32 characters and use lowercase ASCII letters, digits, hyphens, or underscores.

- `GET /sync/{client}` returns `latest_revision` and a `categories` object keyed by category name. Each category contains its `revision`, `updated_at`, and `payload`. Pass `?since=<latest_revision>` from the last pull to retrieve only categories changed after that revision. With no `since`, the response contains all categories for the client.
- `PUT /sync/{client}/{category}` replaces a snapshot and returns its `category`, `revision`, and `updated_at`. Send `{"expected_revision":0,"payload":{...}}` to create a category. To update it, use the revision of that category as `expected_revision`. A stale revision returns HTTP 409. Pull the latest state before deciding what to write next. Keep using the last pull's `latest_revision` as the pull cursor after a write.

The account can store up to 16 categories across all clients. Creating a category at the limit returns HTTP 409, and existing categories can still be updated. Request bodies and stored JSON payloads are each limited to 2 MiB.

### Metric definitions

| Key | Unit | Aggregation |
| --- | --- | --- |
| `vocabulary`, `kanji` | `count` | Sum of positive whole-number increments |
| `watch_time`, `read_time`, `listen_time`, `speak_time`, `write_time`, `study_time` | `hours` | Sum of positive decimal hours |
| `grammar` | `percentage` | Latest snapshot, from 0 through 100 |

`GET /metrics` lists definitions with `key`, `label`, `unit`, and `kind`. To register a custom metric, include `metric_unit` in the first event and optionally supply `metric_label`. For example, send this to `POST /logs`:

```json
{"metric":"lessons_completed","metric_unit":"count","metric_label":"Lessons completed","amount":1,"source":"my-app"}
```

Keys begin with a lowercase ASCII letter and may contain lowercase letters, digits, and underscores, up to 64 characters. Keys are scoped to an account. After registration, the source can omit the unit. Sending a different unit returns 409. The existing `POST /metrics` endpoint also supports preregistration. If a user removes a custom metric in Settings / Data, subsequent writes for that key return 403 until the user allows it again.

### Events

| Method and path | Request and response |
| --- | --- |
| `POST /logs` or `POST /add_log` | JSON event. Returns HTTP 201 and the event with its UUID. An identical retry with a matching source and external ID returns HTTP 200 and the stored event. |
| `GET /logs` or `GET /list_log` | Paginated event list. Response contains `logs`, `max`, `offset`, and nullable `next_offset`. |
| `GET /logs/{id}` or `GET /get_log?id={id}` | Read one event. |
| `PATCH /logs/{id}` or `PATCH /update_log?id={id}` | Change any of `metric`, `amount`, `language`, `occurred_at`, or `metadata`. Returns the updated event. Metadata is replaced as a unit. |
| `DELETE /logs/{id}` | Delete one event. Returns 204. |
| `DELETE /delete_log` or `POST /delete_log` | `{"id":"..."}` or `{"ids":["...","..."]}`. Deletes up to 200 events atomically and returns `{"deleted":2}` for two deleted events. Missing or inaccessible UUIDs fail the whole batch with 404. |

For a new event, provide `metric`, numeric `amount`, and `source`. Source keys accept 1 to 64 lowercase ASCII letters, digits, dots, underscores and hyphens. Event amounts have at most six decimal places. Count and hours amounts are capped at 1,000,000,000 per event. Optional `language` defaults to the account's current dashboard language and is normalized to lowercase. Optional `occurred_at` defaults to server time. Send RFC 3339 timestamps including a zone. The server stores times at microsecond precision and returns UTC values. Optional `metadata` is a JSON object of up to 16 KiB and defaults to `{}`.

Supply a stable `external_id` of 1 to 200 bytes for idempotent writes. The combination of account, source, and external ID is unique. Retry with the same payload. A different event body for the same key yields 409. Use the returned UUID to edit or delete. A deleted event releases its external ID. Event responses also include `created_at` and `updated_at`.

The event list defaults to `max=50&offset=0`. Allowed page sizes are 1 to 200. Events are ordered by occurrence time, newest first, with UUID as a tie-breaker. Filters are `metric`, `source`, `language`, `from` (inclusive UTC date), and `to` (exclusive UTC date). Send `YYYY-MM-DD` for dates.

Set `metadata.baseline` to the JSON boolean `true` when importing an existing count or number of hours. With no absolute checkpoint, opening imports contribute to cumulative totals. After a checkpoint, later opening imports establish a minimum total at their date, so previously counted learning does not get added twice. Set `metadata.checkpoint` to `true` to set an absolute count or number of hours for that metric and language at the event timestamp. Later additions increase that total. The dashboard's Daily activity chart includes changes from checkpoints and the net increase from opening imports that follow a checkpoint. Opening imports without a checkpoint stay out of Daily activity. For percentage metrics, Daily activity compares the latest snapshot of each day with the most recent snapshot before that day.

### Totals and series

`GET /metrics/totals` supports the same filters as the event list. It returns an array of metric definitions with `value` and matching event count `events`. Count and hours totals apply checkpoints and additions in each matching language, then sum the language totals. Count and hours metrics with no matching events return 0. Empty percentage metrics return `null`. A percentage total selects the latest matching event by occurrence time and UUID. Filters for `language` and `source` can isolate independent learning activities.

`GET /metrics/daily?metric=vocabulary&language=ja&from=2026-11-12&to=2026-11-19` returns `metric`, the date boundaries, and ordered `points` with `date` and `value`. The count and hours series includes additions and opening imports, and skips absolute checkpoints. Missing count and hours days yield 0. Missing percentage days yield `null`. Without dates the result covers the last seven UTC calendar days including today. The allowed span is 1 to 366 days.

`GET /metrics/history` accepts the same parameters. Count and hours points are running totals with checkpoints applied, including events before `from`. When present, `checkpoints` lists the latest checkpoint for each date and language in the range, with its `date`, `amount`, and `language`. Percentage points carry the latest known snapshot forward and remain `null` until a snapshot exists.

### Japanese progress

`GET /progress/presets` lists preset definitions, units, targets, weights, and event input keys. `GET /progress/japanese` uses Japanese (`ja`) event totals and the saved preset. Use `?preset=viiset` to override it. Clients with their own counters can supply every input directly, for example:

```text
GET /api/v1/progress/japanese?preset=tenset&vocabulary=7500&kanji=1068&grammar=40
```

`GET /api/japanese-progress` is a compatibility alias for the Anki add-on. For local Anki counts, set the add-on's server URL and credentials, then use that path. The compatibility endpoint defaults to `tenset` when the add-on supplies local counts. The response includes `percentage`, `preset`, `stage` (including titles and description), `totalStages`, `metrics`, and `_version_`.

| Preset | Inputs and targets | Weights |
| --- | --- | --- |
| `tenset` | 15,000 vocabulary, 2,136 kanji, 100% grammar | 82%, 11%, 7% |
| `viiset` | 10,000 vocabulary, 1,500 hours of immersion, 100 hours of output, 100% grammar | 45%, 40%, 10%, 5% |

When the latest Japanese `grammar` event from `miiru` is enabled, the saved
grammar total for progress comes from Miiru Grammar Trainer. The `viiset`
weights become 42% vocabulary, 38% immersion, 10% output and 10% grammar.
Send a Miiru grammar event with `metadata.enabled` set to `false` to return
to the latest non-Miiru grammar snapshot and the standard weights.

Each contribution equals its weight multiplied by the current amount divided by its target, with current capped at the target. The server rounds the weighted sum to two decimal places. Stages advance every three percentage points, with stage 34 starting at 99%. Viiset immersion sums watching, reading and listening hours. Output sums speaking and writing hours. Use one activity metric per timed session to avoid double-counting.

### Anki kanji maturity

`POST /api/v1/anki/kanji-maturity` replaces the account's current snapshot for the supplied collection and Japanese language. Send `collection_id` (a UUID), `language` (such as `ja`), `revision` (the `learning_data_revision` returned by `GET /api/v1/me`), and `intervals` (an object mapping each single kanji to its best interval in days). Use 0 for a card in learning or relearning. An empty object clears that collection's snapshot. The server returns 204 on success and 409 if private logs are enabled or the account's learning data revision changed.

### Client integration

The [Telemetry API](/docs/telemetry) records client activity, pauses, and mined terms alongside learning metrics.

- **Anki** can use the compatibility alias to calculate progress from local deck counters. To log events, emit one vocabulary or kanji increment when an item first meets your learning criterion, using a stable source ID based on the item's durable identity. Send grammar completion as a percentage snapshot.
- **Miiru** can send elapsed watching hours per finalized session. If mined cards are later counted by Anki, use a separate custom metric for mining activity so the same word is counted once toward vocabulary.
- Persist the event UUID or source external ID alongside local records. Use the UUID for subsequent edits and deletions and the external ID for retries.
- Handle 400/422 as invalid input, 401 as invalid credentials, 403 as an account setup or permission issue, 404 as an unavailable resource, 409 as a conflicting key, and 429 as rate limited. HTTP 429 includes `Retry-After` in seconds. Server errors can be retried with backoff and the same external ID.

Custom API errors use `{"error":"message"}`. Clients should handle HTTP status codes even when a proxy or request extractor returns a different error body.


## Watch Together

Shinchoku hosts Watch Together rooms for Miiru. Use HTTP Basic authentication with an active Shinchoku account, including the derived sign-in credential for accounts that use client encryption.

| Method | Path |
| --- | --- |
| GET | `/api/v1/watch-together/health` |
| GET, POST | `/api/v1/watch-together/rooms` |
| POST | `/api/v1/watch-together/rooms/{room_id}/join` |
| POST | `/api/v1/watch-together/rooms/{room_id}/sync` |
| POST | `/api/v1/watch-together/rooms/{room_id}/mined` |
| DELETE | `/api/v1/watch-together/rooms/{room_id}` |

Watch Together uses Shinchoku account authentication. Guests must join and supply the room PIN if enabled before syncing or sharing cards. A client ID identifies a participant within a room, and its Shinchoku account controls that participant.

Rooms are shared among active accounts on the same instance, expire when idle, and are cleared when Shinchoku restarts. Route all Watch Together requests to the same Shinchoku process when running behind a proxy. Allow request bodies of up to 32 MiB on the mined-card routes if you want to support large media attachments.

Each instance can host up to 64 active rooms, with up to 64 active participants per room including the host. Each room retains the newest mined-card events within a 200-event and 128 MiB cumulative payload limit.
