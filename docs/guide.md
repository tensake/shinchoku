# Using Shinchoku

Sign in with the username and temporary password issued by your administrator. Choose a new password on the first sign-in. The dashboard shows totals for your selected language, new daily activity over the last seven days, and recent events. Choose a metric directly on the chart. The daily chart includes additions and the changes recorded by checkpoints. Opening imports show a change when there is an earlier checkpoint to compare against. For percentage metrics, the chart shows the change from the latest earlier day's snapshot.

Daily activity bars grow together when the chart enters view. Hover or focus the chart and use the arrow keys to follow a day. Nonzero values appear inside the bars or beside very short bars. Hover over an empty day to inspect its value. Open **View chart data** for the full list.

**Learning data** opens with a cumulative progress chart for your dashboard language. It defaults to vocabulary and the last 90 days. Choose another metric or time range above the chart. Checkpoints are marked on the chart, with the latest one shown below it. The event log below can be filtered by metric, source, language, and UTC date.

The **Kanji grid** at the bottom of Learning data shows all 2,136 Jōyō kanji in the official order. Sync Japanese vocabulary or kanji decks with the Shinchoku Anki add-on to color the grid. Each character uses its longest current review interval from either deck type. The counters show the share of Jōyō kanji studied and the share with an interval of at least 21 days. Sort by maturity, include studied kanji outside the Jōyō list, or save a PNG of the displayed grid and its statistics.

**Entries** lets you add a dated entry to any existing metric. Enter the date and time in UTC. Choose **Set total** when you know the total at that date. For example, a checkpoint of 2,000 vocabulary followed by five new words gives a total of 2,005. Choose **Add activity** to log an increase. Percentage entries record a snapshot at the time you enter.

Open **Metric schedules** under Entries to repeat an activity or percentage snapshot. Choose a daily repeat, multiple weekdays, a date every month, or a weekday such as the first Friday or last Sunday. Set the start date, local time, and time zone. Months without the selected date or weekday occurrence are skipped. The server catches up on due entries after downtime, and pausing skips occurrences until you resume. Deleting a schedule keeps its past entries.

Enabling private logs pauses metric schedules and stops new kanji maturity uploads. Existing kanji maturity remains visible to your account. After disabling private logs, resume schedules you want to run and sync Anki to refresh the grid.

The **Browse entries** section lets you search by amount, note, or entry ID, and filter by metric, source, language, and date. Use source `manual` to find entries you entered yourself. Select the trash icon on a row. It changes to a check mark for five seconds. Select the check mark to delete the entry. Totals and charts are recalculated from the remaining entries.

Sources register custom metrics when they first log an event. Under **Settings / Data**, you can remove a custom metric and its event history. Sources can recreate the metric when you allow logging again.

Use **Settings** to change your display name, dashboard language, Japanese progress preset, theme, or password. Your account UUID stays the same when your preferences change. Use `und` as the language tag for learning activity without a specific language.

Public sharing is off by default. When enabled, anyone with `/share/{account_uuid}` can see your display name, dashboard language, and metric totals for that language, including custom metric labels. Disable sharing to withdraw the link. Account administrators can inspect private learning statistics.

### Telemetry

Open **Telemetry** to see recorded active time, pauses, and mined terms. Filter by client, event kind, language, or UTC date. Choose a client or resource for a narrower view and an event to see its details. Sources can send events using the [Telemetry API](/docs/telemetry).

## Backups

**Settings / Backup** exports and imports a versioned JSON file with display name, theme, language, and progress preset. Public sharing is managed separately on the Public sharing tab.

**Settings / Data** also offers a ZIP export, a password-confirmed data reset, and account deletion for learner accounts. Resetting data keeps the account and preferences. Account deletion ends all sessions.

The account ZIP contains:

| File | Contents |
| --- | --- |
| `account.json` | Profile, account UUID, role, sharing status, and account creation date |
| `settings.json` | Importable preferences |
| `metrics.json` | Standard and custom metric definitions |
| `removed-metrics.json` | Custom metric keys blocked from being recreated |
| `events.ndjson` | One JSON event per line, including timestamps, metadata, IDs, and source references |
| `telemetry.ndjson` | Client activity events, including resource context and optional metadata |
| `sessions.json` | Creation and expiration dates for the account's retained sessions |

Credential hashes, session secrets, and infrastructure rate-limit records are operational security data and are excluded. ZIP files may contain private source metadata. The account export supports data portability. Operators are responsible for their own privacy notice, retention policy, and backups.
