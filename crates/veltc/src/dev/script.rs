//! `velt dev --js <file>`: a page's script kept as it is now, beside the program that sends it.
//!
//! A thread of its own reads the file and what it imports ([`Page`]), writes the modules into a folder
//! that the program finds by [`SCRIPT_ENV`], and does so again when one of them is saved. It waits for
//! nothing: not for the program's own rebuild, and not for the check of the files that the page
//! shares with it, which a `velt build --js` of its own does afterwards ([`check`]).
//!
//! The folder holds each text under a name of its own, never written twice, and `js.json`, which is
//! replaced whole when all it names is there:
//! - `number`: how many changes there were;
//! - `changes`: for each that brought modules its number and their addresses, one before those that
//!   import it (all of them, as a program may look only after several);
//! - `error`: why the page still has the script of before, or what the check found;
//! - `entry`: the address of the page's first file;
//! - `files`: address -> the name of the text (`.map` after it is its source map). An address is
//!   `/src/list.tsx`, and once the module changed `/src/list.tsx?v=<number>`. One given out stays.
//!
//! A module that changed, and all that import it directly or by others, get a new address, as a browser
//! loads one address once.
//!
//! A program that wants to be told connects to the dev channel and says `watch-script`: after `ok`
//! comes a line with the number after each change.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use crate::commands::js::Page;
use crate::driver::{BuildError, Session};

use super::handover::{reply_watching, Stream};
use super::packages::manifest_files;
use super::watch::{Watcher, POLL};

mod check;
use check::Check;

/// Names the script's folder, in the environment of the programs `velt dev` starts.
pub const SCRIPT_ENV: &str = "VELT_DEV_SCRIPT";

const LIST: &str = "js.json";

/// The programs that are told of each change.
#[derive(Clone, Default)]
pub(super) struct Listeners(Arc<Mutex<Vec<Stream>>>);

impl Listeners {
    pub fn add(&self, stream: Stream) {
        if reply_watching(&stream).is_ok() {
            self.lock().push(stream);
        }
    }

