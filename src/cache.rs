use bytes::Bytes;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

/// Bodies smaller than this are not compressed.
pub const COMPRESS_MIN_SIZE: usize = 256;
/// Brotli quality used for background compression (fast, nginx-like default).
pub const BROTLI_QUALITY: u32 = 4;

/// Response metadata and bodies for one canonical file.
///
/// The uncompressed body is loaded once. Compressed variants come either from
/// precompressed siblings (`.br` / `.gz` next to the file) or from a background
/// compression task started on first request; requests never block on compression.
pub struct CachedFile {
    pub modified: std::time::SystemTime,
    pub etag: String,
    pub last_modified: String,
    pub content_type: String,
    pub cache_control: String,
    pub body: Bytes,
    pub compressible: bool,
    br: OnceLock<Bytes>,
    gzip: OnceLock<Bytes>,
    compression_started: AtomicBool,
}

impl CachedFile {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        modified: std::time::SystemTime,
        etag: String,
        last_modified: String,
        content_type: String,
        cache_control: String,
        body: Bytes,
        compressible: bool,
        precompressed_br: Option<Bytes>,
        precompressed_gzip: Option<Bytes>,
    ) -> Self {
        let br = OnceLock::new();
        if let Some(bytes) = precompressed_br {
            let _ = br.set(bytes);
        }
        let gzip = OnceLock::new();
        if let Some(bytes) = precompressed_gzip {
            let _ = gzip.set(bytes);
        }
        Self {
            modified,
            etag,
            last_modified,
            content_type,
            cache_control,
            body,
            compressible,
            br,
            gzip,
            compression_started: AtomicBool::new(false),
        }
    }

    pub fn br_body(&self) -> Option<&Bytes> {
        self.br.get()
    }

    pub fn gzip_body(&self) -> Option<&Bytes> {
        self.gzip.get()
    }

    /// Start background compression of any missing variants. Returns true if a
    /// task was scheduled (only the first caller schedules).
    pub fn start_compression(self: &Arc<Self>) -> bool {
        if !self.compressible || (self.br.get().is_some() && self.gzip.get().is_some()) {
            return false;
        }
        if self.compression_started.swap(true, Ordering::AcqRel) {
            return false;
        }
        let entry = self.clone();
        tokio::task::spawn_blocking(move || entry.compress_missing());
        true
    }

    fn compress_missing(&self) {
        if self.br.get().is_none() {
            let compressed = brotli_compress(&self.body);
            if compressed.len() < self.body.len() {
                let _ = self.br.set(compressed);
            }
        }
        if self.gzip.get().is_none() {
            let compressed = gzip_compress(&self.body);
            if compressed.len() < self.body.len() {
                let _ = self.gzip.set(compressed);
            }
        }
    }

    /// Conservative memory charge: body plus one compressed copy for
    /// compressible files.
    fn approx_bytes(&self) -> usize {
        if self.compressible {
            self.body.len().saturating_mul(2)
        } else {
            self.body.len()
        }
    }
}

/// Resolved request path stored in the route cache.
#[derive(Clone)]
pub enum Route {
    File(Arc<CachedFile>),
    /// Missing path that maps to the SPA fallback; `is_spa_route` still checks
    /// the request's `Accept` header per request.
    Fallback(Arc<CachedFile>),
    NotFound,
}

struct Inner {
    routes: HashMap<String, Route>,
    entries: HashMap<PathBuf, Arc<CachedFile>>,
    bytes: usize,
}

/// In-memory cache of static files keyed by normalized request path and
/// canonical file path. Bounded by a byte budget: entries that would exceed the
/// budget are served from disk instead of being cached.
pub struct FileCache {
    max_bytes: usize,
    inner: RwLock<Inner>,
}

impl FileCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            inner: RwLock::new(Inner {
                routes: HashMap::new(),
                entries: HashMap::new(),
                bytes: 0,
            }),
        }
    }

    /// True when a file of `len` bytes can be cached under the configured budget.
    pub fn allows(&self, len: u64) -> bool {
        self.max_bytes == usize::MAX || len <= self.max_bytes as u64
    }

    pub fn get_route(&self, path: &str) -> Option<Route> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .routes
            .get(path)
            .cloned()
    }

    pub fn insert_route(&self, path: String, route: Route) {
        self.inner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .routes
            .insert(path, route);
    }

    pub fn get_entry(&self, canonical: &Path) -> Option<Arc<CachedFile>> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .get(canonical)
            .cloned()
    }

    /// Insert an entry if the byte budget allows. Returns the cached entry
    /// (existing or newly inserted), or None when the budget is exhausted.
    pub fn insert_entry(
        &self,
        canonical: PathBuf,
        entry: Arc<CachedFile>,
    ) -> Option<Arc<CachedFile>> {
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = inner.entries.get(&canonical) {
            return Some(existing.clone());
        }
        let cost = entry.approx_bytes();
        let allowed = self.max_bytes == usize::MAX
            || inner
                .bytes
                .checked_add(cost)
                .is_some_and(|total| total <= self.max_bytes);
        if !allowed {
            return None;
        }
        inner.bytes = inner.bytes.saturating_add(cost);
        inner.entries.insert(canonical, entry.clone());
        Some(entry)
    }

    pub fn clear(&self) {
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        inner.routes.clear();
        inner.entries.clear();
        inner.bytes = 0;
    }
}

fn gzip_compress(data: &[u8]) -> Bytes {
    let mut encoder = flate2::write::GzEncoder::new(
        Vec::with_capacity(data.len() / 3),
        flate2::Compression::default(),
    );
    if encoder.write_all(data).is_err() {
        return Bytes::new();
    }
    match encoder.finish() {
        Ok(out) => Bytes::from(out),
        Err(_) => Bytes::new(),
    }
}

fn brotli_compress(data: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(data.len() / 3);
    {
        let mut writer = brotli::CompressorWriter::new(&mut out, 4096, BROTLI_QUALITY, 22);
        if writer.write_all(data).is_err() {
            return Bytes::new();
        }
    }
    Bytes::from(out)
}

/// File extensions worth compressing and eligible for precompressed siblings.
pub fn is_compressible_path(path: &str) -> bool {
    let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "html"
            | "htm"
            | "js"
            | "mjs"
            | "css"
            | "json"
            | "svg"
            | "txt"
            | "xml"
            | "wasm"
            | "map"
            | "webmanifest"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compresses_small_payloads() {
        let data = vec![b'a'; 4096];
        for out in [gzip_compress(&data), brotli_compress(&data)] {
            assert!(!out.is_empty());
            assert!(out.len() < data.len() / 2);
        }
    }

    #[test]
    fn classifies_compressible_paths() {
        assert!(is_compressible_path("app.js"));
        assert!(is_compressible_path("index.html"));
        assert!(!is_compressible_path("logo.png"));
        assert!(!is_compressible_path("font.woff2"));
    }
}
