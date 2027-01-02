//! Compiles the prebuilt objects a build missed ([`super`]), one build each: several at once, the first after a
//! new compiler, would otherwise all make every object.

use std::fs::{File, TryLockError};

use super::*;

impl Finder {
    /// `VELT_STD_OBJECT_FILL` (`velt cache warm`) or `VELT_PREBUILT_HOOKS=fill`, where clang is
    /// there: compile the objects of the modules this build looked for and missed, and store
    /// them for the builds after it, each unless another build does ([`Self::unless_made`]). Each
    /// failure is said with `VELT_STD_OBJECT_STATS`; the build goes on either way.
    /// Not for the JIT, whose misses include the modules its library leaves out ([`jit`]).
    pub(crate) fn fill(&self) {
        if self.jit.is_some() {
            return;
        }
        let asked = std::env::var("VELT_PREBUILT_HOOKS").is_ok_and(|v| v == "fill");
        let clang = || velt_codegen_llvm::find_clang().is_some();
        if !(super::super::serve::fill() || asked && clang()) {
            return;
        }
        let missed: Vec<&'static str> = {
            let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
            let mut missed: Vec<_> = (seen.iter())
                .filter(|(_, f)| f.is_none())
                .map(|(m, _)| *m)
                .collect();
            missed.sort_unstable();
            missed
        };
        for module_entry in missed {
            let made = self.unless_made(module_entry, || self.fill_one(module_entry));
            if let Some(Err(why)) = made {
                if super::super::stats() {
                    crate::style::line(format_args!(
                        "velt: prebuilt hooks: no object of `{module_entry}`: {why}"
                    ));
                }
            }
        }
    }

    /// `make`, which stores the object of module `module_entry`, unless another build is at it (`None`: this one has
    /// no use for the object itself, so it doesn't wait) or has made it since this one looked. The lock is the
    /// system's, which goes with its holder; where there can be none, each makes its own.
    pub(super) fn unless_made<T>(&self, module_entry: &str, make: impl FnOnce() -> T) -> Option<T> {
        let path = self.manifest_path(&self.lookup_key(module_entry));
        let lock = std::fs::create_dir_all(&self.manifests).and_then(|()| {
            let mut file = File::options();
            file.create(true).truncate(false).write(true);
            file.open(path.with_extension("lock"))
        });
        match lock.as_ref().map(File::try_lock) {
            Ok(Err(TryLockError::WouldBlock)) => return None,
            Ok(Ok(())) if self.find(module_entry).is_ok() => return None,
            _ => {}
        }
        Some(make())
    }

    pub(super) fn fill_one(&self, module_entry: &str) -> Result<(), String> {
        let cache = self.cache.ok_or("the build cache is off")?;
        let cpu = self.cpu.as_deref();
        let (root, target) = (&self.std_root, &self.target);
        let built =
            super::super::prebuilt_object::build(module_entry, root, target, cpu, self.heap)?;
        let key = self.lookup_key(module_entry);
        let object_key = object_key(&key, &built.files);
        let stored = super::super::compile::store_kind(cache, KIND, &object_key, &built.object);
        if stored.is_none() {
            return Err("its object could not be stored".into());
        }
        let manifest = Manifest {
            object: object_key.hex(),
            entries: built.entries,
            files: built.files,
            tls: built.tls,
            statics: built.statics,
            held: built.held,
        };
        let path = self.manifest_path(&key);
        write_atomically(&path, &manifest.render()).map_err(|e| format!("{}: {e}", path.display()))
    }
}
