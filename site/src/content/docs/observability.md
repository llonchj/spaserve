---
title: Observability
description: "Health checks, readiness, Prometheus metrics, and OpenTelemetry traces, metrics and logs over OTLP/HTTP."
---

## Admin endpoints

The admin listener is separate from the application listener and can stay on a
private network.

- `GET /live` returns `200 ok` while the process is running.
- `GET /ready` returns `200 ready` after listeners are bound and `503 not ready`
  once shutdown begins.
- `GET /metrics` returns Prometheus text exposition with request counts by
  status class, bytes served, cache hits and misses, template reloads and
  errors, watch events, readiness and uptime.

## OpenTelemetry

Exporters activate automatically when `OTEL_EXPORTER_OTLP_ENDPOINT` (or a
signal-specific endpoint such as `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`) is set.
Export uses OTLP/HTTP over TLS. `OTEL_SDK_DISABLED=true` disables exporters
while keeping trace ids and structured logs.

| Variable | Purpose |
| --- | --- |
| `OTEL_SERVICE_NAME` | Service name resource attribute (default `spaserve`). |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | Base OTLP/HTTP endpoint, e.g. `http://collector:4318`. |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`, `_METRICS_ENDPOINT`, `_LOGS_ENDPOINT` | Signal-specific endpoints. |
| `OTEL_TRACES_SAMPLER` | `always_on`, `always_off`, `traceidratio`, `parentbased_always_on` (default), `parentbased_always_off`, `parentbased_traceidratio`. |
| `OTEL_TRACES_SAMPLER_ARG` | Ratio for `traceidratio` samplers. |
| `OTEL_SDK_DISABLED` | `true` disables OTLP export. |

Each request creates an `http.server` span that continues an incoming W3C
`traceparent`; the response carries the active trace id in the `trace-id`
header (`<32 hex chars>`). Logs are written as JSON or text and include
`trace_id` on request logs; when a logger exporter is configured, tracing
events are also bridged to OTLP logs. Counters are exported through the
OpenTelemetry meter provider and mirrored on `/metrics`.
