//! Dependencies from a release archive at a URL, pinned by its SHA-256 (#2367 section 1):
//! `{ url: "https://…/vue-3.6.0.tar.gz", sha256: "…", strip: 1, path: "packages/vue" }`.
//! `packages/vpm/src/url/` downloads and extracts them; here are the manifest's fields.

use crate::manifest::{Dependency, DetailedDependency};

/// Where a url package comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UrlSpec {
    pub url: String,
    /// Lowercase hex.
    pub sha256: String,
    /// Leading directories removed.
    pub strip: u32,
    /// The package's directory in the (stripped) archive, `/`-separated.
    pub subdir: Option<String>,
}

impl UrlSpec {
    /// How the spec reads in messages: `https://…/x.tar.gz (sha256 0123abcd…), path x`.
    pub fn describe(&self) -> String {
        let strip = match self.strip {
            0 => String::new(),
            n => format!(", strip {n}"),
        };
        let path = (self.subdir.as_ref())
            .map(|d| format!(", path {d}"))
            .unwrap_or_default();
        format!(
            "{} (sha256 {}…){strip}{path}",
            self.url.escape_default(),
            self.sha256.get(..12).unwrap_or(&self.sha256)
        )
    }
}

/// Whether `s` is a SHA-256 in lowercase hex.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Dependency {
    /// The url source, if this is a url dependency.
    pub fn url_spec(&self) -> Option<UrlSpec> {
        let Dependency::Detailed(d) = self else {
            return None;
        };
        Some(UrlSpec {
            url: d.url.clone()?,
            sha256: d.sha256.clone().unwrap_or_default(),
            strip: d.strip.unwrap_or(0),
            subdir: d.path.clone(),
        })
    }
}

/// `Err` unless `url` may be downloaded: `https`, or `http` to this machine; no credentials, and
/// nothing [`crate::source_url`] refuses when it compares a URL (an `allowNative` prefix matches
/// it as written).
pub fn check_url(url: &str) -> Result<(), String> {
    // One spelling of the scheme: a check that matched only one case would let `HTTPS://…`
    // past the comparison's checks.
    let scheme = url.split_once("://").map(|(s, _)| s);
    if scheme.is_some_and(|s| s != s.to_ascii_lowercase()) {
        return Err(format!("`{url}`: write the scheme in lowercase"));
    }
    // The comparison's checks first: they say what is wrong (credentials, an escape) where the
    // download's would only say the URL can't be fetched. `http` is checked as `https`, and
    // messages name the URL as written.
    let as_https = match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    };
    if as_https.starts_with("https://") {
        crate::source_url::check_downloadable(&as_https).map_err(|e| e.replace(&as_https, url))?;
    }
    crate::url_host::check_download_url(url)
}

/// The url fields of dependency `name`: `sha256` and `strip` only with `url`, `sha256` required
/// and a SHA-256, `url` not with `git`, and `path` a directory inside the archive.
pub(crate) fn check_fields(name: &str, d: &DetailedDependency) -> Result<(), String> {
    let named = |e: String| format!("dependency `{name}`: {e}");
    let Some(url) = &d.url else {
        return match (&d.sha256, &d.strip) {
            (Some(_), _) => Err(named("`sha256` needs a `url`".into())),
            (_, Some(_)) => Err(named("`strip` needs a `url`".into())),
            _ => Ok(()),
        };
    };
    if d.git.is_some() {
        return Err(named(
            "`url` and `git` both name where it comes from; keep one".into(),
        ));
    }
    if d.branch.is_some() || d.tag.is_some() || d.rev.is_some() {
        return Err(named(
            "`branch`, `tag` and `rev` are for `git`, not `url`".into(),
        ));
    }
    check_url(url).map_err(named)?;
    match &d.sha256 {
        None => {
            return Err(named(format!(
                "a `url` needs its `sha256`, so the archive can't change under the lock (`velt add {url}` writes it)"
            )))
        }
        Some(h) if !is_sha256(h) => {
            return Err(named(format!(
                "`sha256` must be 64 lowercase hex digits, not `{h}`"
            )))
        }
        Some(_) => {}
    }
    if let Some(path) = &d.path {
        if !is_inner_path(path) {
            return Err(named(format!(
                "with `url`, `path` is a `/`-separated directory inside the archive, not `{path}`"
            )));
        }
    }
    Ok(())
}

/// A plain relative directory on every OS: no root, drive, `.`, `..` or backslash.
fn is_inner_path(path: &str) -> bool {
    path.split('/')
        .all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(['\\', ':']))
}

#[cfg(test)]
mod tests;
