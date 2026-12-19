---
title: Getting started
description: "Run spaserve with Docker, serve a built single-page app, and configure it per environment with runtime config templates."
---

spaserve is a tiny static server for single-page applications. Point it at a
built frontend directory and it handles SPA routes, static assets, runtime
configuration templates and observability.

## Quick start

```sh
docker run --rm -p 8080:8080 -p 127.0.0.1:9090:9090 \
  -v "$PWD/public:/srv:ro" \
  ghcr.io/llonchj/spaserve:latest
```

Open <http://localhost:8080>. Admin endpoints are on
<http://127.0.0.1:9090/live>, `/ready` and `/metrics`.

The image is minimal and self-contained: just the server binary and CA
certificates, with no shell, extra libraries or package manager.

## Runtime configuration templates

Any file in the root ending in `.template` is rendered in memory and served at
the path without the suffix. For example `config.js.template` is served at
`/config.js`:

```js
// config.js.template
window.__CONFIG__ = {
  apiUrl: "${API_URL:-/api}",
};
```

Placeholders use `${VAR}` or `${VAR:-default}`. A missing variable without a
default fails startup, or fails a reload while keeping the previous templates.
Rendered templates are served with `Cache-Control: no-store` and are
re-rendered at startup, on `SIGHUP`, and on every change in watch mode.

Values are sent to the browser, so never put secrets in templates.

A frontend reads the config at startup and falls back to same-origin defaults:

```ts
const apiUrl =
  (typeof window !== "undefined" && (window as any).__CONFIG__?.apiUrl) ||
  "/api";
```

## Runtime config in dev mode

Runtime config needs no extra setup for development. Keep one template in the
deployed site and read it through a single module in your app:

```ts
// src/config.ts
export const API_URL =
  (typeof window !== "undefined" && (window as any).__CONFIG__?.apiUrl) ||
  "/api";
```

Load `/config.js` in your HTML before the app entry:

```html
<script src="/config.js"></script>
```

That's all:

- **Production:** spaserve renders `config.js.template` at `/config.js`, so
  `API_URL` comes from the environment variable (or `/api` when unset).
- **Development:** Vite, SvelteKit, CRA and Next don't render templates, so
  `window.__CONFIG__` is undefined and the same `/api` default is used. No stub
  file, plugin or extra config is required.
- **SSR frameworks:** only `src/config.ts` needs the `typeof window` guard (or
  read the value in `onMount` / `useEffect`). Everything else imports
  `API_URL`.

If development needs a different default than `/api`, add a three-line
`public/config.js` (SvelteKit: `static/config.js`):

```js
window.__CONFIG__ = { apiUrl: "http://localhost:3000/api" };
```

In production spaserve still serves the rendered template at `/config.js`
because templates take precedence over files on disk. Alternatively, use Vite's
`import.meta.env` in the same module:

```ts
export const API_URL =
  (typeof window !== "undefined" && (window as any).__CONFIG__?.apiUrl) ||
  import.meta.env.VITE_API_URL ||
  "/api";
```

Note that `${API_URL:-/api}` only uses its default when `API_URL` is **unset**;
an empty string renders as empty, which the `|| "/api"` fallback also handles.

## Serving a frontend

Use the spaserve image as the final stage of a frontend build:

```dockerfile
# Stage 1: build the SPA.
FROM denoland/deno:alpine AS web
WORKDIR /app
COPY web/deno.json web/deno.lock web/package.json ./
RUN deno install --frozen
COPY web/ ./
RUN deno task build

# Stage 2: serve with spaserve.
FROM ghcr.io/llonchj/spaserve:latest
COPY --from=web /app/build /srv
```

Add a `config.js.template` to `/srv` when the frontend needs per-environment
configuration; otherwise use same-origin paths behind your reverse proxy.

## Next steps

- [Configuration](/spaserve/configuration/) — every flag and environment variable
- [In-memory cache](/spaserve/caching/) — how files and compressed variants are served
- [Docker](/spaserve/docker/) — build and run the container image
- [Observability](/spaserve/observability/) — health checks, metrics and tracing
