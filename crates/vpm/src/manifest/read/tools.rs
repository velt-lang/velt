//! Decoding `tools` of `package.velt` ([`crate::manifest::tools`]), with each check located at the key
//! or value it rejects.

use super::{schema, Reader, Value, ValueKind};
use crate::manifest::check_description;
use crate::manifest::tools::{alike, check_entry, check_name, Tool, Tools};

impl Reader<'_> {
    /// `tools`: name → its file, or an object with its file and what it does.
    pub(super) fn tools(&mut self, value: &Value) -> Tools {
        let mut out = Tools::new();
        for (key, v) in self.object(value, "`tools`").unwrap_or_default() {
            self.check(check_name(&key.name), key.span);
            if let Some(tool) = self.tool(&key.name, v) {
                out.insert(key.name.clone(), tool);
            }
        }
        if let Some((name, other)) = alike(out.keys()) {
            self.error(
                format!("the tools `{other}` and `{name}` differ only in `-` and `_`: rename one"),
                value.span,
            );
        }
        out
    }

    fn tool(&mut self, name: &str, value: &Value) -> Option<Tool> {
        if let ValueKind::Str(entry) = &value.kind {
            self.check(check_entry(entry), value.span);
            return Some(Tool {
                entry: entry.clone(),
                description: None,
            });
        }
        if !matches!(value.kind, ValueKind::Object(_)) {
            self.error(
                format!(
                    "`{name}` must be a file or an object with its `entry`, not {}",
                    value.kind.describe()
                ),
                value.span,
            );
            return None;
        }
        let (mut entry, mut description) = (None, None);
        for (key, v) in self.object(value, name).unwrap_or_default() {
            match key.name.as_str() {
                "entry" => {
                    if let Some(s) = self.string(v, "entry") {
                        self.check(check_entry(s), v.span);
                        entry = Some(s.to_string());
                    }
                }
                "description" => {
                    if let Some(s) = self.string(v, "description") {
                        self.check(check_description(s), v.span);
                        description = Some(s.to_string());
                    }
                }
                _ => self.unknown_key(key, schema::TOOL),
            }
        }
        if entry.is_none() {
            self.error(format!("the tool `{name}` needs an `entry`"), value.span);
        }
        Some(Tool {
            entry: entry?,
            description,
        })
    }
}
