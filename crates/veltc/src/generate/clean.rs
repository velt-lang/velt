//! What a language server knows of the generators' answers: an instance whose code was generated and
//! checked without an error needs no check with the generators again, in whichever document asks for it
//! and after whichever edit, while all that its code is made of is as it was. That is what the generator
//! sees of the types and which generator it is (the instance's key), what the generated code is checked
//! against (the sources of the modules that declare the function and the types, and of all they import),
//! what the generators' own build read (the package's manifest too) and the std tree. The compiler is the one
//! that runs, and a generator reads nothing but its request (docs/internals/design/source-generators.md
//! "Purity"). An instance with an error is not kept: it is asked for again.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use velt_build_cache::{Key, KeyHasher};
use velt_common::{FileId, SourceMap};
use velt_sema::generated::Asked;
use velt_sema::SourceModule;

use crate::driver::stamp;

/// How many instances are remembered at most.
const MOST: usize = 2000;

/// The instances known to be right, each with what its generators' build read.
#[derive(Clone, Default)]
pub(crate) struct Clean(Arc<Mutex<HashMap<Key, Arc<Vec<String>>>>>);

impl Clean {
    /// Are all of `keys` known, with their generators as they were?
    pub(crate) fn has(&self, keys: &[Key]) -> bool {
        let known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let read: Option<Vec<_>> = keys.iter().map(|k| known.get(k).cloned()).collect();
        drop(known);
        let Some(mut read) = read else {
            return false;
        };
        read.sort_by_key(|r| Arc::as_ptr(r) as usize);
        read.dedup_by(|a, b| Arc::ptr_eq(a, b));
        read.iter().all(|r| stamp::holds(r))
    }

    /// A check with the generators, whose build read `read`, found nothing wrong with `keys`.
    pub(crate) fn note(&self, keys: Vec<Key>, read: Vec<String>) {
        // A part of a program's is of no use: it is asked for as a whole.
        if keys.len() > MOST {
            return;
        }
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // Mostly the same generators' as before.
        let same = known.values().find(|r| ***r == read).cloned();
        let read = same.unwrap_or_else(|| Arc::new(read));
        // Each edit of a type leaves its old key behind. Forgotten, one is asked for once more.
        if known.len() + keys.len() > MOST {
            *known = HashMap::new();
        }
        known.extend(keys.into_iter().map(|k| (k, read.clone())));
    }
}

/// The keys of the instances `asked` by the program `modules`.
/// `None` where one is of a file that isn't one of theirs.
pub(crate) fn keys(sm: &SourceMap, modules: &[SourceModule], asked: &[Asked]) -> Option<Vec<Key>> {
    let by_path: HashMap<&str, usize> = (modules.iter().enumerate())
        .map(|(i, m)| (m.path.as_str(), i))
        .collect();
    let by_file: HashMap<FileId, usize> = (modules.iter().enumerate())
        .map(|(i, m)| (m.file, i))
        .collect();
    let std = velt_loader::std_root();
    let mut texts: HashMap<usize, Key> = HashMap::new();
    let mut text = |m: usize| {
        let of = || Key::of(&[sm.get(modules[m].file).text().as_bytes()]);
        *texts.entry(m).or_insert_with(of)
    };
    // Most instances are declared by the same few modules.
    let mut sources: HashMap<&[FileId], Key> = HashMap::new();
    let mut out = vec![];
    for a in asked {
        if a.files.iter().any(|f| !by_file.contains_key(f)) {
            return None;
        }
        let sources = sources.entry(&a.files).or_insert_with(|| {
            let mut todo: Vec<usize> = (a.files.iter())
                .filter_map(|f| by_file.get(f).copied())
                .collect();
            let mut read: HashSet<usize> = todo.iter().copied().collect();
            while let Some(m) = todo.pop() {
                let m = &modules[m];
                let imports = m.imports.iter().map(|(_, path)| path.as_str());
                for path in imports.chain(m.jsx_runtime.as_deref()) {
                    let to = by_path.get(path).copied();
                    todo.extend(to.filter(|to| read.insert(*to)));
                }
            }
            let mut read: Vec<usize> = read.into_iter().collect();
            read.sort_by_key(|m| &modules[*m].path);
            let mut h = KeyHasher::new();
            for m in read {
                // By its file: each root is `main`, and `./gen` is another one beside each.
                h.part(sm.get(modules[m].file).path.as_os_str().as_encoded_bytes());
                h.part(&text(m).0);
            }
            h.finish()
        });
        let mut h = KeyHasher::new();
        h.part(a.key.as_bytes());
        h.part(&sources.0);
        h.part(format!("{std:?}").as_bytes());
        out.push(h.finish());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_remembered_has_an_end() {
        let clean = Clean::default();
        let key = |i: usize| Key::of(&[i.to_string().as_bytes()]);
        for i in 0..MOST * 3 {
            clean.note(vec![key(i)], vec![]);
            assert!(clean.has(&[key(i)]));
        }
        let held = || clean.0.lock().unwrap().len();
        assert!(held() <= MOST);
        {
            let known = clean.0.lock().unwrap();
            let first = known.values().next().unwrap();
            assert!(known.values().all(|r| Arc::ptr_eq(r, first)));
        }
        clean.note((0..MOST).map(key).collect(), vec![]);
        assert_eq!(held(), MOST);
        // One more than there is room for, at once: none of them, and the others stay.
        let last = key(MOST + 1);
        clean.note((1..=MOST + 1).map(key).collect(), vec![]);
        assert!(held() == MOST && !clean.has(&[last]));
    }
}
