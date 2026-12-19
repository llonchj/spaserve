use crate::cache::{is_compressible_path, CachedFile, FileCache, Route, COMPRESS_MIN_SIZE};
use crate::config::Config;
use crate::metrics::Metrics;
use crate::templates::Templates;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{
    ACCEPT, ACCEPT_ENCODING, ACCEPT_RANGES, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH,
    CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, RANGE,
    VARY,
};
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Version};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use bytes::Bytes;
use opentelemetry::global;
use opentelemetry::propagation::Extractor;
use opentelemetry::trace::{TraceContextExt, TraceId};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tower_http::compression::CompressionLayer;
use tracing::Instrument;
use tracing_opentelemetry::OpenTelemetrySpanExt;

/// Shared application state.
pub struct AppState {
    pub config: Config,
    pub templates: RwLock<Templates>,
    pub metrics: Arc<Metrics>,
    pub cache: Option<Arc<FileCache>>,
}

/// Marker on responses built from the in-memory cache; the on-the-fly
/// compression layer skips them (they are already encoded or deliberately
/// served identity).
#[derive(Clone, Copy)]
struct CachedResponseMarker;

/// Build the application-port router.
pub fn router(state: Arc<AppState>) -> Router {
    let mut app = Router::new()
        .fallback(serve)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            request_middleware,
        ));
    if state.config.compression {
        let predicate = |_status: StatusCode,
                         _version: Version,
                         _headers: &HeaderMap,
                         extensions: &Extensions| {
            extensions.get::<CachedResponseMarker>().is_none()
        };
        app = app.layer(
            CompressionLayer::new()
                .gzip(true)
                .br(true)
                .compress_when(predicate),
        );
    }
    app.with_state(state)
}

struct HeaderExtractor<'a>(&'a HeaderMap);

impl Extractor for HeaderExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(|v| v.to_str().ok())
    }

    fn keys(&self) -> Vec<&str> {
        self.0.keys().map(|k| k.as_str()).collect()
    }
}

fn fallback_trace_id() -> u128 {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = u128::from(COUNTER.fetch_add(1, Ordering::Relaxed));
    let id = (nanos << 64) ^ (counter << 32) ^ u128::from(std::process::id());
    if id == 0 {
        1
    } else {
        id
    }
}

/// Creates a server span continuing the incoming W3C trace context, records
/// request metrics, and returns the trace id in the `trace-id` response header.
async fn request_middleware(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let parent =
        global::get_text_map_propagator(|prop| prop.extract(&HeaderExtractor(req.headers())));
    let span = tracing::info_span!(
        "http.server",
        otel.kind = "server",
        http.request.method = %method,
        url.path = %path,
        http.response.status_code = tracing::field::Empty,
        trace_id = tracing::field::Empty,
    );
    let _ = span.set_parent(parent);
    let context = span.context();
    let span_context = context.span().span_context().clone();
    let trace_id = if span_context.is_valid() {
        span_context.trace_id()
    } else {
        TraceId::from(fallback_trace_id())
    };
    let trace_id_hex = format!("{trace_id:032x}");
    span.record("trace_id", tracing::field::display(&trace_id_hex));
    let status_span = span.clone();
    let started = std::time::Instant::now();
    let mut response = next.run(req).instrument(span).await;
    let status = response.status();
    status_span.record("http.response.status_code", status.as_u16());
    let bytes = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    state.metrics.record_response(status.as_u16(), bytes);
    tracing::debug!(
        trace_id = %trace_id_hex,
        status = status.as_u16(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "request completed"
    );
    if let Ok(value) = HeaderValue::from_str(&trace_id_hex) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("trace-id"), value);
    }
    response
}

