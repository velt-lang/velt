//! Decoding `dependencies` and `devDependencies`.

use std::collections::BTreeMap;

// Through `read.rs`, which has them for all its parts.
use super::{
    check_dependency, check_dependency_name, schema, Dependency, DetailedDependency, Manifest,
    Reader, Value, ValueKind,
};

impl Reader<'_> {
    /// What only `devDependencies` may not have: a name of `dependencies`, or the package's own.
    pub(super) fn dev_dependencies(&mut self, value: &Value, manifest: &Manifest) {
        let ValueKind::Object(fields) = &value.kind else {
            return;
        };
        let dev = fields.iter().find(|(k, _)| k.name == "devDependencies");
        let Some((
            _,
            Value {
                kind: ValueKind::Object(entries),
                ..
            },
        )) = dev
        else {
            return;
        };
        for (key, _) in entries {
            if manifest.dependencies.contains_key(&key.name) {
                self.error(
                    format!(
                        "`{}` is in `dependencies` and in `devDependencies`: a dependency the package itself imports is in `dependencies` alone",
                        key.name
                    ),
                    key.span,
                );
            } else if key.name == manifest.package.name {
                self.error(
                    format!("`{}` is this package: it can't depend on itself", key.name),
                    key.span,
                );
            }
        }
    }

    /// The entries of `field`, `dependencies` or `devDependencies`.
    pub(super) fn dependencies(
        &mut self,
        value: &Value,
        field: &str,
    ) -> BTreeMap<String, Dependency> {
        let mut out = BTreeMap::new();
        let what = format!("`{field}`");
        for (key, v) in self.object(value, &what).unwrap_or_default() {
            self.check(check_dependency_name(&key.name), key.span);
            let dep = match &v.kind {
                ValueKind::Str(req) => Dependency::Version(req.clone()),
                ValueKind::Object(fields) => {
                    let mut detailed = DetailedDependency::default();
                    for (k, fv) in fields {
                        if k.name == "strip" {
                            detailed.strip = self.small_integer(fv, "strip");
                            continue;
                        }
                        let slot = match k.name.as_str() {
                            "version" => &mut detailed.version,
                            "path" => &mut detailed.path,
                            "git" => &mut detailed.git,
                            "branch" => &mut detailed.branch,
                            "tag" => &mut detailed.tag,
                            "rev" => &mut detailed.rev,
                            "url" => &mut detailed.url,
                            "sha256" => &mut detailed.sha256,
                            _ => {
                                self.unknown_key(k, schema::DEPENDENCY);
                                continue;
                            }
                        };
                        *slot = self.string(fv, &k.name).map(str::to_string);
                    }
                    Dependency::Detailed(detailed)
                }
                other => {
                    self.error(
                        format!(
                            "dependency `{}` must be a version requirement or an object, not {}",
                            key.name,
                            other.describe()
                        ),
                        v.span,
                    );
                    continue;
                }
            };
            self.check(check_dependency(&key.name, &dep), v.span);
            out.insert(key.name.clone(), dep);
        }
        out
    }
}
