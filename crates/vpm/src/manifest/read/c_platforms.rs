//! Decoding `platforms` of a C library built from `sources`: what the targets with a build
//! condition compile and link besides the library's own lists.

use super::native::{check_framework, check_system_library, check_target_condition};
use super::{Reader, Value, ValueKind};
use crate::manifest::CPlatformConfig;

impl Reader<'_> {
    /// `platforms: { <condition>: { sources?, defines?, includes?, links? } }`, in the order
    /// written. Only an entry whose condition a native target can have is kept.
    pub(super) fn c_platforms(&mut self, value: &Value) -> Vec<(String, CPlatformConfig)> {
        let mut out = Vec::new();
        let Some(entries) = self.object(value, "`platforms`") else {
            return out;
        };
        for (cond, v) in entries {
            let condition = check_target_condition(&cond.name);
            let known = condition.is_ok();
            self.check(condition, cond.span);
            let Some(fields) = self.object(v, "a `platforms` entry") else {
                continue;
            };
            let mut platform = CPlatformConfig::default();
            for (key, f) in fields {
                match key.name.as_str() {
                    "sources" => platform.sources = self.c_sources(f, Some(&cond.name)),
                    "defines" => platform.defines = self.c_defines(f),
                    "includes" => platform.includes = self.c_includes(f),
                    "links" => platform.links = self.c_links(f, &cond.name),
                    _ => self.unknown_key(key, crate::manifest::schema::C_PLATFORM),
                }
            }
            if known {
                out.push((cond.name.clone(), platform));
            }
        }
        out
    }

    /// `links` under `condition`: system libraries, as `system` names them (`framework:` only
    /// under `darwin`). Only names that pass are kept, so none reaches a link as a flag.
    fn c_links(&mut self, f: &Value, condition: &str) -> Vec<String> {
        let mut out = Vec::new();
        let ValueKind::Array(elems) = &f.kind else {
            self.error(
                format!("`links` must be an array, not {}", f.kind.describe()),
                f.span,
            );
            return out;
        };
        for elem in elems {
            if let Some(text) = self.string(elem, "a system library") {
                let checked =
                    check_system_library(text).and_then(|()| check_framework(condition, text));
                if checked.is_ok() {
                    out.push(text.to_string());
                }
                self.check(checked, elem.span);
            }
        }
        out
    }
}
