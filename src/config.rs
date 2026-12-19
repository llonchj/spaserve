use anyhow::{bail, Context, Result};
use clap::{ArgAction, Parser};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Minimal static SPA server with env templating, dev watch, OpenTelemetry and graceful shutdown.
#[derive(Debug, Clone, Parser)]
#[command(name = "spaserve", version, about)]
pub struct Cli {
    /// Directory containing the built SPA.
    #[arg(long, env = "SPASERVE_ROOT", default_value = "./public")]
    pub root: PathBuf,

    /// Listen address for HTTP traffic.
    #[arg(long, env = "SPASERVE_ADDR", default_value = "0.0.0.0:8080")]
    pub addr: SocketAddr,

    /// Listen address for admin endpoints (/live, /ready, /metrics).
    #[arg(long, env = "SPASERVE_ADMIN_ADDR", default_value = "127.0.0.1:9090")]
    pub admin_addr: SocketAddr,

    /// Index file served for directory requests.
    #[arg(long, env = "SPASERVE_INDEX", default_value = "index.html")]
    pub index: String,

    /// SPA fallback file for client routes. Empty string disables fallback.
    #[arg(long, env = "SPASERVE_FALLBACK", default_value = "index.html")]
    pub fallback: String,

    /// Cache-Control header for static assets.
    #[arg(
        long,
        env = "SPASERVE_CACHE_CONTROL",
        default_value = "public, max-age=3600"
    )]
    pub cache_control: String,

    /// Enable gzip and brotli response compression.
    #[arg(
        long,
        env = "SPASERVE_COMPRESSION",
        default_value_t = true,
        action = ArgAction::Set
    )]
    pub compression: bool,

    /// Cache static files and compressed variants in memory (disable behind a CDN or caching proxy).
    #[arg(
        long,
        env = "SPASERVE_MEMORY_CACHE",
        default_value_t = true,
        action = ArgAction::Set
    )]
    pub memory_cache: bool,

    /// Maximum memory budget for the in-memory file cache in MiB (0 = unlimited).
    #[arg(long, env = "SPASERVE_MEMORY_CACHE_MAX_MB", default_value_t = 256)]
    pub memory_cache_max_mb: u64,

    /// Watch the root directory and re-render templates on change (development).
    #[arg(
        long,
        env = "SPASERVE_WATCH",
        default_value_t = false,
        action = ArgAction::Set
    )]
    pub watch: bool,

    /// Graceful shutdown timeout in seconds.
    #[arg(long, env = "SPASERVE_GRACEFUL_TIMEOUT", default_value_t = 10)]
    pub graceful_timeout: u64,

    /// Log output format: text or json.
    #[arg(long, env = "SPASERVE_LOG_FORMAT", default_value = "text")]
    pub log_format: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub root: PathBuf,
    pub addr: SocketAddr,
    pub admin_addr: SocketAddr,
    pub index: String,
    pub fallback: Option<String>,
    pub cache_control: String,
    pub compression: bool,
    pub memory_cache: bool,
    pub memory_cache_max_bytes: usize,
    pub watch: bool,
    pub graceful_timeout: u64,
    pub log_json: bool,
}

impl Config {
    pub fn from_cli(cli: Cli) -> Result<Self> {
        let root = std::fs::canonicalize(&cli.root)
            .with_context(|| format!("root directory {} does not exist", cli.root.display()))?;
        if !root.is_dir() {
            bail!("root {} is not a directory", root.display());
        }
        let fallback = if cli.fallback.trim().is_empty() {
            None
        } else {
            Some(cli.fallback.clone())
        };
        if let Some(fb) = &fallback {
            let p = root.join(fb);
            if !p.is_file() {
                bail!(
                    "fallback file {} does not exist under root {}",
                    fb,
                    root.display()
                );
            }
        }
        if cli.index.trim().is_empty() {
            bail!("index cannot be empty");
        }
        // 0 means unlimited.
        let memory_cache_max_bytes = if cli.memory_cache_max_mb == 0 {
            usize::MAX
        } else {
            usize::try_from(cli.memory_cache_max_mb.saturating_mul(1024 * 1024))
                .unwrap_or(usize::MAX)
        };
        let log_json = match cli.log_format.as_str() {
            "json" => true,
            "text" => false,
            other => bail!("unknown log format {other:?}; expected text or json"),
        };
        Ok(Self {
            root,
            addr: cli.addr,
            admin_addr: cli.admin_addr,
            index: cli.index,
            fallback,
            cache_control: cli.cache_control,
            compression: cli.compression,
            memory_cache: cli.memory_cache,
            memory_cache_max_bytes,
            watch: cli.watch,
            graceful_timeout: cli.graceful_timeout,
            log_json,
        })
    }

    /// Absolute path inside the root for a relative path, or None if it escapes root.
    pub fn resolve(&self, rel: &Path) -> Option<PathBuf> {
        let joined = self.root.join(rel);
        if joined.starts_with(&self.root) {
            Some(joined)
        } else {
            None
        }
    }
}
