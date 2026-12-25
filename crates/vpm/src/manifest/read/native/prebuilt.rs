//! `native.prebuilt` (velt-lang/velt#2473): where a package's release has its prebuilt libraries.
//! And reading a package that is installed, which a newer velt may have published.
//! `packages/registry-core/src/manifest/prebuilt_url.velt` has the same rules.

use velt_common::{Diagnostics, FileId};

use crate::manifest::read::{read_data, Reader, Value, PACKAGE_SHAPE};
use crate::manifest::Manifest;

const VERSION: &str = "{version}";
const TRIPLE: &str = "{triple}";

impl Manifest {
    /// [`Manifest::read`] for a package that is installed: a newer velt may have published it, for
    /// targets this one doesn't know.
    pub(crate) fn read_installed(file: FileId, src: &str) -> Result<Manifest, Diagnostics> {
        read_data(file, src, &PACKAGE_SHAPE, |r, v| {
            r.installed = true;
            r.manifest(v)
        })
        .map(|(manifest, _)| manifest)
    }
}

impl Reader<'_> {
    /// `prebuilt: { url: string }`; an object, so it can grow.
    pub(in crate::manifest::read) fn prebuilt(&mut self, value: &Value) -> Option<String> {
        let mut url = None;
        let mut given = false;
        for (key, v) in self.object(value, "`prebuilt`")? {
            if key.name != "url" {
                if !self.installed {
                    self.unknown_key(key, crate::manifest::schema::PREBUILT);
                }
                continue;
            }
            given = true;
            if let Some(s) = self.string(v, "url") {
                self.check(check_prebuilt_url(s), v.span);
                url = Some(s.to_string());
            }
        }
        if !given {
            self.error(
                "`prebuilt` needs `url`, where the release has the libraries",
                value.span,
            );
        }
        url
    }
}

/// `Err` unless `template` names one file, which velt may download, for each version and target.
fn check_prebuilt_url(template: &str) -> Result<(), String> {
    for placeholder in [VERSION, TRIPLE] {
        if template.matches(placeholder).count() != 1 {
            return Err(format!(
                "`native.prebuilt.url` must have `{placeholder}` once: each version and target has a file of its own"
            ));
        }
    }
    let url = template
        .replace(VERSION, "1.0.0")
        .replace(TRIPLE, "x86_64-unknown-linux-gnu");
    if url.contains(['{', '}']) {
        return Err(format!(
            "`native.prebuilt.url` has a placeholder that isn't `{VERSION}` or `{TRIPLE}`"
        ));
    }
    if url.contains(['?', '#']) {
        return Err("`native.prebuilt.url` can't have a query or a fragment".into());
    }
    if !template
        .rsplit('/')
        .next()
        .is_some_and(|file| file.contains(TRIPLE))
    {
        return Err(format!(
            "`native.prebuilt.url` must have `{TRIPLE}` in its file name"
        ));
    }
    crate::url_source::check_url(&url)
}
