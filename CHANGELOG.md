# Changelog

## 0.1.1 — 2026-12-15

- Added Linux packages for x86-64 and ARM64, a Dockerfile and an example local configuration.
- Added a dashboard tour and documented first sign-in, Watch Together setup and Miiru grammar weighting.
- Added CI for formatting, Clippy, PostgreSQL tests and Linux packaging. The default test suite now runs without a database.

Upgrading from 0.1.0 requires no database or configuration changes. Back up
PostgreSQL, replace the executable and restart the service.

## 0.1.0 — 2026-12-15

First tagged release with the dashboard, Anki and Miiru integrations, private
logs, Watch Together and a versioned REST API. Includes the
[server memory improvements](https://github.com/tensake/shinchoku/releases/tag/v0.1.0).
