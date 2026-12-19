---
title: Docker
description: "Run spaserve in a minimal container image with Docker and Docker Compose, including multi-platform builds and graceful shutdown."
---

```sh
docker build -t spaserve .
docker run --rm -p 8080:8080 -p 127.0.0.1:9090:9090 \
  -e API_URL=https://api.example.com \
  -v "$PWD/public:/srv:ro" \
  spaserve
```

The runtime image is minimal and self-contained: just the server binary and CA
certificates, producing a single-digit-megabyte image with no shell or extra
libraries.

Build multi-platform images with Buildx:

```sh
docker buildx build --platform linux/amd64,linux/arm64 -t spaserve:dev --load .
```

`SPASERVE_ADMIN_ADDR` defaults to `0.0.0.0:9090` in the image so the admin
listener can stay on a private container network. Docker sends `SIGTERM`
directly to the entrypoint, so shutdown is graceful (`STOPSIGNAL SIGTERM`).

A `docker-compose.yml` example builds the image from the repository root and
serves the bundled `examples/public` SPA with admin endpoints on a private
network:

```sh
docker compose -f examples/docker-compose.yml up --build
```

See [`examples/docker-compose.yml`](https://github.com/llonchj/spaserve/blob/main/examples/docker-compose.yml).
