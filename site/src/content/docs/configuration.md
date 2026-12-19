---
title: Configuration
description: "Every spaserve CLI flag and environment variable: root directory, listen addresses, cache, compression, watch mode, signals and logging."
---

Every CLI flag also has an environment variable.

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

## Cache-Control defaults

- HTML responses use `Cache-Control: no-cache`.
- Other static assets use `SPASERVE_CACHE_CONTROL`.
- Watch mode uses `Cache-Control: no-store`.
- Rendered templates always use `Cache-Control: no-store`.

## Signals

- `SIGTERM` / `SIGINT`: mark `/ready` as failing, stop accepting connections,
  drain in-flight requests up to `SPASERVE_GRACEFUL_TIMEOUT` seconds, flush
  OpenTelemetry providers and exit.
- `SIGHUP`: reload and re-render templates from the current environment and
  clear the in-memory static cache, without dropping listeners or connections.
  On template error the previous templates stay active and the reload error
  counter increments.

## Related

- [In-memory cache](/spaserve/caching/) — cache behavior and limits
- [HTTP behavior](/spaserve/http-behavior/) — routing, headers and status codes