async fn serve(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let method = req.method().clone();
    if method != Method::GET && method != Method::HEAD {
        let mut response = text_response(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed\n");
        response.headers_mut().insert(
            axum::http::header::ALLOW,
            HeaderValue::from_static("GET, HEAD"),
        );
        return response;
    }
    let head = method == Method::HEAD;
    let Some(path) = decode_request_path(req.uri().path()) else {
        return not_found();
    };
    let headers = req.headers().clone();

    // Rendered templates take precedence over files on disk.
    let template = {
        let guard = state.templates.read().unwrap_or_else(|e| e.into_inner());
        guard.get(&path).cloned()
    };
    if let Some(bytes) = template {
        return template_response(&path, bytes, head);
    }

    if let Some(cache) = &state.cache {
        return serve_cached_route(&state, cache, &path, &headers, head).await;
    }

    match resolve_target(&state, &path).await {
        Some(file) => file_response(&state, file, &headers, head).await,
        None => {
            if is_spa_route(&path, &headers) {
                if let Some(fallback) = &state.config.fallback {
                    if let Some(file) = state.config.resolve(Path::new(fallback)) {
                        return file_response(&state, file, &headers, head).await;
                    }
                }
            }
            not_found()
        }
    }
}

/// Resolve a normalized request path to a concrete file on disk (directory
/// requests map to their index file).
async fn resolve_target(state: &AppState, path: &str) -> Option<PathBuf> {
    let rel = path.trim_start_matches('/');
    if rel.is_empty() {
        let index = state.config.resolve(Path::new(&state.config.index))?;
        return match tokio::fs::metadata(&index).await {
            Ok(meta) if meta.is_file() => Some(index),
            _ => None,
        };
    }
    let candidate = state.config.resolve(Path::new(rel))?;
    match tokio::fs::metadata(&candidate).await {
        Ok(meta) if meta.is_file() => Some(candidate),
        Ok(meta) if meta.is_dir() => {
            let index = state
                .config
                .resolve(&Path::new(rel).join(&state.config.index))?;
            match tokio::fs::metadata(&index).await {
                Ok(m) if m.is_file() => Some(index),
                _ => None,
            }
        }
        _ => None,
    }
}

async fn serve_cached_route(
    state: &Arc<AppState>,
    cache: &Arc<FileCache>,
    path: &str,
    headers: &HeaderMap,
    head: bool,
) -> Response {
    if let Some(route) = cache.get_route(path) {
        state.metrics.record_cache_hit();
        return match route {
            Route::File(entry) => cached_file_response(state, &entry, headers, head),
            Route::Fallback(entry) => {
                if is_spa_route(path, headers) {
                    cached_file_response(state, &entry, headers, head)
                } else {
                    not_found()
                }
            }
            Route::NotFound => not_found(),
        };
    }
    state.metrics.record_cache_miss();

    if let Some(target) = resolve_target(state, path).await {
        if let Some(entry) = load_cached_file(state, cache, &target).await {
            cache.insert_route(path.to_string(), Route::File(entry.clone()));
            return cached_file_response(state, &entry, headers, head);
        }
        // Over the memory budget (or unreadable): serve from disk as before.
        return file_response(state, target, headers, head).await;
    }

    if is_spa_path(path) {
        if let Some(fallback) = &state.config.fallback {
            if let Some(file) = state.config.resolve(Path::new(fallback)) {
                match load_cached_file(state, cache, &file).await {
                    Some(entry) => {
                        cache.insert_route(path.to_string(), Route::Fallback(entry.clone()));
                        return if is_spa_route(path, headers) {
                            cached_file_response(state, &entry, headers, head)
                        } else {
                            not_found()
                        };
                    }
                    None => {
                        if is_spa_route(path, headers) {
                            return file_response(state, file, headers, head).await;
                        }
                        // Do not cache: the fallback may become servable later.
                        return not_found();
                    }
                }
            }
        }
    }
    cache.insert_route(path.to_string(), Route::NotFound);
    not_found()
}

async fn load_cached_file(
    state: &AppState,
    cache: &FileCache,
    path: &Path,
) -> Option<Arc<CachedFile>> {
    let canonical = tokio::fs::canonicalize(path).await.ok()?;
    if !canonical.starts_with(&state.config.root) {
        return None;
    }
    if let Some(existing) = cache.get_entry(&canonical) {
        return Some(existing);
    }
    let meta = tokio::fs::metadata(&canonical).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    let len = meta.len();
    if !cache.allows(len) {
        return None;
    }
    let bytes = tokio::fs::read(&canonical).await.ok()?;
    let modified = meta.modified().unwrap_or(UNIX_EPOCH);
    let display = canonical
        .strip_prefix(&state.config.root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let compressible = is_compressible_path(&display) && bytes.len() >= COMPRESS_MIN_SIZE;
    let (precompressed_br, precompressed_gzip) = if compressible {
        (
            read_precompressed(&canonical, "br", modified).await,
            read_precompressed(&canonical, "gz", modified).await,
        )
    } else {
        (None, None)
    };
    let body = Bytes::from(bytes);
    let entry = Arc::new(CachedFile::new(
        modified,
        make_etag(modified, len),
        httpdate::fmt_http_date(modified),
        content_type_for(&display),
        cache_control_for(state, &display),
        body,
        compressible,
        precompressed_br,
        precompressed_gzip,
    ));
    cache.insert_entry(canonical, entry)
}

async fn read_precompressed(
    canonical: &Path,
    extension: &str,
    modified: SystemTime,
) -> Option<Bytes> {
    let mut sibling = canonical.as_os_str().to_os_string();
    sibling.push(".");
    sibling.push(extension);
    let sibling = PathBuf::from(sibling);
    let meta = tokio::fs::metadata(&sibling).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    if let Ok(sibling_modified) = meta.modified() {
        if sibling_modified < modified {
            return None;
        }
    }
    let bytes = tokio::fs::read(&sibling).await.ok()?;
    if bytes.is_empty() {
        None
    } else {
        Some(Bytes::from(bytes))
    }
}

fn header_value(value: &str) -> HeaderValue {
    HeaderValue::from_str(value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EncodingPrefs {
    br: f32,
    gzip: f32,
}

fn parse_accept_encoding(headers: &HeaderMap) -> EncodingPrefs {
    let Some(value) = headers.get(ACCEPT_ENCODING).and_then(|v| v.to_str().ok()) else {
        return EncodingPrefs { br: 0.0, gzip: 0.0 };
    };
    let mut br = None;
    let mut gzip = None;
    let mut star = None;
    for part in value.split(',') {
        let mut pieces = part.split(';');
        let name = pieces.next().unwrap_or("").trim().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let mut q = 1.0f32;
        for param in pieces {
            if let Some((key, value)) = param.trim().split_once('=') {
                if key.trim().eq_ignore_ascii_case("q") {
                    if let Ok(parsed) = value.trim().parse::<f32>() {
                        q = parsed.clamp(0.0, 1.0);
                    }
                }
            }
        }
        match name.as_str() {
            "br" => br = Some(q),
            "gzip" | "x-gzip" => gzip = Some(q),
            "*" => star = Some(q),
            _ => {}
        }
    }
    EncodingPrefs {
        br: br.or(star).unwrap_or(0.0),
        gzip: gzip.or(star).unwrap_or(0.0),
    }
}

fn select_body(
    state: &AppState,
    entry: &Arc<CachedFile>,
    req_headers: &HeaderMap,
) -> (Bytes, Option<&'static str>) {
    if !state.config.compression || !entry.compressible {
        return (entry.body.clone(), None);
    }
    let prefs = parse_accept_encoding(req_headers);
    if prefs.br <= 0.0 && prefs.gzip <= 0.0 {
        return (entry.body.clone(), None);
    }
    let br_ready = if prefs.br > 0.0 {
        entry.br_body()
    } else {
        None
    };
    let gzip_ready = if prefs.gzip > 0.0 {
        entry.gzip_body()
    } else {
        None
    };
    let chosen = match (br_ready, gzip_ready) {
        (Some(br), Some(gzip)) => {
            if prefs.br >= prefs.gzip {
                Some(("br", br))
            } else {
                Some(("gzip", gzip))
            }
        }
        (Some(br), None) => Some(("br", br)),
        (None, Some(gzip)) => Some(("gzip", gzip)),
        (None, None) => None,
    };
    // Compress any accepted variant that is not ready yet in the background;
    // this request is served immediately (identity or the other ready variant).
    if (prefs.br > 0.0 && entry.br_body().is_none())
        || (prefs.gzip > 0.0 && entry.gzip_body().is_none())
    {
        entry.start_compression();
    }
    match chosen {
        Some((encoding, body)) => (body.clone(), Some(encoding)),
        None => (entry.body.clone(), None),
    }
}

fn cached_file_response(
    state: &AppState,
    entry: &Arc<CachedFile>,
    req_headers: &HeaderMap,
    head: bool,
) -> Response {
    let len = entry.body.len() as u64;

    // Conditional requests.
    let not_modified =
        if let Some(inm) = req_headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) {
            inm.split(',')
                .any(|candidate| candidate.trim() == entry.etag || candidate.trim() == "*")
        } else if let Some(ims) = req_headers
            .get(IF_MODIFIED_SINCE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| httpdate::parse_http_date(v).ok())
        {
            let mtime_secs = entry
                .modified
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let ims_secs = ims.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            mtime_secs <= ims_secs
        } else {
            false
        };
    if not_modified {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        let headers = response.headers_mut();
        headers.insert(CACHE_CONTROL, header_value(&entry.cache_control));
        headers.insert(ETAG, header_value(&entry.etag));
        headers.insert(LAST_MODIFIED, header_value(&entry.last_modified));
        if entry.compressible && state.config.compression {
            headers.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
        }
        response.extensions_mut().insert(CachedResponseMarker);
        return response;
    }

    let range = req_headers
        .get(RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|v| parse_range(v, len));
    if let Some(RangeOutcome::Unsatisfiable) = range {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
        response
            .headers_mut()
            .insert(CONTENT_RANGE, header_value(&format!("bytes */{len}")));
        response.extensions_mut().insert(CachedResponseMarker);
        return response;
    }

    let (status, body_bytes, encoding, content_range) = match range {
        Some(RangeOutcome::Satisfiable(start, end)) => {
            let start = start.min(len.saturating_sub(1)) as usize;
            let end = end.min(len.saturating_sub(1)) as usize;
            (
                StatusCode::PARTIAL_CONTENT,
                entry.body.slice(start..=end),
                None,
                Some(format!("bytes {start}-{end}/{len}")),
            )
        }
        _ => {
            let (bytes, encoding) = select_body(state, entry, req_headers);
            (StatusCode::OK, bytes, encoding, None)
        }
    };

    let body_len = body_bytes.len();
    let mut response = Response::new(if head {
        Body::empty()
    } else {
        Body::from(body_bytes)
    });
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, header_value(&entry.content_type));
    headers.insert(CONTENT_LENGTH, HeaderValue::from(body_len as u64));
    headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(ETAG, header_value(&entry.etag));
    headers.insert(LAST_MODIFIED, header_value(&entry.last_modified));
    headers.insert(CACHE_CONTROL, header_value(&entry.cache_control));
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    if let Some(encoding) = encoding {
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static(encoding));
    }
    if encoding.is_some() || (entry.compressible && state.config.compression) {
        headers.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    if let Some(range) = content_range {
        headers.insert(CONTENT_RANGE, header_value(&range));
        // Keep range responses uncompressed.
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("identity"));
    }
    response.extensions_mut().insert(CachedResponseMarker);
    response
}

/// Percent-decode and normalize a request path. Returns None for traversal,
/// dotfiles, backslashes or invalid UTF-8.
fn decode_request_path(raw: &str) -> Option<String> {
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return None;
    }
    let mut segments = Vec::new();
    for segment in decoded.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.starts_with('.') {
            return None;
        }
        segments.push(segment);
    }
    if segments.is_empty() {
        Some("/".to_string())
    } else {
        Some(format!("/{}", segments.join("/")))
    }
}

