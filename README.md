# spaserve

[![CI](https://github.com/llonchj/spaserve/actions/workflows/ci.yml/badge.svg)](https://github.com/llonchj/spaserve/actions/workflows/ci.yml)
[![Docker Image](https://img.shields.io/badge/ghcr.io-llonchj%2Fspaserve-blue?logo=docker)](https://github.com/llonchj/spaserve/pkgs/container/spaserve)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A tiny static server for single-page applications: SPA fallback, real 404s for missing assets, runtime env templating, filesystem watch for development, full OpenTelemetry support, a private admin port and graceful shutdown, packaged as a ~5 MB scratch container.

It exists so a frontend can be served from a minimal, self-contained Rust binary instead of configuring a general-purpose web server, while still supporting the deployment patterns an SPA needs: embedded same-origin mode, a separate container with runtime-injected configuration, or running behind nginx, Caddy, Traefik and CDNs.

Documentation, guides and integration examples are at <https://llonchj.github.io/spaserve/>.

## Features

- SPA fallback for client routes and real `404` responses for missing assets (`assets/`, `_app/`, `static/` and any path with an extension).
- Runtime env templating: `config.js.template` becomes `/config.js` with `${VAR}` and `${VAR:-default}` replaced from the process environment at startup or when the file changes.
- Development mode (`SPASERVE_WATCH=true`): recursive filesystem watch re-renders templates on change and disables caching.
- Static file serving with `ETag`, `Last-Modified`, conditional `304`, single-range `206`, `HEAD`, `Accept-Ranges` and MIME detection.
- In-memory file cache (enabled by default, disable behind a CDN/caching proxy): first request loads the file, reuses precompressed `.br`/`.gz` siblings when present, and compresses missing variants in the background so requests never block on compression.
- gzip and brotli response compression (on the fly when the cache is disabled or a file is over budget).
- OpenTelemetry traces, metrics and logs over OTLP/HTTP, W3C `traceparent` continuation and a `trace-id` response header.
- Separate admin listener with `/live`, `/ready` and `/metrics` (Prometheus text format).
- Graceful shutdown on `SIGTERM`/`SIGINT` and graceful template reload on `SIGHUP`.
- Path traversal protection, dotfile denial and symlink escape prevention.
- Static musl binary in a `scratch` image; no shell, no libc, no package manager.

## Quick start

```sh
# Run against a built SPA directory.
cargo run --release -- --root ./public

# Or serve the bundled example.
cargo run --release -- --root ./examples/public --watch true
```

Open <http://localhost:8080>. Admin endpoints are on <http://127.0.0.1:9090/live>, `/ready` and `/metrics`.

With Docker:

```sh
docker build -t spaserve .
docker run --rm -p 8080:8080 -p 127.0.0.1:9090:9090 -v "$PWD/public:/srv:ro" spaserve
```

## Runtime configuration templates

Any file in the root ending in `.template` is rendered in memory and served at the path without the suffix. For example `config.js.template` is served at `/config.js`.

```js
// config.js.template
window.__CONFIG__ = {
  apiUrl: "${API_URL:-/api}",
};
```

Placeholders use `${VAR}` or `${VAR:-default}`. A missing variable without a default fails startup (and fails a reload, keeping the previous templates). Rendered templates are served with `Cache-Control: no-store`. Templates are re-rendered at startup, on `SIGHUP`, and on every change when watch mode is enabled. Values are sent to the browser, so never put secrets in them.

A frontend reads the config at startup and falls back to same-origin defaults when it is absent:

```ts
const apiUrl =
  (typeof window !== "undefined" && (window as any).__CONFIG__?.apiUrl) ||
  "/api";
```

In development servers such as Vite or SvelteKit, `config.js.template` is not
rendered, so `window.__CONFIG__` is undefined and the `/api` fallback is used.
No dev stub or plugin is required; see the [getting started guide](https://llonchj.github.io/spaserve/getting-started/).

## Development mode

Set `SPASERVE_WATCH=true` (or pass `--watch true`) to watch the root directory recursively with `notify`. Changes are debounced, templates are re-rendered and swapped in place, and static responses get `Cache-Control: no-store` so the browser always sees fresh files. Static files are read from disk on every request, so non-template assets are always current without a reload.

## In-memory cache

When `SPASERVE_MEMORY_CACHE=true` (default) and watch mode is off, the first request for a static path loads the file into memory and caches the route, metadata and response headers. Subsequent requests do no filesystem or compression work: they look up the cached entry and select an encoding variant from `Accept-Encoding`.

- Precompressed siblings (`app.js.br`, `app.js.gz`) are loaded alongside the file when they exist and are at least as new as the original, and are served immediately.
- Without precompressed siblings, the first request is served uncompressed (identity) and gzip/brotli compression runs in a background task; later requests get the compressed variants. Requests never wait for compression.
- Compressed variants are only served when smaller than the original; `Vary: Accept-Encoding` is set on compressible responses.
- Memory use is bounded by `SPASERVE_MEMORY_CACHE_MAX_MB` (default 256 MiB; `0` means unlimited). Files that do not fit are served from disk with on-the-fly compression as before.
- Watch mode bypasses the cache so edits are always visible. `SIGHUP` clears the cache together with reloading templates.
- Set `SPASERVE_MEMORY_CACHE=false` when a CDN or caching proxy already fronts the service and memory is better spent elsewhere.

## HTTP behavior

| Request | Response |
| --- | --- |
| `GET /` | Root `index.html` (`SPASERVE_INDEX`). |
| `GET /some/route` with `Accept: text/html` | SPA fallback `index.html` (`SPASERVE_FALLBACK`) if present, otherwise the file on disk or `404`. |
| `GET /missing.js`, `/assets/*`, `/_app/*`, `/static/*` | `404` (never the SPA fallback). |
| `GET /config.js` when `config.js.template` exists | Rendered template, `Cache-Control: no-store`. |
| `HEAD` | Same headers as `GET`, empty body. |
| `Range: bytes=0-99` | `206 Partial Content`, or `416` when unsatisfiable, or ignored for multi-range. |
| `If-None-Match` / `If-Modified-Since` | `304 Not Modified` when unchanged. |
| `Accept-Encoding: gzip` or `br` | Compressed body when enabled (`SPASERVE_COMPRESSION=true`). |
| Methods other than `GET`/`HEAD` | `405 Method Not Allowed` with `Allow: GET, HEAD`. |
| Path containing `..`, dotfiles, `%00`, backslashes or a symlink escaping root | `404`. |

HTML responses use `Cache-Control: no-cache`; other static assets use `SPASERVE_CACHE_CONTROL` (default `public, max-age=3600`); watch mode uses `no-store`. Range responses are sent with `Content-Encoding: identity`. Directory requests return the index file; directory listing is intentionally not implemented.

## CLI reference

Every flag also has an environment variable.

| Flag | Environment variable | Default | Description |
| --- | --- | --- | --- |
| `--root` | `SPASERVE_ROOT` | `./public` | Directory containing the built SPA. |
| `--addr` | `SPASERVE_ADDR` | `0.0.0.0:8080` | HTTP listen address. |
| `--admin-addr` | `SPASERVE_ADMIN_ADDR` | `127.0.0.1:9090` | Admin listen address. Bind `0.0.0.0:9090` to expose admin endpoints on a private container network. |
| `--index` | `SPASERVE_INDEX` | `index.html` | Index file for directory requests. |
| `--fallback` | `SPASERVE_FALLBACK` | `index.html` | SPA fallback file; empty string disables fallback. |
| `--cache-control` | `SPASERVE_CACHE_CONTROL` | `public, max-age=3600` | Cache-Control for static non-HTML assets. |
| `--compression` | `SPASERVE_COMPRESSION` | `true` | Enable gzip and brotli compression. |
| `--memory-cache` | `SPASERVE_MEMORY_CACHE` | `true` | Cache static files and compressed variants in memory. |
| `--memory-cache-max-mb` | `SPASERVE_MEMORY_CACHE_MAX_MB` | `256` | Memory budget for the in-memory file cache in MiB; `0` means unlimited. |
| `--watch` | `SPASERVE_WATCH` | `false` | Watch root for changes and re-render templates. |
| `--graceful-timeout` | `SPASERVE_GRACEFUL_TIMEOUT` | `10` | Seconds to wait for in-flight requests on shutdown. |
| `--log-format` | `SPASERVE_LOG_FORMAT` | `text` | `text` or `json` logs on stderr. |

Log level is controlled by `RUST_LOG` (default `info`).

## Admin endpoints

The admin listener is separate from the application listener and can stay on a private network.

- `GET /live` returns `200 ok` while the process is running.
- `GET /ready` returns `200 ready` after listeners are bound and `503 not ready` once shutdown begins.
- `GET /metrics` returns Prometheus text exposition with request counts by status class, bytes served, cache hits/misses, template reloads and errors, watch events, readiness and uptime.

## OpenTelemetry

Exporters activate automatically when `OTEL_EXPORTER_OTLP_ENDPOINT` (or a signal-specific endpoint such as `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`) is set. Export uses OTLP/HTTP with rustls. `OTEL_SDK_DISABLED=true` disables exporters while keeping trace ids and structured logs.

| Variable | Purpose |
| --- | --- |
| `OTEL_SERVICE_NAME` | Service name resource attribute (default `spaserve`). |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | Base OTLP/HTTP endpoint, e.g. `http://collector:4318`. |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`, `_METRICS_ENDPOINT`, `_LOGS_ENDPOINT` | Signal-specific endpoints. |
| `OTEL_TRACES_SAMPLER` | `always_on`, `always_off`, `traceidratio`, `parentbased_always_on` (default), `parentbased_always_off`, `parentbased_traceidratio`. |
| `OTEL_TRACES_SAMPLER_ARG` | Ratio for `traceidratio` samplers. |
| `OTEL_SDK_DISABLED` | `true` disables OTLP export. |

Each request creates an `http.server` span that continues an incoming W3C `traceparent`; the response carries the active trace id in the `trace-id` header (`<32 hex chars>`). Logs are written as JSON or text and include `trace_id` on request logs; when a logger exporter is configured, tracing events are also bridged to OTLP logs. Counters are exported through the OpenTelemetry meter provider and mirrored on `/metrics`. Standard OTLP headers and timeout variables (`OTEL_EXPORTER_OTLP_HEADERS`, `OTEL_EXPORTER_OTLP_TIMEOUT`, etc.) are honored by the OpenTelemetry SDK.

## Signals and graceful operation

- `SIGTERM` / `SIGINT`: mark `/ready` as failing, stop accepting connections, drain in-flight requests up to `SPASERVE_GRACEFUL_TIMEOUT` seconds, flush OpenTelemetry providers and exit.
- `SIGHUP`: reload and re-render templates from the current environment, clear the in-memory static cache, and swap templates in place without dropping listeners or connections. On template error the previous templates stay active and the reload error counter increments.

Because `spaserve` is the container entrypoint, Docker sends `SIGTERM` directly to it and shutdown is graceful (`STOPSIGNAL SIGTERM`).

## Docker

```sh
docker build -t spaserve .
docker run --rm -p 8080:8080 -p 127.0.0.1:9090:9090 \
  -e API_URL=https://api.example.com \
  -v "$PWD/public:/srv:ro" \
  spaserve
```

The runtime image is `scratch` plus the static binary and CA certificates. The binary is built on Alpine with the static musl target and stripped, producing a single-digit-megabyte image. Build multi-platform images with Buildx:

```sh
docker buildx build --platform linux/amd64,linux/arm64 -t spaserve:dev --load .
```

## Serving a frontend with spaserve

Use the spaserve image as the final stage of a frontend build. Copy the built static directory to `/srv` and add a `config.js.template` for runtime configuration:

```dockerfile
# Stage 1: build the SPA (example uses Deno + SvelteKit).
FROM denoland/deno:alpine AS web
WORKDIR /app
COPY web/deno.json web/deno.lock web/package.json ./
RUN deno install --frozen
COPY web/ ./
RUN deno task build

# Stage 2: serve with spaserve.
FROM ghcr.io/llonchj/spaserve:latest
COPY --from=web /app/build /srv
# config.js.template is copied as part of /srv or added explicitly:
# COPY web/config.js.template /srv/config.js.template
ENV API_URL="/api"
```

The application image stays free of a shell and a web server. Change endpoints per environment with container environment variables; nothing needs rebuilding. If the frontend and backend share an origin through a reverse proxy, omit `config.js.template` and use same-origin `/api` paths.

A [`examples/docker-compose.yml`](examples/docker-compose.yml) example builds the image from the repository root and serves the bundled `examples/public` SPA with admin endpoints bound to loopback for local use:

```sh
docker compose -f examples/docker-compose.yml up --build
```

## Architecture

```mermaid
flowchart LR
  Client[Browser] -->|HTTP :8080| App[Application listener]
  App --> Router[Router]
  Router --> Templates[Rendered templates in memory]
  Router --> Cache[In-memory file cache]
  Cache --> Files[Static files under root]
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

Module layout: `config.rs` parses flags and environment variables; `cache.rs` implements the bounded in-memory file cache and compression; `templates.rs` renders `.template` files; `server.rs` serves HTTP requests, spans and security checks; `admin.rs` serves live, ready and metrics; `metrics.rs` tracks counters and exposes Prometheus text; `telemetry.rs` sets up OpenTelemetry, propagation and logging; `watcher.rs` handles filesystem watch and reload; `main.rs` wires listeners, signals and graceful shutdown.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Tests cover template rendering, path decoding and traversal rejection, range parsing, accept-encoding parsing, compression helpers, cache classification and SPA route classification.

The documentation website lives in `site/` (Astro + Starlight):

```sh
cd site
npm install
npm run dev    # http://localhost:4321/spaserve/
npm run build
```

## Contributing

Issues and pull requests are welcome. Run the checks above before opening a pull request; keep changes small and keep the binary dependency-light because image size is a primary design goal.

## Security

Static file paths are normalized before lookup, dotfiles and traversal segments are rejected, and canonicalized paths must remain inside the root. Runtime template values are public by design; never place secrets in templates or frontend environment variables. Report security issues privately through GitHub security advisories.

## License

MIT, see [LICENSE](LICENSE).
