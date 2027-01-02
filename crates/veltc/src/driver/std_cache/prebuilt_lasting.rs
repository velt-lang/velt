//! `velt dev`'s second hook library ([`super`]): the modules that live as long as the process.
//!
//! **Which.** Those of whose object a running program holds something (`held` lines, `prebuilt_object::held`):
//! state of its own, as the executor's queues and stdout's buffers, or a function whose address it gives away. And
//! those that share a thread-local value with one of them, as a thread has one of each. Nothing else decides: it
//! is what a module's code does, whoever wrote it.
//!
//! **When.** A process takes the library with its first check that asks for a hook, or never. So the state is in one place
//! for all versions of its program:
//! - Where the library isn't there yet it is linked in the background, and this process has the modules
//!   compiled in to its end. The next one takes it.
//! - A module found later, whose object came into the cache since, is for the next start ([`super::has`]).
//! - A std file of its modules that is edited makes it another library. The version with the edit has the modules
//!   compiled in ([`refused`]), and restarts the program. The process it runs in has them so too.
//! - A process that runs another one's version takes that version's library ([`pin`]).
//!
//! **What the program and the objects share.** The objects take the words of their static atomics from the
//! program that links them (`static` lines). Here the library defines them, as it does the thread-local values, and
//! the JIT session's code takes them from there (velt_codegen_cl `dev/words.rs`). Of an object in two versions
//! (`prebuilt_pair.rs`) the library has the one for programs that catch panics: a save may bring the first catch.

use super::*;

/// The first part of the library's key.
const HEADER: &str = "velt lasting hook library 1";

/// Where this process has the lasting modules.
enum Process {
    /// No check has asked yet.
    Open,
    With(HookLibrary),
    /// Compiled into its versions.
    Without,
}

/// What the last check found.
struct State {
    process: Process,
    /// Its modules in the library; none: they are compiled in, or it asked for none.
    checked: Vec<&'static str>,
    refused: bool,
    /// The library it would have taken, which this process goes without.
    missed: Option<Key>,
}

