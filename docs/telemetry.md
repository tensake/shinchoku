# Telemetry API

Telemetry records individual activity events. Each event belongs to an account and carries the client key that sent it. Use metrics for learning totals such as vocabulary size. A telemetry event can describe a pause, a mined term, or an activity interval without changing any learning metric.

## Endpoints

Use HTTP Basic Auth with the learner's credentials. Complete account setup before calling the API and use HTTPS for remote servers.

| Method | Path | Result |
| --- | --- | --- |
| POST | `/api/v1/telemetry` | Create an event. Returns 201 with the stored event, including `id` and `created_at`. |
| GET | `/api/v1/telemetry` | List matching events newest first. Returns `events`, `max`, `offset` and `next_offset`. |
| GET | `/api/v1/telemetry/summary` | Count and duration totals, plus grouped results for clients and resources. |
| GET | `/api/v1/telemetry/{id}` | Read an event by UUID. |
| DELETE | `/api/v1/telemetry/{id}` | Remove an event by UUID. Returns 204. |

The list and summary accept exact filters for `client`, `kind`, `language`, `resource_kind`, `resource_id`, and `resource_title`. `from` is inclusive and `to` is exclusive. Send UTC calendar dates as `YYYY-MM-DD`, for example `?client=miiru&from=2026-11-01&to=2026-12-01`.

The list defaults to 50 events, accepts `max` from 1 to 200 and `offset` from 0, and has no default date filter. The summary defaults to 30 UTC calendar days including today. When only `to` is provided, it looks back 30 days from that boundary. Each summary includes totals and up to 20 client groups and 20 resource groups, ordered by recorded activity duration and event count.

Telemetry is visible to the owning account and is included in its ZIP export as `telemetry.ndjson`. The public share and admin learning-stat routes omit telemetry. Other accounts receive 404 when trying to read or delete an event by UUID.

## Event fields

| Field | Meaning |
| --- | --- |
| `client` | Required. Stable client key such as `miiru` or `reader_app`. Use up to 64 lowercase ASCII letters, digits, dots, hyphens, or underscores. |
| `kind` | Required. Snake-case key up to 64 characters, beginning with a lowercase ASCII letter. |
| `occurred_at` | Required. RFC 3339 timestamp with a timezone. Use the event or interval start time. |
| `duration_ms` | Optional nonnegative elapsed duration in milliseconds, up to 604800000. Required for `pause` and `activity`. |
| `language` | Optional language tag. Defaults to the account's dashboard language. |
| `resource` | Optional object. `title` is required when the object is present. Optional fields are `id`, `kind`, and nonnegative `position_ms`. |
| `term` | Optional word or phrase, up to 200 characters. Required for `term_mined`. |
| `external_id` | Optional stable ID from your client, up to 200 characters. |
| `metadata` | Optional JSON object, up to 16 KiB. |

A resource can describe an episode, book, article, lesson, or other learning material. Use a title of up to 300 characters, a client-local identifier of up to 200 characters, and a snake-case resource kind if useful. Position is an optional offset in milliseconds. Analytics group resources by client, resource kind, and stable ID, falling back to title when no ID is sent. Keep IDs and resource kinds consistent across events for the same material.

## Recommended event kinds

- **`activity`** measures elapsed active learning time. Send a completed interval with a duration that excludes pauses. Emit non-overlapping intervals to avoid double-counting.
- **`pause`** measures a completed interruption. Record when the pause started, the amount of time spent paused, and where the learner was in the resource.
- **`term_mined`** records the actual word or phrase, timestamp, and optional resource context. Only send a term after the capture succeeds.
- **Custom kinds** support events such as `reference_lookup`, `exercise_completed`, or `bookmark_added`. They appear in the event log and event counts. Their durations are separate from the summary's `active_ms` and `paused_ms` totals.

The summary reports `event_count`, `active_ms`, `pause_count`, `paused_ms`, and `terms_mined`. For intervals spanning midnight, filters include the entire event based on its start date. Split intervals at midnight if you need exact per-day attribution.

## Examples

Send a pause after the player resumes. Enter the password when curl prompts for it.

```sh
curl -u learner --json '{
  "client": "miiru",
  "kind": "pause",
  "language": "ja",
  "occurred_at": "2026-11-18T20:15:04Z",
  "duration_ms": 5400,
  "resource": {
    "id": "series-42-episode-3",
    "kind": "episode",
    "title": "Example Series, episode 3",
    "position_ms": 480012
  },
  "external_id": "pause-108"
}' http://localhost:1040/api/v1/telemetry
```

Send a mined term using the same resource ID.

```json
{
  "client": "miiru",
  "kind": "term_mined",
  "language": "ja",
  "occurred_at": "2026-11-18T20:15:06Z",
  "resource": {
    "id": "series-42-episode-3",
    "kind": "episode",
    "title": "Example Series, episode 3",
    "position_ms": 480012
  },
  "term": "進捗",
  "external_id": "mined-980"
}
```

A reading client can report active time with the same contract.

```json
{
  "client": "reader_app",
  "kind": "activity",
  "occurred_at": "2026-11-18T21:00:00Z",
  "duration_ms": 1200000,
  "resource": {"id": "book-89", "kind": "book", "title": "Example Book"},
  "external_id": "reading-session-55"
}
```

