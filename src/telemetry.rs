use anyhow::{Context, Result};
use opentelemetry::global;
use opentelemetry::metrics::Meter;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_otlp::{LogExporter, MetricExporter, SpanExporter};
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::{Sampler, SdkTracerProvider};
use opentelemetry_sdk::Resource;
use std::env;
use std::io::IsTerminal;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Holds the OpenTelemetry providers so they can be flushed on shutdown.
pub struct Telemetry {
    pub meter: Meter,
    tracer_provider: SdkTracerProvider,
    meter_provider: SdkMeterProvider,
    logger_provider: Option<SdkLoggerProvider>,
}

impl Telemetry {
    pub fn shutdown(&self) {
        let _ = self.tracer_provider.force_flush();
        let _ = self.tracer_provider.shutdown();
        let _ = self.meter_provider.force_flush();
        let _ = self.meter_provider.shutdown();
        if let Some(provider) = &self.logger_provider {
            let _ = provider.force_flush();
            let _ = provider.shutdown();
        }
    }
}

fn env_bool(name: &str) -> bool {
    env::var(name)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"))
        .unwrap_or(false)
}

fn otlp_configured() -> bool {
    [
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
        "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT",
        "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT",
    ]
    .iter()
    .any(|key| env::var(key).map(|v| !v.is_empty()).unwrap_or(false))
}

fn sampler_from_env() -> Sampler {
    let name = env::var("OTEL_TRACES_SAMPLER").unwrap_or_else(|_| "parentbased_always_on".into());
    let ratio = || {
        env::var("OTEL_TRACES_SAMPLER_ARG")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(1.0)
    };
    match name.to_ascii_lowercase().as_str() {
        "always_on" => Sampler::AlwaysOn,
        "always_off" => Sampler::AlwaysOff,
        "traceidratio" => Sampler::TraceIdRatioBased(ratio()),
        "parentbased_always_on" => Sampler::ParentBased(Box::new(Sampler::AlwaysOn)),
        "parentbased_always_off" => Sampler::ParentBased(Box::new(Sampler::AlwaysOff)),
        "parentbased_traceidratio" => {
            Sampler::ParentBased(Box::new(Sampler::TraceIdRatioBased(ratio())))
        }
        _ => Sampler::ParentBased(Box::new(Sampler::AlwaysOn)),
    }
}

/// Initialize tracing, W3C trace-context propagation and OTLP exporters.
///
/// Exporters are enabled when `OTEL_EXPORTER_OTLP_ENDPOINT` (or a signal-specific
/// endpoint) is set and `OTEL_SDK_DISABLED` is not true.
pub fn init(log_json: bool) -> Result<Telemetry> {
    let service_name = env::var("OTEL_SERVICE_NAME").unwrap_or_else(|_| "spaserve".into());
    let resource = Resource::builder().with_service_name(service_name).build();
    let export = !env_bool("OTEL_SDK_DISABLED") && otlp_configured();

    let mut tracer_builder = SdkTracerProvider::builder()
        .with_resource(resource.clone())
        .with_sampler(sampler_from_env());
    if export {
        let exporter = SpanExporter::builder()
            .with_http()
            .build()
            .context("building OTLP span exporter")?;
        tracer_builder = tracer_builder.with_batch_exporter(exporter);
    }
    let tracer_provider = tracer_builder.build();

    let mut meter_builder = SdkMeterProvider::builder().with_resource(resource.clone());
    if export {
        let exporter = MetricExporter::builder()
            .with_http()
            .build()
            .context("building OTLP metric exporter")?;
        meter_builder = meter_builder.with_periodic_exporter(exporter);
    }
    let meter_provider = meter_builder.build();

    let mut logger_builder = SdkLoggerProvider::builder().with_resource(resource);
    if export {
        let exporter = LogExporter::builder()
            .with_http()
            .build()
            .context("building OTLP log exporter")?;
        logger_builder = logger_builder.with_batch_exporter(exporter);
    }
    let logger_provider = export.then(|| logger_builder.build());

    global::set_text_map_propagator(TraceContextPropagator::new());
    global::set_tracer_provider(tracer_provider.clone());
    global::set_meter_provider(meter_provider.clone());

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let fmt_base = tracing_subscriber::fmt::layer()
        .with_target(false)
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr);
    if log_json {
        let otel_layer =
            tracing_opentelemetry::layer().with_tracer(tracer_provider.tracer("spaserve"));
        let log_layer = logger_provider
            .as_ref()
            .map(OpenTelemetryTracingBridge::new);
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt_base.json().flatten_event(true).with_current_span(true))
            .with(otel_layer)
            .with(log_layer)
            .try_init()
            .context("initializing tracing subscriber")?;
    } else {
        let otel_layer =
            tracing_opentelemetry::layer().with_tracer(tracer_provider.tracer("spaserve"));
        let log_layer = logger_provider
            .as_ref()
            .map(OpenTelemetryTracingBridge::new);
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt_base)
            .with(otel_layer)
            .with(log_layer)
            .try_init()
            .context("initializing tracing subscriber")?;
    }

    let meter = global::meter("spaserve");
    Ok(Telemetry {
        meter,
        tracer_provider,
        meter_provider,
        logger_provider,
    })
}
