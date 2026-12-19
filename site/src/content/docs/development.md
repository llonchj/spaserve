---
title: Development
description: "Build, test and contribute to spaserve, and preview this documentation site locally with Astro."
---

## Running checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Tests cover template rendering, path decoding and traversal rejection, range
parsing, accept-encoding parsing, compression helpers and SPA route
classification.

## Watch mode

Set `SPASERVE_WATCH=true` (or pass `--watch true`) to watch the root directory
recursively with `notify`. Changes are debounced, templates are re-rendered and
swapped in place, and static responses get `Cache-Control: no-store` so the
browser always sees fresh files. Watch mode bypasses the in-memory cache;
static files are read from disk on every request.

## Editing this website

The documentation and landing page live in `site/` and are built with Astro and
Starlight:

```sh
cd site
npm install
npm run dev      # local preview at http://localhost:4321/spaserve/
npm run build    # production build into site/dist
```

Pushing changes under `site/` to `main` deploys the site to GitHub Pages via
`.github/workflows/pages.yml`.

## Architecture

```mermaid
flowchart LR
  Client[Browser] -->|HTTP :8080| App[Application listener]
  App --> Router[Router]
  Router --> Templates[Rendered templates in memory]
  Router --> Cache[In-memory file cache]
  Router --> Files[Static files under root]
  Router --> Fallback[SPA fallback]
  App -->|OTLP/HTTP| Collector[OpenTelemetry collector]
  Admin[Admin listener :9090] --> Live[GET /live]
  Admin --> Ready[GET /ready]
  Admin --> Metrics[GET /metrics]
  Watch[notify filesystem watcher] -->|reload| Templates
  Signal[SIGHUP / SIGTERM] --> Watch
  Signal --> App
  Signal --> Admin
```

- `config.rs` parses flags and environment variables.
- `cache.rs` implements the bounded in-memory file cache and background
  compression.
- `templates.rs` renders `.template` files.
- `server.rs` serves HTTP requests, spans and security checks.
- `admin.rs` serves live, ready and metrics.
- `metrics.rs` tracks counters and exposes Prometheus text.
- `telemetry.rs` sets up OpenTelemetry, propagation and logging.
- `watcher.rs` handles filesystem watch and reload.
- `main.rs` wires listeners, signals and graceful shutdown.
