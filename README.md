<p align="center">
  <img src="docs/images/mark.png" width="84" alt="進捗">
</p>
<h1 align="center">Shinchoku</h1>
<p align="center">
  <strong>See how your daily study adds up.</strong><br>
  A self-hosted language learning dashboard for Anki, Miiru and your own tools.
</p>
<p align="center">
  <a href="https://github.com/tensake/shinchoku/releases/latest">Download</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="docs/server.md">Server setup</a> ·
  <a href="docs/api.md">REST API</a>
</p>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/dashboard.png">
  <img src="docs/images/showcase.gif" width="100%" alt="Shinchoku switches from new vocabulary to hours watched, then shows the Jōyō kanji grid colored by Anki review interval.">
</picture>

How many new words did you learn this week? Which kanji are sticking?
Shinchoku puts Anki reviews, time spent watching in Miiru and study sessions
you log by hand on the same timeline.

- **Compare days or months.** Switch metrics on the weekly chart or follow
  a running total from your first import.
- **Explore all 2,136 Jōyō kanji.** Color each character by its longest
  Anki review interval, sort by maturity and save the grid as a PNG.
- **Study together.** Give each learner an account on your server and
  join a Watch Together room in Miiru.

## Quick start

Download the [Linux archive](https://github.com/tensake/shinchoku/releases/latest)
for your CPU and extract it. From the extracted directory, point Shinchoku at
an empty PostgreSQL database you own:

```sh
export DATABASE_URL='postgres://user:password@127.0.0.1:5432/shinchoku'
./shinchoku
```

Need a database? [Start PostgreSQL with Docker](docs/server.md#local-setup).
To build from source, use Rust 1.94+ and run `cargo run --locked` instead.

Open **[localhost:1040](http://localhost:1040)**. Sign in as `admin` with the
temporary password printed on first startup. Change it, create a learner in
**Administration**, then sign in as that learner and log your first session
under **Entries → Add activity**.

---

[Telemetry API](docs/telemetry.md) · [Changelog](CHANGELOG.md) ·
[GPL-3.0](LICENSE) · [Credits](docs/credits.md)
