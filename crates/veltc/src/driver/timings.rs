//! The text of `velt build --timings`.

use std::time::Duration;

use velt_common::work_counts;

use super::{memory, Session};

impl Session {
    /// An empty session of a `velt dev` reload: its timings count from here, not from the start of
    /// the process, which has built other versions before.
    pub fn of_reload() -> Self {
        Session {
            before: memory::Before::now(),
            ..Self::default()
        }
    }

    /// What this command's compiler did, in whole numbers (`velt_common::work_counts`), with
    /// `VELT_COUNTS=1`: a line each, `velt-counts: <number> <what>`. Empty without.
    /// All but the rounds are of the whole process, which for a command is the same.
    pub fn render_counts(&self) -> String {
        if std::env::var_os("VELT_COUNTS").is_none_or(|v| v.is_empty()) {
            return String::new();
        }
        if !work_counts::COUNTED {
            return "velt-counts: only a debug build of the compiler counts\n".to_string();
        }
        let rounds = velt_sema::check_rounds().saturating_sub(self.before.rounds);
        let asked = [
            ("rounds", rounds),
            ("std lines loaded", self.lines_loaded().0),
            ("std functions checked", velt_sema::std_bodies()),
        ];
        let counted = work_counts::Work::ALL.map(|w| (w.name(), work_counts::done(w) as usize));
        let line = |(what, n): (&str, usize)| format!("velt-counts: {n} {what}\n");
        asked.into_iter().chain(counted).map(line).collect()
    }

    /// The lines loaded of std's files, and of all: each file is counted once in either.
    pub(super) fn lines_loaded(&self) -> (usize, usize) {
        let counts: Vec<usize> = (self.sm.files()).map(|(_, f)| lines(f)).collect();
        let std = (self.std_files.iter()).map(|f| counts.get(f.0 as usize).copied().unwrap_or(0));
        (std.sum(), counts.iter().sum())
    }

    /// Per-stage timing report for `--verbose` (with each stage's breakdown for `--timings`).
    pub fn render_timings(&self) -> String {
        let total: Duration = self.timings.iter().map(|(_, d)| *d).sum();
        let mut s = String::new();
        let mut readings = self.memory.iter().peekable();
        // The CPU time at the end of the stage before (from the session's start for the first).
        let mut cpu_before = self.before.cpu;
        for (name, d) in self
            .timings
            .iter()
            .map(|(n, d)| (*n, *d))
            .chain([("total", total)])
        {
            let reading = readings.next_if(|(n, _)| *n == name).map(|(_, r)| *r);
            s.push_str(&format!(
                "velt: {name:<8} {:>9.3} ms",
                d.as_secs_f64() * 1e3
            ));
            let cpu_now = reading.and_then(|r| r.cpu);
            let cpu = match name {
                // The whole session's, to the last stage's end.
                "total" => (self.memory.last().and_then(|(_, r)| r.cpu))
                    .map(|c| c.saturating_sub(self.before.cpu)),
                _ => cpu_now.map(|c| c.saturating_sub(cpu_before)),
            };
            cpu_before = cpu_now.unwrap_or(cpu_before);
            match self.cached {
                Some((found, of, what)) if name == "codegen" => {
                    let cpu = cpu.map(|c| format!("; cpu {:.0} ms", c.as_secs_f64() * 1e3));
                    s.push_str(&format!(
                        "  ({found} of {of} {what} from the build cache{})\n",
                        cpu.unwrap_or_default()
                    ));
                }
                _ if name == "stamp" && !self.timings.iter().any(|(n, _)| *n == "parse") => {
                    s.push_str("  (unchanged: nothing to compile)\n");
                }
                _ => s.push_str(&memory::line_end(reading, cpu)),
            }
            if let (Some(clang), "codegen") = (&self.clang, name) {
                s.push_str(&format!("velt:   compiled by {clang}\n"));
            }
            let steps = self.details.iter().filter(|(stage, ..)| *stage == name);
            for (_, step, d) in steps.filter(|_| self.show_details) {
                s.push_str(&format!(
                    "velt:   {step:<14} {:>9.3} ms\n",
                    d.as_secs_f64() * 1e3
                ));
            }
        }
        // Nothing loaded (a stamp said the build is unchanged): nothing to say about it.
        if !self.std_files.is_empty() {
            let (std_lines, all) = self.lines_loaded();
            s.push_str(&format!("velt: {std_lines} std lines loaded\n"));
            // The rest: the program's own modules, its packages' and generated code, so a report
            // shows how much of what a build checks is std (#2943).
            s.push_str(&format!(
                "velt: {} other lines loaded\n",
                all.saturating_sub(std_lines)
            ));
            s.push_str(&format!(
                "velt: {} sema rounds\n",
                velt_sema::check_rounds().saturating_sub(self.before.rounds)
            ));
            if let Some(n) = self.whole_again {
                s.push_str(&format!(
                    "velt: checked again whole for {n} error(s) found with std's unit\n"
                ));
            }
        }
        s
    }
}

/// The lines of `file`, none for a file whose text is read on its first use and wasn't (std's
/// files a check by units has stubs of: not loaded).
fn lines(file: &velt_common::SourceFile) -> usize {
    match file.is_unread() {
        true => 0,
        false => line_count(file.text()),
    }
}

/// `text.lines().count()`, from its newline bytes, counted into a byte per chunk of 240: the
/// compiler compares and adds 16 bytes at a time. `lines()`, or a count into `usize` (each byte
/// widened to 64 bits, 4 at a time), cost 18M instructions of every `-v` check of 10k lines
/// (#5249).
fn line_count(text: &str) -> usize {
    let newlines: usize = (text.as_bytes().chunks(240))
        .map(|c| usize::from(c.iter().map(|&b| u8::from(b == b'\n')).sum::<u8>()))
        .sum();
    newlines + usize::from(!text.is_empty() && !text.ends_with('\n'))
}

#[cfg(test)]
mod tests {
    use super::line_count;

    #[test]
    fn line_count_is_the_count_of_lines() {
        let texts = [
            "",
            "\n",
            "\n\n",
            "a",
            "a\n",
            "a\nb",
            "a\nb\n",
            "a\r\nb\r\n",
            "a\r\nb",
            "\r",
            "\r\n",
            "a\n\n\nb",
            "é\nü",
            "\n\na",
        ];
        // Across chunks, and chunks of nothing but newlines.
        let long = [
            "\n".repeat(600),
            "ab\n".repeat(500),
            "x".repeat(1000) + "\ny",
        ];
        for text in texts.iter().copied().chain(long.iter().map(String::as_str)) {
            assert_eq!(line_count(text), text.lines().count(), "{text:?}");
        }
    }
}