Send the same `external_id` and payload when retrying after a timeout. Identical retries return 200 with the existing UUID. A different payload with the same account, client, and external ID returns 409. Keep IDs stable across retries and include an explicit `language` when the activity's language differs from the account preference.

Share only what the learner expects to see in their dashboard and data export. Resource IDs can be opaque. Titles and terms are enough for most analyses. Keep tokens, local paths, and unnecessary personal content out of metadata.

## Miiru anime immersion

**Telemetry → Anime immersion** shows completed watches, weekly and monthly free-flow viewing, vocabulary and pause trends by anime, kanji exposure, speech markers, attributed dialogue, and mining by local hour. **Learning data** shows vocabulary and kanji milestones for JLPT study alongside forecasts for specific metric targets.

Miiru sends the following versioned metadata. Use the exact `anime_key`, `session_id`, and `genre` filters on telemetry list and summary. These filters match events carrying the corresponding fields.

| Event | Metadata |
| --- | --- |
| `episode_started`, `episode_finished` | Shared `session_id`, `anime_key`, `anime_title`, `episode_key`, optional season/episode and AniList ID/genres, media duration in milliseconds, local start hour, and playback settings at the boundary. The finish also includes observed playback speed durations, subtitle counts and matched voice-actor dialogue time. |
| `episode_terms`, `episode_kanji` | The same session and episode keys, plus a chunk of exact token or character occurrence counts in `counts`. Send each chunk once with its own stable external ID. |
| `term_mined` | Term in the top-level field. Metadata can include anime, sentence, exact source URL and local capture hour. |
| `anki_retention` | Episode key, remembered answers and total graded review answers after the card was mined. Analytics use the latest snapshot for each episode. |

**Telemetry → Mined words** and `GET /api/v1/telemetry/mined` support pagination via `max` and `offset`. Pass `q` to search terms or sentences by substring. A query starting with `http://` or `https://` matches the stored source URL exactly. Encounter counts use exact subtitle tokens from later completed watches of other titles, so inflections and multi-word phrases can have incomplete coverage.

Free-flow measures the share of viewed subtitle cues completed without a pause, rewind or mining action. It measures viewing behaviour. Rewatch numbers count completed sessions for the same episode key. Cast time uses the watched portion of speaker-labelled subtitle cues matched to unambiguous Japanese cast credits and is adjusted for playback speed. Speech style counts are ending-pattern matches.

## Recaps and leaderboard

`GET /api/v1/reports/recap` returns the signed-in learner's aggregate activity for `period=day|week|month|year`. Periods use UTC and weeks start on Monday. `GET /api/v1/reports/leaderboard` uses the same period names and accepts `metric`, for example `mined_words` or `study_time:hours`. Participation is off by default and can be changed on the Shinchoku Leaderboard page.

`POST /api/v1/ingest` accepts up to 32 uploads using `{"type":"metric|telemetry|private","data":{...}}` per item. The ordered `statuses` array acknowledges individual items. Keep external IDs stable across retries.

## Log encryption

Enable **Encrypt new logs** under **Settings → Data** and choose a new account password. Update Miiru and the Anki add-on to use it. The browser and both clients encrypt metric and telemetry records before they upload them. Existing entries keep their original format after either toggle. If you previously used a standalone encryption key, enter it once during setup to preserve access to your entries.

Sign in to Shinchoku as usual to read encrypted entries in **Learning data**. Change your account password under **Settings → Data** to keep access to existing entries. Keep a strong password somewhere safe. The server cannot recover the encryption key if you forget it. Client sign-in stays password-derived after you disable encryption, so previously encrypted records remain readable on your devices.

Server-side reports, search, public totals, and leaderboards use readable records. A server operator can still see account identifiers, upload timing, and ciphertext sizes. The web app and its origin must be trusted to deliver the genuine client code. Backups include the encrypted records in `private-logs.ndjson`. Keep the database credentials metadata with your encrypted records when migrating the instance.

The authenticated `POST /api/v1/private-logs` accepts an envelope with `version` set to 1, a stable opaque `external_id`, a base64 `nonce` of 12 bytes, and base64 `ciphertext` including the 16-byte AES-256-GCM tag. Associated data is UTF-8 `shinchoku-private-v1:<external_id>`. The application stores the envelope without the key.

Updated clients first call `GET /api/v1/credentials?username=...` without Basic Auth. For a password-enrolled account it returns a base64-encoded 16-byte `salt`. Derive a 32-byte root with PBKDF2-HMAC-SHA256 (600,000 iterations) over the UTF-8 password. HMAC-SHA256 of `shinchoku-sign-in-v1` under the root yields the lowercase hex Basic credential, prefixed with `sk1.`. HMAC-SHA256 of `shinchoku-key-wrapping-v1` yields the AES-256-GCM wrapping key. Call `GET /api/v1/credentials/unlock` with the derived Basic credential to retrieve `salt`, `nonce`, `ciphertext`, and `enabled`. The wrapping associated data is UTF-8 `shinchoku-log-key-v1:<salt>`, including the padded base64 salt. Unwrapping returns the stable 32-byte log key. A null salt indicates legacy sign-in. Password-authenticated clients should send records as ciphertext only when `enabled` is true.