    fn tell(&self, number: u64) {
        let line = format!("{number}\n");
        // One whose program ended is dropped.
        (self.lock()).retain(|stream| (&*stream).write_all(line.as_bytes()).is_ok());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Stream>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A page's script while `velt dev` runs.
pub(super) struct Script {
    dir: PathBuf,
    check: Check,
}

impl Script {
    /// Writes the script for the first time, as well as it goes, and has it followed.
    pub fn start(entry: &Path, locked: bool, listeners: Listeners) -> Result<Script, String> {
        crate::commands::project::check_input_file(entry)?;
        let above = crate::driver::default_dir(entry).join("dev");
        let dir = vpm::relpath::absolute(&above.join(format!("script-{}", std::process::id())));
        let failed = |e| format!("cannot write `{}`: {e}", dir.display());
        // What a process of the same number left.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(failed)?;
        let check = Check::of(entry, locked, &dir);
        let mut kept = Kept {
            dir: dir.clone(),
            listeners,
            number: 0,
            known: HashMap::new(),
            files: BTreeMap::new(),
            changes: vec![],
            texts: 0,
            entry: String::new(),
            error: None,
            begun: false,
        };
        let mut watcher = Watcher::default();
        watcher.report_at_once(true);
        let (entry, following) = (entry.to_path_buf(), check.clone());
        let mut read = move || {
            let snapshot = watcher.snapshot();
            let files = kept.read(&entry, locked, &following);
            watcher.set(files, &snapshot);
            loop {
                if let Some(found) = following.found() {
                    kept.set_error(found);
                }
                if watcher.poll().is_some() {
                    return;
                }
                watcher.wait(POLL);
            }
        };
        std::thread::Builder::new()
            .name("velt-dev-script".into())
            .stack_size(8 << 20)
            .spawn(move || loop {
                read();
            })
            .map_err(|e| format!("cannot start the script's thread: {e}"))?;
        Ok(Script { dir, check })
    }

    /// The folder for [`SCRIPT_ENV`].
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `velt dev` ends.
    pub fn end(&self) {
        self.check.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a module was when it was last written.
struct Known {
    /// Its text with the names of its imports, not their addresses: what the person changed.
    own: String,
    address: String,
}

/// The script as the folder has it.
struct Kept {
    dir: PathBuf,
    listeners: Listeners,
    number: u64,
    /// By the module's name.
    known: HashMap<String, Known>,
    files: BTreeMap<String, String>,
    changes: Vec<(u64, Vec<String>)>,
    /// How many texts were written.
    texts: u64,
    entry: String,
    error: Option<String>,
    /// There is a script.
    begun: bool,
}

impl Kept {
    /// Reads the script and writes what changed; the files it was read from.
    fn read(&mut self, entry: &Path, locked: bool, check: &Check) -> Vec<PathBuf> {
        let start = Instant::now();
        check.stop();
        let manifests = manifest_files(Some(entry));
        match Page::read(Session::new(), entry, locked) {
            Ok(page) => {
                let files = page.sources();
                match self.write(&page) {
                    Ok(0) => {}
                    Ok(n) => {
                        let ms = start.elapsed().as_millis();
                        let s = if n == 1 { "" } else { "s" };
                        crate::style::line(format_args!(
                            "velt dev: page: {n} module{s} in {ms} ms"
                        ));
                    }
                    Err(e) => self.set_error(Some(e)),
                }
                if page.shares() {
                    check.start();
                }
                files.into_iter().chain(manifests).collect()
            }
            Err(failed) => {
                let (sess, e) = *failed;
                let said = match e {
                    BuildError::Diagnostics => sess.render_diagnostics(),
                    BuildError::Failed(msg) | BuildError::Ice(msg) => msg,
                };
                self.set_error(Some(said));
                // What is mended is one of these, or a file that isn't there yet, beside them.
                let read = sess.sm.files().map(|(_, f)| f.path.clone());
                read.chain([entry.to_path_buf()]).chain(manifests).collect()
            }
        }
    }

    /// Writes the modules of `page` that aren't as they were, and says how many.
    fn write(&mut self, page: &Page) -> Result<usize, String> {
        let names: Vec<String> = (0..page.len()).map(|i| page.name(i)).collect();
        let own: Vec<String> = (0..page.len())
            .map(|i| page.write(i, &|to| names[to].clone()).text)
            .collect();
        let same = |i: usize| self.known.get(&names[i]).is_some_and(|k| k.own == own[i]);
        let mut changed: BTreeSet<usize> = (0..page.len()).filter(|i| !same(*i)).collect();
        loop {
            let imports = |i: &usize| page.imports(*i).any(|to| changed.contains(&to));
            let more: Vec<usize> = (0..page.len())
                .filter(|i| !changed.contains(i))
                .filter(imports)
                .collect();
            if more.is_empty() {
                break;
            }
            changed.extend(more);
        }
        if changed.is_empty() {
            self.set_error(None);
            return Ok(0);
        }
        let number = self.number + u64::from(self.begun);
        for &i in &changed {
            let address = match self.begun {
                true => format!("/{}?v={number}", names[i]),
                false => format!("/{}", names[i]),
            };
            let own = own[i].clone();
            self.known.insert(names[i].clone(), Known { own, address });
        }
        let address = |i: usize| self.known[&names[i]].address.clone();
        for &i in &changed {
            let module = page.write(i, &address);
            let name = format!("{}.js", self.texts);
            self.texts += 1;
            self.put(&name, &module.text)?;
            self.put(&format!("{name}.map"), &module.map)?;
            self.files.insert(address(i), name);
        }
        let modules: Vec<String> = in_order(page)
            .into_iter()
            .filter(|i| changed.contains(i))
            .map(address)
            .collect();
        self.entry = address(0);
        self.number = number;
        self.error = None;
        if std::mem::replace(&mut self.begun, true) {
            self.changes.push((number, modules));
        }
        self.list()?;
        self.listeners.tell(self.number);
        Ok(changed.len())
    }

    /// Tells of `error`, or that there is none any more, unless that is known.
    fn set_error(&mut self, error: Option<String>) {
        if self.error == error {
            return;
        }
        if let Some(said) = &error {
            crate::style::write(format!("{said}\n"));
            crate::style::line(format_args!("velt dev: page: see the error above"));
        }
        self.error = error;
        self.number += 1;
        if self.list().is_ok() {
            self.listeners.tell(self.number);
        }
    }

    fn list(&self) -> Result<(), String> {
        let list = serde_json::json!({
            "number": self.number,
            "changes": self.changes,
            "error": self.error,
            "entry": self.entry,
            "files": self.files,
        });
        self.put("js.json.new", &list.to_string())?;
        let (new, list) = (self.dir.join("js.json.new"), self.dir.join(LIST));
        // On Windows a program that is reading the list holds it for a moment.
        let mut left = 100;
        loop {
            match std::fs::rename(&new, &list) {
                Ok(()) => return Ok(()),
                Err(e) if left == 0 => {
                    return Err(format!("cannot write `{}`: {e}", list.display()))
                }
                Err(_) => std::thread::sleep(POLL),
            }
            left -= 1;
        }
    }

    fn put(&self, name: &str, text: &str) -> Result<(), String> {
        let file = self.dir.join(name);
        std::fs::write(&file, text).map_err(|e| format!("cannot write `{}`: {e}", file.display()))
    }
}

/// The modules of `page`, each after those it imports (as far as they don't import each other in a
/// circle); the page's first file is the last.
fn in_order(page: &Page) -> Vec<usize> {
    let (mut order, mut met) = (vec![], BTreeSet::from([0]));
    // Each module with those of its imports still to be looked at.
    let mut open: Vec<(usize, Vec<usize>)> = vec![(0, page.imports(0).collect())];
    while let Some((i, imports)) = open.last_mut() {
        match imports.pop() {
            Some(to) if met.insert(to) => open.push((to, page.imports(to).collect())),
            Some(_) => {}
            None => {
                order.push(*i);
                open.pop();
            }
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;
    use crate::dev::handover::connect;
    use crate::dev::listeners::Handover;

    #[test]
    fn a_program_that_watches_is_told_the_number() {
        let listeners = Listeners::default();
        let dev = Handover::start(Some(listeners.clone()), |_| {}).unwrap();
        let program = connect(dev.name()).unwrap();
        (&program).write_all(b"watch-script\n").unwrap();
        let mut lines = BufReader::new(&program).lines().map(Result::unwrap);
        assert_eq!(lines.next().unwrap(), "ok");
        // (It is added right after that.)
        while listeners.lock().is_empty() {
            std::thread::yield_now();
        }
        listeners.tell(3);
        listeners.tell(4);
        assert_eq!([lines.next().unwrap(), lines.next().unwrap()], ["3", "4"]);
    }

    #[test]
    fn without_a_page_it_is_refused() {
        let dev = Handover::start(None, |_| {}).unwrap();
        let program = connect(dev.name()).unwrap();
        (&program).write_all(b"watch-script\n").unwrap();
        let line = BufReader::new(&program).lines().next().unwrap().unwrap();
        assert_eq!(line, "err `velt dev` runs without `--js`");
    }
}
