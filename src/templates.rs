use anyhow::{bail, Context, Result};
use bytes::Bytes;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Rendered templates keyed by request path (e.g. `/config.js`).
pub type Templates = HashMap<String, Bytes>;

/// Walk `root` and render every file ending in `.template`.
///
/// `config.js.template` is served as `/config.js`. Placeholders use `${VAR}`
/// or `${VAR:-default}`. A missing variable without a default is an error.
pub fn load(root: &Path) -> Result<Templates> {
    let mut out = HashMap::new();
    collect(root, root, &mut out)?;
    Ok(out)
}

fn collect(root: &Path, dir: &Path, out: &mut Templates) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect(root, &path, out)?;
        } else if file_type.is_file() {
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(stripped) = name.strip_suffix(".template") else {
                continue;
            };
            if stripped.is_empty() {
                continue;
            }
            let rel = path.strip_prefix(root)?;
            let rel_dir = rel.parent().unwrap_or_else(|| Path::new(""));
            let output_rel: PathBuf = rel_dir.join(stripped);
            let key = format!("/{}", output_rel.to_string_lossy().replace('\\', "/"));
            let raw = std::fs::read(&path)?;
            let text = String::from_utf8(raw)
                .with_context(|| format!("template {} is not valid UTF-8", path.display()))?;
            let rendered =
                render(&text).with_context(|| format!("rendering {}", path.display()))?;
            out.insert(key, Bytes::from(rendered));
        }
    }
    Ok(())
}

/// Render `${VAR}` and `${VAR:-default}` placeholders from the process environment.
pub fn render(input: &str) -> Result<String> {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("${") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        let Some(end) = after.find('}') else {
            bail!("unterminated ${{...}} placeholder");
        };
        let expr = &after[..end];
        let (name, default) = match expr.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (expr, None),
        };
        let name = name.trim();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            bail!("invalid placeholder ${{{expr}}}");
        }
        match std::env::var(name) {
            Ok(value) => out.push_str(&value),
            Err(_) => match default {
                Some(default) => out.push_str(default),
                None => bail!(
                    "environment variable {name} is not set (use ${{{name}:-default}} for an optional value)"
                ),
            },
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn renders_defaults() {
        let out =
            render("a=${SPASERVE_TEST_MISSING:-fallback} b=${SPASERVE_TEST_MISSING:-}").unwrap();
        assert_eq!(out, "a=fallback b=");
    }

    #[test]
    fn errors_on_missing_without_default() {
        assert!(render("${SPASERVE_TEST_MISSING_XYZ}").is_err());
    }

    #[test]
    fn errors_on_unterminated() {
        assert!(render("${OOPS").is_err());
    }
}