static STATE: std::sync::Mutex<State> = std::sync::Mutex::new(State {
    process: Process::Open,
    checked: Vec::new(),
    refused: false,
    missed: None,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the last check found here ([`super::LastCheck`]).
pub(super) type Last = (Vec<&'static str>, bool, Option<Key>);

pub(super) fn last() -> Last {
    let state = state();
    (state.checked.clone(), state.refused, state.missed)
}

pub(super) fn put_back(last: Last) {
    let mut state = state();
    (state.checked, state.refused, state.missed) = last;
}

/// A check begins.
pub(super) fn begins() {
    let mut state = state();
    state.checked.clear();
    state.refused = false;
    state.missed = None;
}

/// The lasting library the last check took modules from.
pub(crate) fn library() -> Option<HookLibrary> {
    let state = state();
    match &state.process {
        Process::With(library) if !state.checked.is_empty() => Some(library.clone()),
        _ => None,
    }
}

/// The lasting library this process has.
pub(super) fn process_has() -> Option<HookLibrary> {
    match &state().process {
        Process::With(library) => Some(library.clone()),
        Process::Open | Process::Without => None,
    }
}

/// Did the last check take `module` from the lasting library?
pub(crate) fn has(module: &str) -> bool {
    state().checked.contains(&module)
}

/// Did the last check have to compile in what this process has in its lasting library? Then its version can't
/// go on with the running program's state, and restarts it.
pub(crate) fn refused() -> bool {
    state().refused
}

/// This process goes without the library the last check asked for: does the next one have it, as it is there now? `None`:
/// this process has it, or no check asked.
pub(crate) fn next_has() -> Option<bool> {
    let missed = state().missed?;
    Some((crate::build_cache::cache()?.path_of(LIB_KIND, &missed)).is_some())
}

/// This process runs a version that another one checked, with `library` or with its modules compiled in
/// ([`super::pin`]).
pub(crate) fn pin(library: Option<HookLibrary>) -> Result<(), String> {
    let Some(library) = library else {
        state().process = Process::Without;
        return Ok(());
    };
    if let Some(changed) = library_file_changed(&library.entries) {
        return Err(format!("{} changed", changed.display()));
    }
    velt_codegen_cl::load_lasting_library(&library.file, &library.symbols)?;
    entries().extend(library.entries.iter().cloned());
    state().process = Process::With(library);
    Ok(())
}

/// Of the modules `found`, which are lasting (module docs)?
pub(in super::super) fn which(found: &Modules) -> Vec<&'static str> {
    let values = |f: &Found| -> std::collections::HashSet<u64> {
        let calls = f
            .tls
            .iter()
            .filter_map(|s| velt_vir::tls::TlsCall::of_symbol(s));
        calls.map(|c| c.id()).collect()
    };
    let mut lasting: Vec<&'static str> = vec![];
    let mut theirs = std::collections::HashSet::new();
    loop {
        let more = (found.iter()).filter(|(m, f)| {
            !lasting.contains(m) && (!f.held.is_empty() || !theirs.is_disjoint(&values(f)))
        });
        let more: Vec<_> = more.collect();
        if more.is_empty() {
            return lasting;
        }
        for (m, f) in more {
            lasting.push(*m);
            theirs.extend(values(f));
        }
    }
}

impl Finder {
    /// The lasting modules `found`, from the library: loaded where this process takes it now. `Err`: they are
    /// compiled in, and why.
    pub(super) fn lasting(&self, found: Modules) -> Result<Modules, String> {
        let mut state = state();
        if found.is_empty() {
            // Its versions have them compiled in, and a later check may find objects.
            if matches!(state.process, Process::Open) {
                state.process = Process::Without;
            }
            state.refused = matches!(state.process, Process::With(_));
            return Ok(found);
        }
        let key = self.key_of(HEADER, &found)?;
        match &state.process {
            Process::Without => {
                state.missed = Some(key);
                return Err("this process began without their library".into());
            }
            Process::With(library) if library.still_has(&found).is_none() => {
                state.refused = true;
                return Err("their library is of other std files".into());
            }
            Process::With(library) => entries().extend(library.entries.iter().cloned()),
            Process::Open => match self.open(&found, key) {
                Ok(library) => state.process = Process::With(library),
                Err(why) => {
                    state.process = Process::Without;
                    state.missed = Some(key);
                    return Err(why);
                }
            },
        }
        state.checked = found.iter().map(|(m, _)| *m).collect();
        Ok(found)
    }

    /// Loads the library of `key`, or has it linked.
    fn open(&self, found: &Modules, key: Key) -> Result<HookLibrary, String> {
        let words = words(found);
        let file = self.linked_library(Link {
            objects: found.iter().map(|(_, f)| f.object.clone()).collect(),
            thread_locals: thread_locals(found),
            words: words.clone(),
            name: LASTING,
            ..self.link_of(key)?
        })?;
        let entry = |l: &String| l.split(' ').next().map(str::to_string);
        let mut symbols: Vec<String> = (found.iter())
            .flat_map(|(_, f)| f.entries.iter().filter_map(entry))
            .filter(|s| s.starts_with("velt_hook_") || s.starts_with(entries::PREFIX))
            .collect();
        symbols.extend(accessors(&thread_locals(found)));
        symbols.extend(
            words
                .iter()
                .filter_map(|w| Some(w.split_once('=')?.0.into())),
        );
        symbols.sort_unstable();
        symbols.dedup();
        velt_codegen_cl::load_lasting_library(&file, &symbols)
            .map_err(|e| format!("their library does not load: {e}"))?;
        let files = files_of(found);
        super::entries().extend(files.iter().cloned());
        Ok(HookLibrary {
            key: key.hex(),
            file,
            symbols,
            entries: files,
        })
    }
}

/// The words of state the objects of `found` import and `velt` has none of, as the link's arguments: each its
/// symbol, `=`, and the bytes it starts with, in hexadecimal.
pub(in super::super) fn words(found: &Modules) -> Vec<String> {
    let word = |s: &String| match s.split_once(' ') {
        Some((symbol, bytes)) => format!("{symbol}={bytes}"),
        // A process static: an `Atomic<u64>` that starts at 0 (`prebuilt_defines.rs`).
        None => format!("{s}={}", "00".repeat(8)),
    };
    let mut out: Vec<String> = (found.iter())
        .flat_map(|(_, f)| f.statics.iter())
        .filter(|s| !crate::dev::process_statics::defines(s))
        .map(word)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}
