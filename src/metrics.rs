use opentelemetry::metrics::{Counter, Meter};
use opentelemetry::KeyValue;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Process metrics exposed on the admin `/metrics` endpoint and through OTLP.
pub struct Metrics {
    pub ready: AtomicBool,
    pub requests_total: AtomicU64,
    pub responses_2xx: AtomicU64,
    pub responses_3xx: AtomicU64,
    pub responses_4xx: AtomicU64,
    pub responses_5xx: AtomicU64,
    pub bytes_served_total: AtomicU64,
    pub template_reloads_total: AtomicU64,
    pub template_reload_errors_total: AtomicU64,
    pub watch_events_total: AtomicU64,
    pub cache_hits_total: AtomicU64,
    pub cache_misses_total: AtomicU64,
    started: Instant,
    otel: OtelMetrics,
}

struct OtelMetrics {
    requests: Counter<u64>,
    bytes: Counter<u64>,
    reloads: Counter<u64>,
    reload_errors: Counter<u64>,
}

impl Metrics {
    pub fn new(meter: Meter) -> Arc<Self> {
        let otel = OtelMetrics {
            requests: meter.u64_counter("spaserve.requests").build(),
            bytes: meter.u64_counter("spaserve.bytes_served").build(),
            reloads: meter.u64_counter("spaserve.template_reloads").build(),
            reload_errors: meter.u64_counter("spaserve.template_reload_errors").build(),
        };
        Arc::new(Self {
            ready: AtomicBool::new(false),
            requests_total: AtomicU64::new(0),
            responses_2xx: AtomicU64::new(0),
            responses_3xx: AtomicU64::new(0),
            responses_4xx: AtomicU64::new(0),
            responses_5xx: AtomicU64::new(0),
            bytes_served_total: AtomicU64::new(0),
            template_reloads_total: AtomicU64::new(0),
            template_reload_errors_total: AtomicU64::new(0),
            watch_events_total: AtomicU64::new(0),
            cache_hits_total: AtomicU64::new(0),
            cache_misses_total: AtomicU64::new(0),
            started: Instant::now(),
            otel,
        })
    }

    pub fn set_ready(&self, value: bool) {
        self.ready.store(value, Ordering::Release);
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn record_response(&self, status: u16, bytes: u64) {
        self.requests_total.fetch_add(1, Ordering::Relaxed);
        match status {
            200..=299 => self.responses_2xx.fetch_add(1, Ordering::Relaxed),
            300..=399 => self.responses_3xx.fetch_add(1, Ordering::Relaxed),
            400..=499 => self.responses_4xx.fetch_add(1, Ordering::Relaxed),
            _ => self.responses_5xx.fetch_add(1, Ordering::Relaxed),
        };
        self.bytes_served_total.fetch_add(bytes, Ordering::Relaxed);
        self.otel.requests.add(
            1,
            &[KeyValue::new(
                "http.response.status_code",
                i64::from(status),
            )],
        );
        self.otel.bytes.add(
            bytes,
            &[KeyValue::new(
                "http.response.status_code",
                i64::from(status),
            )],
        );
    }

    pub fn record_reload(&self) {
        self.template_reloads_total.fetch_add(1, Ordering::Relaxed);
        self.otel.reloads.add(1, &[]);
    }

    pub fn record_reload_error(&self) {
        self.template_reload_errors_total
            .fetch_add(1, Ordering::Relaxed);
        self.otel.reload_errors.add(1, &[]);
    }

    pub fn record_watch_event(&self) {
        self.watch_events_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_cache_hit(&self) {
        self.cache_hits_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_cache_miss(&self) {
        self.cache_misses_total.fetch_add(1, Ordering::Relaxed);
    }

    /// Prometheus text exposition (version 0.0.4).
    pub fn render_prometheus(&self) -> String {
        let mut out = String::new();
        let metric = |out: &mut String, name: &str, help: &str, kind: &str, value: String| {
            out.push_str(&format!(
                "# HELP {name} {help}\n# TYPE {name} {kind}\n{name} {value}\n"
            ));
        };
        metric(
            &mut out,
            "spaserve_requests_total",
            "Total HTTP requests handled.",
            "counter",
            self.requests_total.load(Ordering::Relaxed).to_string(),
        );
        out.push_str("# HELP spaserve_responses_total HTTP responses by status class.\n# TYPE spaserve_responses_total counter\n");
        for (class, value) in [
            ("2xx", self.responses_2xx.load(Ordering::Relaxed)),
            ("3xx", self.responses_3xx.load(Ordering::Relaxed)),
            ("4xx", self.responses_4xx.load(Ordering::Relaxed)),
            ("5xx", self.responses_5xx.load(Ordering::Relaxed)),
        ] {
            out.push_str(&format!(
                "spaserve_responses_total{{class=\"{class}\"}} {value}\n"
            ));
        }
        metric(
            &mut out,
            "spaserve_bytes_served_total",
            "Total response body bytes served.",
            "counter",
            self.bytes_served_total.load(Ordering::Relaxed).to_string(),
        );
        metric(
            &mut out,
            "spaserve_template_reloads_total",
            "Successful template reloads.",
            "counter",
            self.template_reloads_total
                .load(Ordering::Relaxed)
                .to_string(),
        );
        metric(
            &mut out,
            "spaserve_template_reload_errors_total",
            "Failed template reloads.",
            "counter",
            self.template_reload_errors_total
                .load(Ordering::Relaxed)
                .to_string(),
        );
        metric(
            &mut out,
            "spaserve_watch_events_total",
            "Filesystem watch events observed.",
            "counter",
            self.watch_events_total.load(Ordering::Relaxed).to_string(),
        );
        metric(
            &mut out,
            "spaserve_cache_hits_total",
            "Static file requests served from the in-memory cache.",
            "counter",
            self.cache_hits_total.load(Ordering::Relaxed).to_string(),
        );
        metric(
            &mut out,
            "spaserve_cache_misses_total",
            "Static file requests that missed the in-memory cache.",
            "counter",
            self.cache_misses_total.load(Ordering::Relaxed).to_string(),
        );
        metric(
            &mut out,
            "spaserve_ready",
            "1 when the server is ready to serve traffic.",
            "gauge",
            u8::from(self.is_ready()).to_string(),
        );
        metric(
            &mut out,
            "spaserve_uptime_seconds",
            "Process uptime in seconds.",
            "gauge",
            self.started.elapsed().as_secs().to_string(),
        );
        out
    }
}
