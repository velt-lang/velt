//! The `build` object of `package.velt`: how the package's program is built.

use super::{Reader, Value};
use crate::manifest::{check_cpu, schema, BuildConfig, WasmConfig};

impl Reader<'_> {
    pub(super) fn build(&mut self, value: &Value) -> Option<BuildConfig> {
        let mut config = BuildConfig::default();
        for (key, v) in self.object(value, "`build`")? {
            match key.name.as_str() {
                "cpu" => {
                    if let Some(s) = self.string(v, "cpu") {
                        self.check(check_cpu(s), v.span);
                        config.cpu = Some(s.to_string());
                    }
                }
                "wasm" => config.wasm = self.build_wasm(v),
                _ => self.unknown_key(key, schema::BUILD),
            }
        }
        Some(config)
    }

    fn build_wasm(&mut self, value: &Value) -> Option<WasmConfig> {
        let mut config = WasmConfig::default();
        for (key, v) in self.object(value, "`build.wasm`")? {
            match key.name.as_str() {
                "threads" => config.threads = self.bool(v, "build.wasm.threads"),
                _ => self.unknown_key(key, schema::WASM),
            }
        }
        Some(config)
    }
}
