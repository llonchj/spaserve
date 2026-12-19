---
title: HTTP behavior
description: "spaserve HTTP behavior: SPA fallback, 404s for missing assets, caching headers, range requests, conditional requests and security checks."
---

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

Directory requests return the index file; directory listing is intentionally
not implemented. Range responses are sent with `Content-Encoding: identity`.

## Security

Static file paths are normalized before lookup, dotfiles and traversal
segments are rejected, and canonicalized paths must remain inside the root.
Runtime template values are public by design; never place secrets in templates
or frontend environment variables.

## Related

- [Configuration](/spaserve/configuration/) — cache headers and compression flags
- [Observability](/spaserve/observability/) — request tracing and metrics