/// Client routes without a file extension (ignoring `Accept`) fall back to the
/// SPA entry point. Missing assets (extension, `assets/`, `_app/`, `static/`)
/// return a real 404.
fn is_spa_path(path: &str) -> bool {
    let segments: Vec<&str> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(first) = segments.first() {
        if matches!(*first, "assets" | "_app" | "static") {
            return false;
        }
    }
    if let Some(last) = segments.last() {
        if last.contains('.') {
            return false;
        }
    }
    true
}

fn accepts_html(headers: &HeaderMap) -> bool {
    match headers.get(ACCEPT).and_then(|v| v.to_str().ok()) {
        Some(accept) => accept.contains("text/html") || accept.contains("*/*"),
        None => true,
    }
}

fn is_spa_route(path: &str, headers: &HeaderMap) -> bool {
    is_spa_path(path) && accepts_html(headers)
}

fn content_type_for(path: &str) -> String {
    let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8".to_string(),
        "js" | "mjs" => "text/javascript; charset=utf-8".to_string(),
        "css" => "text/css; charset=utf-8".to_string(),
        "json" => "application/json".to_string(),
        "svg" => "image/svg+xml".to_string(),
        "txt" => "text/plain; charset=utf-8".to_string(),
        "wasm" => "application/wasm".to_string(),
        _ => mime_guess::from_path(path)
            .first_or_octet_stream()
            .essence_str()
            .to_string(),
    }
}

