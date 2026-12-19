---
title: In-memory cache
description: "How the in-memory file cache works: precompressed brotli and gzip assets, background compression, memory limits and when to disable it."
---

When `SPASERVE_MEMORY_CACHE=true` (default) and watch mode is off, the first
request for a static path loads the file into memory and caches the route,
metadata and response headers. Subsequent requests do no filesystem or
compression work: they look up the cached entry and select an encoding variant
from `Accept-Encoding`.

## Compression behavior

- Precompressed siblings (`app.js.br`, `app.js.gz`) are loaded alongside the
  file when they exist and are at least as new as the original, and are served
  immediately.
- Without precompressed siblings, the first request is served uncompressed
  (identity) and gzip/brotli compression runs in a background task. Later
  requests get the compressed variants. Requests never wait for compression.
- Compressed variants are only served when smaller than the original.
- `Vary: Accept-Encoding` is set on compressible responses.

## Bounds and invalidation

- Memory use is bounded by `SPASERVE_MEMORY_CACHE_MAX_MB` (default 256 MiB;
  `0` means unlimited). Files that do not fit are served from disk with
  on-the-fly compression as before.
- Watch mode bypasses the cache so edits are always visible.
- `SIGHUP` clears the cache together with reloading templates.

## When to disable it

Set `SPASERVE_MEMORY_CACHE=false` when a CDN or caching proxy already fronts
the service and memory is better spent elsewhere. With the cache disabled,
responses are read from disk and compressed on the fly as before.

## Building precompressed assets

Precompressing during the frontend build removes all compression work from the
server and lets you use higher compression levels:

```sh
find dist -type f \( -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.svg' \) \
  -exec sh -c 'brotli -q 11 -f "$1" -o "$1.br" && gzip -9 -k -f "$1"' _ {} \;
```

## Related

- [Configuration](/spaserve/configuration/) — cache flags and environment variables
- [HTTP behavior](/spaserve/http-behavior/) — compression and caching headers
