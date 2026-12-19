---
title: Integrations
description: "Use spaserve behind Traefik, Caddy, nginx, AWS CloudFront, Cloudflare, Fastly, Azure Front Door or Google Cloud CDN — or expose it directly."
---

spaserve is a focused single-page server that fits into an existing stack. It
does not need help with SPA routing: point your reverse proxy or CDN at port
`8080` and spaserve handles client routes, assets, compression, runtime config
and caching for you.

Keep the admin port (`9090`) on a private network or bound to `127.0.0.1`. It
should never be exposed through your proxy or CDN.

## Using spaserve behind a proxy or CDN

Typical request flow:

```text
browser → CDN / reverse proxy (TLS, global cache) → spaserve :8080
                                                        ├─ static files + SPA fallback
                                                        └─ /config.js from template
prometheus / k8s → spaserve :9090 (/live, /ready, /metrics)
```

- **TLS** terminates at the proxy or CDN; spaserve serves plain HTTP internally.
- **Compression:** either let spaserve compress (brotli + gzip, cached in memory)
  or disable it with `SPASERVE_COMPRESSION=false` and let the proxy/CDN compress.
  Avoid compressing twice.
- **Caching:** when a CDN caches successful responses, set
  `SPASERVE_MEMORY_CACHE=false` to keep the container small. Leave it enabled
  when CDN misses (or direct traffic) should be fast.
- **One site per container:** spaserve serves one root directory per process.
  For multiple domains, route by hostname in your proxy to separate spaserve
  containers, or run one container per domain.

## Traefik

```yaml
services:
  spaserve:
    image: ghcr.io/llonchj/spaserve:latest
    volumes:
      - ./public:/srv:ro
    environment:
      SPASERVE_COMPRESSION: "false" # Traefik compresses responses
    labels:
      - traefik.enable=true
      - traefik.http.routers.spa.rule=Host(`app.example.com`)
      - traefik.http.routers.spa.entrypoints=websecure
      - traefik.http.routers.spa.tls.certresolver=letsencrypt
      - traefik.http.routers.spa.middlewares=spa-compress
      - traefik.http.middlewares.spa-compress.compress=true
      - traefik.http.services.spa.loadbalancer.server.port=8080
```

Do not add a Traefik router for port `9090`; scrape `/metrics` from the Docker
network instead.

## Caddy

```caddyfile
app.example.com {
    # Caddy manages TLS automatically and forwards to spaserve :8080.
    reverse_proxy spaserve:8080
}
```

If you prefer Caddy's compression instead of spaserve's, add `encode zstd gzip`
and set `SPASERVE_COMPRESSION=false` on the container. Otherwise let spaserve
serve its cached brotli/gzip variants.

## nginx

```nginx
upstream spaserve {
    server spaserve:8080;
    keepalive 32;
}

server {
    listen 80;
    server_name app.example.com;

    location / {
        proxy_pass http://spaserve;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

No `try_files` or SPA rewrite rules are needed — spaserve already serves
`index.html` for client routes and returns real `404`s for missing assets. If
nginx compresses or caches responses, set `SPASERVE_COMPRESSION=false` /
`SPASERVE_MEMORY_CACHE=false` accordingly.

## CDNs

When a CDN sits in front of spaserve, let it handle TLS, global caching and
compression, and disable the duplicate work in spaserve:

```yaml
environment:
  SPASERVE_MEMORY_CACHE: "false"
  SPASERVE_COMPRESSION: "false"
```

Use long-lived caching only for fingerprinted assets by setting
`SPASERVE_CACHE_CONTROL="public, max-age=31536000, immutable"`. HTML responses
keep `Cache-Control: no-cache` and rendered templates (`/config.js`) always
send `Cache-Control: no-store`, so they are revalidated or fetched fresh.

### AWS CloudFront

1. Run spaserve on ECS/Fargate, EC2, or Kubernetes behind an Application Load
   Balancer. The target group points at container port `8080`; keep `9090` out
   of the load balancer.
2. Create a CloudFront distribution with the ALB (or HTTPS origin) as origin.
   Use an origin request policy that forwards `Host` and query strings, and a
   cache policy that respects origin `Cache-Control` headers.
3. CloudFront compresses supported content types automatically; keep
   `SPASERVE_COMPRESSION=false` to avoid compressing on both sides.
4. After deploying a new build, invalidate the HTML entry point:

```sh
aws cloudfront create-invalidation \
  --distribution-id E1234567890ABC \
  --paths "/" "/index.html" "/config.js"
```

Use `/spaserve/` in `SPASERVE_CACHE_CONTROL` for hashed assets if you override
the default; leave `config.js.template` out of long-lived caching.

### Cloudflare

1. Put the spaserve container behind a Tunnel or a proxy (orange cloud) and use
   **SSL/TLS → Full (strict)** between Cloudflare and your origin.
2. Add a Cache Rule for static assets (or rely on Cloudflare's default static
   file caching); do not cache `/config.js`.
3. Leave Brotli enabled at the edge and set `SPASERVE_MEMORY_CACHE=false`,
   `SPASERVE_COMPRESSION=false`.
4. Purge the cache for HTML and config paths after each deployment.

### Fastly

1. Point a Fastly service origin at your ALB/ingress on port `8080` (keep admin
   `9090` private).
2. Enable **Brotli** and **gzip** on the Fastly service and respect origin
   `Cache-Control` (HTML revalidates, `/config.js` is not cached).
3. Use shielding for cache-miss fan-in if desired; purge the HTML/config URLs on
   deploy (or use surrogate keys per release).

### Azure Front Door

1. Use a container app or VM behind an origin on port `8080`.
2. Enable caching and compression on the Front Door route and set the cache
   behavior to respect origin headers.
3. Purge the endpoint cache after a deployment:

```sh
az afd endpoint purge \
  --resource-group my-rg --profile-name my-afd --endpoint-name my-endpoint \
  --content-paths "/*"
```

### Google Cloud CDN

1. Create an HTTP(S) Load Balancer backend service with Cloud CDN enabled and
   spaserve port `8080` as the backend; set the health check path to `/`.
2. Use cache mode **Use origin headers** (or `CACHE_ALL_STATIC`) and enable
   compression on the backend service; disable spaserve compression to match.
3. Invalidate cached paths after deploying:

```sh
gcloud compute url-maps invalidate-cdn-cache my-url-map \
  --path "/*"
```

## Direct exposure

For small deployments spaserve can be exposed directly on port `8080`. TLS
termination is not built in; put a TLS terminator in front if you need HTTPS.
Keep `9090` bound to `127.0.0.1` or a private network.