fn is_html(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}

fn cache_control_for(state: &AppState, path: &str) -> String {
    if state.config.watch {
        return "no-store".to_string();
    }
    if is_html(path) {
        "no-cache".to_string()
    } else {
        state.config.cache_control.clone()
    }
}

fn make_etag(modified: SystemTime, len: u64) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let duration = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
    duration.as_secs().hash(&mut hasher);
    duration.subsec_nanos().hash(&mut hasher);
    len.hash(&mut hasher);
    format!("W/\"{:016x}\"", hasher.finish())
}

enum RangeOutcome {
    None,
    Satisfiable(u64, u64),
    Unsatisfiable,
}

fn parse_range(value: &str, len: u64) -> RangeOutcome {
    let Some(rest) = value.strip_prefix("bytes=") else {
        return RangeOutcome::None;
    };
    if rest.contains(',') {
        return RangeOutcome::None;
    }
    let Some((start_part, end_part)) = rest.trim().split_once('-') else {
        return RangeOutcome::None;
    };
    if start_part.is_empty() {
        let Ok(suffix) = end_part.parse::<u64>() else {
            return RangeOutcome::Unsatisfiable;
        };
        if suffix == 0 || len == 0 {
            return RangeOutcome::Unsatisfiable;
        }
        let start = len.saturating_sub(suffix);
        return RangeOutcome::Satisfiable(start, len - 1);
    }
    let Ok(start) = start_part.parse::<u64>() else {
        return RangeOutcome::Unsatisfiable;
    };
    let end = if end_part.is_empty() {
        len.saturating_sub(1)
    } else {
        match end_part.parse::<u64>() {
            Ok(end) => end.min(len.saturating_sub(1)),
            Err(_) => return RangeOutcome::Unsatisfiable,
        }
    };
    if len == 0 || start >= len || start > end {
        RangeOutcome::Unsatisfiable
    } else {
        RangeOutcome::Satisfiable(start, end)
    }
}

