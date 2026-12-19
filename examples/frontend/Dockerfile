# syntax=docker/dockerfile:1.7

# Example frontend image consuming spaserve.
# Build context: repository root containing web/ (the SPA) and the spaserve
# Dockerfile.
#
# Use the published base image, or build the repository root Dockerfile locally
# with the same name before a release exists:
#   docker build -t ghcr.io/llonchj/spaserve:latest .

FROM denoland/deno:alpine AS web
WORKDIR /app
COPY web/deno.json web/deno.lock web/package.json ./
RUN deno install --frozen
COPY web/ ./
RUN deno task build

FROM ghcr.io/llonchj/spaserve:latest
COPY --from=web /app/build /srv
# Optional runtime configuration template. Placeholders are rendered at startup.
COPY web/config.js.template /srv/config.js.template
ENV API_URL="https://api.example.com"
