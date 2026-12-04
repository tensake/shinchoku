# Shinchoku

Shinchoku collects learning metrics and telemetry from tools such as Anki and miiru. It provides a web dashboard and a versioned API for recording events and querying learning totals. It also hosts Watch Together rooms for Miiru.

## Run locally

Use Rust 1.94 or newer and a PostgreSQL database. To start a local database with Docker:

```sh
docker run --name shinchoku-db -d \
  -p 127.0.0.1:5432:5432 \
  -e POSTGRES_USER=shinchoku \
  -e POSTGRES_PASSWORD=local-dev-password \
  -e POSTGRES_DB=shinchoku \
  -v shinchoku-db:/var/lib/postgresql/data postgres:17
```

Save this in `.env` in the repository root after PostgreSQL is ready:

```dotenv
DATABASE_URL=postgres://shinchoku:local-dev-password@127.0.0.1:5432/shinchoku
```

Run `cargo run --locked` from the repository root. An exported `DATABASE_URL` takes precedence over `.env`. Wait for the server to say it is listening, then open [Shinchoku](http://localhost:1040). On first startup, the server applies migrations and prints a randomly generated temporary password for `admin` to standard error. Sign in, replace the temporary password, then open **Administration** to provision learners.

- [Usage guide](docs/guide.md)
- [Server setup](docs/server.md)
- [REST API and integration guide](docs/api.md)
- [Telemetry API](docs/telemetry.md)
- All guides are available at [`/docs`](http://localhost:1040/docs) on the running server.

## Watch Together

In Miiru, configure your account under **Settings → Shinchoku**, then open **Settings → Watch together** and choose **Test Connection**. Users who want to watch together connect to the same Shinchoku server with their own accounts.

Room management and playback synchronization are built into Shinchoku. See the [Watch Together API](docs/api.md#watch-together) for the route prefixes and authentication.

## Test

```sh
export DATABASE_URL='postgres://shinchoku:local-dev-password@127.0.0.1:5432/shinchoku'
cargo test --locked
cargo test --locked -- --ignored
```

The Watch Together and ignored database tests require a disposable PostgreSQL instance with permission to create and drop test databases.

The interface uses [Lucide](https://lucide.dev/) icons under the terms in [assets/LUCIDE-LICENSE](assets/LUCIDE-LICENSE).

The Japanese wordmark uses a two-glyph subset of Zen Old Mincho Bold. See [assets/ZEN-OLD-MINCHO-LICENSE](assets/ZEN-OLD-MINCHO-LICENSE).

The Jōyō grid follows the [2010 index published by Japan’s Agency for Cultural Affairs](https://www.bunka.go.jp/kokugo_nihongo/sisaku/joho/joho/kijun/naikaku/kanji/joyokanjisakuin/index.html).

## Shared UI dependency

Cargo uses the checked-in Aikyatchi source at `vendor/aikyatchi` so this checkout builds with the chart changes before the upstream revision is published. The snapshot comes from revision `cba9b68` of [tensake/aikyatchi](https://github.com/tensake/aikyatchi). Once that revision is available upstream, remove the Aikyatchi source replacement from `.cargo/config.toml` and the snapshot from `vendor/` to use the pinned Git dependency directly.