fn not_found() -> Response {
    text_response(StatusCode::NOT_FOUND, "Not Found\n")
}

fn text_response(status: StatusCode, body: &'static str) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn template_response(path: &str, bytes: Bytes, head: bool) -> Response {
    let len = bytes.len();
    let mut response = Response::new(if head {
        Body::empty()
    } else {
        Body::from(bytes)
    });
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&content_type_for(path)) {
        headers.insert(CONTENT_TYPE, value);
    }
    headers.insert(CONTENT_LENGTH, HeaderValue::from(len as u64));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn file_response(
    state: &Arc<AppState>,
    path: PathBuf,
    req_headers: &HeaderMap,
    head: bool,
) -> Response {
    let canonical = match tokio::fs::canonicalize(&path).await {
        Ok(path) => path,
        Err(_) => return not_found(),
    };
    if !canonical.starts_with(&state.config.root) {
        return not_found();
    }
    let meta = match tokio::fs::metadata(&canonical).await {
        Ok(meta) if meta.is_file() => meta,
        _ => return not_found(),
    };
    let len = meta.len();
    let modified = meta.modified().unwrap_or(UNIX_EPOCH);
    let etag = make_etag(modified, len);
    let display = canonical
        .strip_prefix(&state.config.root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let cache_control = cache_control_for(state, &display);
    let content_type = content_type_for(&display);
    let last_modified = httpdate::fmt_http_date(modified);

    // Conditional requests.
    let not_modified =
        if let Some(inm) = req_headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) {
            inm.split(',')
                .any(|candidate| candidate.trim() == etag || candidate.trim() == "*")
        } else if let Some(ims) = req_headers
            .get(IF_MODIFIED_SINCE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| httpdate::parse_http_date(v).ok())
        {
            let mtime_secs = modified
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let ims_secs = ims.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            mtime_secs <= ims_secs
        } else {
            false
        };
    if not_modified {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        let headers = response.headers_mut();
        headers.insert(
            CACHE_CONTROL,
            HeaderValue::from_str(&cache_control).unwrap(),
        );
        headers.insert(ETAG, HeaderValue::from_str(&etag).unwrap());
        headers.insert(
            LAST_MODIFIED,
            HeaderValue::from_str(&last_modified).unwrap(),
        );
        return response;
    }

    let range = req_headers
        .get(axum::http::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|v| parse_range(v, len));
    if let Some(RangeOutcome::Unsatisfiable) = range {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
        response.headers_mut().insert(
            CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes */{len}")).unwrap(),
        );
        return response;
    }

    let bytes = match tokio::fs::read(&canonical).await {
        Ok(bytes) => Bytes::from(bytes),
        Err(_) => return not_found(),
    };

    let (status, body_bytes, content_range) = match range {
        Some(RangeOutcome::Satisfiable(start, end)) => {
            let start = start.min(len.saturating_sub(1)) as usize;
            let end = end.min(len.saturating_sub(1)) as usize;
            let slice = bytes.slice(start..=end);
            (
                StatusCode::PARTIAL_CONTENT,
                slice,
                Some(format!("bytes {start}-{end}/{len}")),
            )
        }
        _ => (StatusCode::OK, bytes, None),
    };

    let body_len = body_bytes.len();
    let mut response = Response::new(if head {
        Body::empty()
    } else {
        Body::from(body_bytes)
    });
    *response.status_mut() = status;
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&content_type) {
        headers.insert(CONTENT_TYPE, value);
    }
    headers.insert(CONTENT_LENGTH, HeaderValue::from(body_len as u64));
    headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(value) = HeaderValue::from_str(&etag) {
        headers.insert(ETAG, value);
    }
    if let Ok(value) = HeaderValue::from_str(&last_modified) {
        headers.insert(LAST_MODIFIED, value);
    }
    if let Ok(value) = HeaderValue::from_str(&cache_control) {
        headers.insert(CACHE_CONTROL, value);
    }
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    if let Some(range) = content_range {
        if let Ok(value) = HeaderValue::from_str(&range) {
            headers.insert(CONTENT_RANGE, value);
        }
        // Keep range responses uncompressed.
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("identity"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_rejects_traversal() {
        assert_eq!(decode_request_path("/a/b.js").as_deref(), Some("/a/b.js"));
        assert_eq!(decode_request_path("/a//b/").as_deref(), Some("/a/b"));
        assert_eq!(decode_request_path("/../etc/passwd"), None);
        assert_eq!(decode_request_path("/%2e%2e/etc"), None);
        assert_eq!(decode_request_path("/.env"), None);
        assert_eq!(decode_request_path("/a%5cb"), None);
        assert_eq!(decode_request_path("/").as_deref(), Some("/"));
    }

    #[test]
    fn parses_ranges() {
        assert!(matches!(
            parse_range("bytes=0-4", 10),
            RangeOutcome::Satisfiable(0, 4)
        ));
        assert!(matches!(
            parse_range("bytes=5-", 10),
            RangeOutcome::Satisfiable(5, 9)
        ));
        assert!(matches!(
            parse_range("bytes=-3", 10),
            RangeOutcome::Satisfiable(7, 9)
        ));
        assert!(matches!(
            parse_range("bytes=20-", 10),
            RangeOutcome::Unsatisfiable
        ));
        assert!(matches!(
            parse_range("bytes=0-1,3-4", 10),
            RangeOutcome::None
        ));
    }

    #[test]
    fn spa_route_detection() {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("text/html"));
        assert!(is_spa_route("/chat/42", &headers));
        assert!(!is_spa_route("/assets/missing.js", &headers));
        assert!(!is_spa_route("/_app/immutable/entry.js", &headers));
        assert!(!is_spa_route("/missing.js", &headers));
    }

    #[test]
    fn parses_accept_encoding() {
        let prefs = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(ACCEPT_ENCODING, HeaderValue::from_str(value).unwrap());
            parse_accept_encoding(&headers)
        };
        assert_eq!(
            prefs("gzip, deflate, br"),
            EncodingPrefs { br: 1.0, gzip: 1.0 }
        );
        assert_eq!(prefs("gzip"), EncodingPrefs { br: 0.0, gzip: 1.0 });
        assert_eq!(
            prefs("br;q=0.5, gzip;q=0.9"),
            EncodingPrefs { br: 0.5, gzip: 0.9 }
        );
        assert_eq!(prefs("*"), EncodingPrefs { br: 1.0, gzip: 1.0 });
        assert_eq!(
            prefs("gzip;q=0, *;q=1"),
            EncodingPrefs { br: 1.0, gzip: 0.0 }
        );
        assert_eq!(prefs("identity"), EncodingPrefs { br: 0.0, gzip: 0.0 });
    }
}
