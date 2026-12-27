//! A run of relative imports in one module, resolved in order before reading their files.
//! Only reads and parses can run ahead. The loader still owns path identity, numbering,
//! diagnostics and the queue. A parse with a wrong file number is discarded in its entirety.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::{Loader, Origin, Pending, Request};
use velt_common::FileId;
use velt_syntax::{ast, Parsed, PARSER_STACK_BYTES};
use vpm::probe;

/// Starting threads for a few imports costs more than parsing them. Count distinct new
/// files too, so many spellings of a file or a cycle cannot start threads on their own.
pub(crate) const MIN_FILES: usize = 16;

pub(crate) fn threads() -> usize {
    #[cfg(test)]
    if let Some(n) = tests::threads() {
        return n;
    }
    let available = thread::available_parallelism().map_or(1, usize::from);
    std::env::var("VELT_SEMA_THREADS")
        .ok()
        .and_then(|n| n.trim().parse::<usize>().ok())
        .filter(|&n| n != 0)
        .unwrap_or(8)
        .min(available)
}

pub(crate) struct Prepared {
    file: FileId,
    parsed: Box<Parsed>,
}

impl Prepared {
    pub(crate) fn for_file(self, file: FileId) -> Option<Box<Parsed>> {
        // A read error, a module name clash or a package's .d.ts files can change
        // the next number. The same source has already gone into the source map.
        if self.file != file {
            #[cfg(test)]
            tests::reparsed();
            if std::env::var_os("VELT_LOADER_STATS").is_some() {
                eprintln!("velt: loader reparse {:?} as {:?}", self.file, file);
            }
            return None;
        }
        Some(self.parsed)
    }
}

/// Keep each read's observations with the text they describe until its turn.
pub(super) struct Read {
    result: std::io::Result<(String, Prepared)>,
    seen: Option<probe::Seen>,
}

impl Read {
    pub(super) fn take(self) -> std::io::Result<(String, Option<Prepared>)> {
        if let Some(seen) = self.seen {
            probe::merge(seen);
        }
        self.result.map(|(src, parsed)| (src, Some(parsed)))
    }
}

impl Loader<'_, '_> {
    pub(crate) fn prepare_siblings(
        &mut self,
        index: usize,
        imports: &[Request],
        threads: usize,
    ) -> Vec<Pending> {
        let relative = |(s, _, _, _): &&Request| s.starts_with("./") || s.starts_with("../");
        if !imports.iter().take(MIN_FILES).all(|item| relative(&item)) {
            return vec![];
        }
        let mut specs = HashSet::new();
        let mut pending = Vec::new();
        for (spec, span, _, written) in imports.iter().take_while(relative) {
            // A repeated specifier can reuse the earlier result, including its decision
            // whether a failed lookup needs to be repeated. Make that decision first.
            if !specs.insert(spec) || self.modules[index].imports.iter().any(|(s, _)| s == spec) {
                break;
            }
            let start = self.diags.len();
            let found = self.locate_import(index, spec, *span, *written);
            pending.push(Pending {
                found,
                diags: self.diags.split_off(start),
                read: None,
            });
        }
        let mut keys = HashSet::new();
        let mut jobs = vec![];
        let next = self.sm.files().count();
        for (i, pending) in pending.iter().enumerate() {
            if let Some(found) = &pending.found {
                if !matches!(found.origin, Origin::Std(_))
                    && !self.by_file.contains_key(&found.key)
                    && keys.insert(&found.key)
                {
                    let file = FileId((next + jobs.len()) as u32);
                    jobs.push(Job {
                        i,
                        file,
                        path: &found.file,
                    });
                }
            }
        }
        if jobs.len() >= MIN_FILES {
            if std::env::var_os("VELT_LOADER_STATS").is_some() {
                eprintln!(
                    "velt: loader batch {} files on {threads} threads",
                    jobs.len()
                );
            }
            let results = read_all(&jobs, threads, self.ambient.defines());
            for (i, read) in results {
                pending[i].read = Some(read);
            }
        }
        pending
    }
}

struct Job<'a> {
    i: usize,
    file: FileId,
    path: &'a Path,
}

type Defines = std::collections::HashMap<String, ast::Lit>;

impl Job<'_> {
    fn read(&self, carried: &mut Option<probe::Carried>, defines: Option<&Defines>) -> Box<Read> {
        let read = || probe::read_to_string(self.path);
        let (src, seen) = match carried {
            Some(c) => {
                let (src, seen) = c.record(read);
                (src, Some(seen))
            }
            None => (read(), None),
        };
        let result = src.map(|src| {
            let opts = velt_syntax::ParseOptions {
                plain_ts: vpm::sources::is_plain_ts(self.path),
                tsx: self.path.extension().is_some_and(|s| s == "tsx"),
                defines,
            };
            let parsed = Box::new(velt_syntax::parse_with(self.file, &src, &opts));
            (
                src,
                Prepared {
                    file: self.file,
                    parsed,
                },
            )
        });
        Box::new(Read { result, seen })
    }
}

/// The calling thread works too. A failed spawn leaves its work on the same queue.
/// Join every worker before reporting a panic on the loading thread.
fn read_all(
    jobs: &[Job<'_>],
    threads: usize,
    defines: Option<&Defines>,
) -> Vec<(usize, Box<Read>)> {
    let next = AtomicUsize::new(0);
    #[cfg(test)]
    let hook = tests::hook();
    let work = |mut carried: Option<probe::Carried>| {
        let mut results = Vec::new();
        #[cfg(test)]
        if hook.skip_caller() {
            return Ok(results);
        }
        while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
            let run = || {
                #[cfg(test)]
                hook.before(job);
                job.read(&mut carried, defines)
            };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
                Ok(read) => results.push((job.i, read)),
                Err(_) => {
                    next.store(jobs.len(), Ordering::Relaxed);
                    return Err(job.path.to_path_buf());
                }
            }
        }
        Ok(results)
    };
    let parts = thread::scope(|scope| {
        let mut workers = vec![];
        for _ in 1..threads.min(jobs.len()) {
            let carried = probe::carry();
            let spawn = thread::Builder::new()
                .name("velt-loader".into())
                .stack_size(PARSER_STACK_BYTES)
                .spawn_scoped(scope, move || {
                    velt_syntax::with_stack_of(PARSER_STACK_BYTES, || work(carried))
                });
            if let Ok(handle) = spawn {
                #[cfg(test)]
                tests::spawned();
                workers.push(handle);
            }
        }
        let mut parts = vec![work(probe::carry())];
        for handle in workers {
            parts.push(
                handle
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e)),
            );
        }
        parts
    });
    let mut results = Vec::with_capacity(jobs.len());
    for part in parts {
        results.extend(
            part.unwrap_or_else(|path| {
                panic!("internal compiler error loading `{}`", path.display())
            }),
        );
    }
    results
}

#[cfg(test)]
mod tests;
