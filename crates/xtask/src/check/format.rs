//! The gate's `cargo fmt --check` (`crate::rustfmt`, which says why it isn't cargo's own).

use std::time::Instant;

impl super::Gate<'_> {
    pub(super) fn format(&mut self) -> Result<(), String> {
        let name = "cargo fmt --check";
        println!("\x1b[36m==> {name}\x1b[0m");
        if self.dry_run {
            println!("    rustfmt --check <every target of the workspace>");
            return Ok(());
        }
        let start = Instant::now();
        let formatted = crate::rustfmt::check(self.root, &[]);
        let secs = start.elapsed().as_secs();
        self.timings.push((name.to_string(), secs));
        if !formatted {
            self.summary();
            return Err(format!("FAILED: {name}: run `cargo fmt --all`"));
        }
        println!("\x1b[32m    ok ({secs}s)\x1b[0m");
        Ok(())
    }
}
