//! The event `local`: which `package.local.velt` files the session builds with.

use std::path::PathBuf;

use super::words::{event, text};
use super::Control;
use crate::dev::local_files::root_of;

impl Control {
    /// Says what the local files changed in the build under way, when that is another thing than before.
    pub(super) fn say_in_force(&mut self) {
        let input = self.args.build.input.as_deref();
        let Some(root) = root_of(input).filter(|_| !self.local.held().is_empty()) else {
            return;
        };
        let target = (self.args.build.target.clone()).unwrap_or_else(velt_codegen_cl::host_triple);
        let opts = vpm::OpenOptions {
            target: Some(&target),
            locked: self.args.build.locked,
        };
        let Ok(Some(opened)) = vpm::record::installed(&root, opts) else {
            return;
        };
        if opened.local.line != self.said {
            self.say_local(&opened.local.files, &[], opened.local.line.as_deref());
            self.said = opened.local.line;
        }
    }

    /// The event itself: the `files` that are in force, and those that appeared and are not.
    pub(super) fn say_local(
        &mut self,
        files: &[PathBuf],
        later: &[PathBuf],
        message: Option<&str>,
    ) {
        let list = |files: &[PathBuf]| {
            let files: Vec<String> = files.iter().map(|f| text(&f.to_string_lossy())).collect();
            format!("[{}]", files.join(","))
        };
        let fields = [
            ("files", list(files)),
            ("later", list(later)),
            ("message", message.map_or_else(|| "null".into(), text)),
        ];
        self.out.send(event("local", &fields));
    }
}
