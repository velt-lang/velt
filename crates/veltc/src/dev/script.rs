//! `velt dev --js <file>`: a page's script kept as it is now, beside the program that sends it.
//!
//! A thread of its own reads the file and what it imports ([`Page`]), writes the modules into a folder
//! that the program finds by [`SCRIPT_ENV`], and does so again when one of them is saved. It waits for
//! nothing: not for the program's own rebuild, and not for the check of the files that the page
//! shares with it, which a `velt build --js` of its own does afterwards ([`check`]).
//!
//! The folder holds each text under a name of its own, never written twice, and `js.json`, which is
//! replaced whole when all it names is there:
//! - `number`: of the newest change. It begins with the time `velt dev` started, so that a page an
//!   earlier `velt dev` sent has a lower one than any here;
//! - `changes`: for each that brought modules its number and their addresses, one before those that
//!   import it, as a program may look only after several; the last [`KEPT`];
//! - `from`: the changes after this number are known;
//! - `error`: why the page still has the script of before, or what the check found;
//! - `entry`: the address of the page's first file;
//! - `files`: address -> the name of the text (`.map` after it is its source map). An address is
//!   `/src/list.tsx`, or `/@/tiny/list` for a package's module `tiny/list`, and once the module changed
//!   `/src/list.tsx?v=<number>`. It is written as a browser asks for it (`/src/my%20list.tsx`,
//!   [`asked`]). One given out stays.
//!
//! A module that changed, and all that import it directly or by others, get a new address, as a browser
//! loads one address once. The page's first file is asked for by the address it had at first, which from then on
//! gives a module that only names the newest.
//!
//! A program that wants to be told connects to the dev channel and says `watch-script`: after `ok`
//! comes a line with the number there is, and one after each change.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::commands::js::Page;
use crate::driver::{BuildError, Session};

use super::handover::{reply_watching, Stream};
use super::packages::manifest_files;
use super::watch::{Watcher, POLL, SETTLE};

mod check;
use check::Check;

/// Names the script's folder, in the environment of the programs `velt dev` starts.
pub const SCRIPT_ENV: &str = "VELT_DEV_SCRIPT";

const LIST: &str = "js.json";

/// How many changes are known; a page from before them is loaded again.
const KEPT: usize = 100;

/// The programs that are told of each change, and the number of the newest.
#[derive(Clone, Default)]
pub(super) struct Listeners(Arc<Mutex<(u64, Vec<Stream>)>>);

impl Listeners {
    pub fn add(&self, stream: Stream) {
        // Under the lock: a change is in this number, or told to the stream.
        let mut told = self.lock();
        let number = format!("{}\n", told.0);
        if reply_watching(&stream).is_ok() && (&stream).write_all(number.as_bytes()).is_ok() {
            told.1.push(stream);
        }
    }

    fn tell(&self, number: u64) {
        let line = format!("{number}\n");
        let mut told = self.lock();
        told.0 = number;
        // One whose program ended is dropped.
        (told.1).retain(|stream| (&*stream).write_all(line.as_bytes()).is_ok());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, Vec<Stream>)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A page's script while `velt dev` runs.
pub(super) struct Script {
    dir: PathBuf,
    check: Check,
    ended: Ended,
}

/// Whether `velt dev` ends. Held while the script is read and written, so that after it nothing is
/// written and no check starts.
type Ended = Arc<Mutex<bool>>;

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
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let number = now.map_or(1, |t| t.as_millis() as u64);
        listeners.tell(number);
        let mut kept = Kept {
            dir: dir.clone(),
            listeners,
            number,
            from: number,
            old: vec![],
            known: HashMap::new(),
            files: BTreeMap::new(),
            changes: vec![],
            texts: 0,
            unlisted: vec![],
            dropped: vec![],
            entry: String::new(),
            error: None,
            found: None,
            left: BTreeSet::new(),
            begun: false,
        };
        let mut watcher = Watcher::default();
        watcher.report_at_once(true);
        let (entry, following) = (entry.to_path_buf(), check.clone());
        let ended = Ended::default();
        let ends = ended.clone();
        // Whether to go on.
        let mut read = move || {
            let snapshot = watcher.snapshot();
            let files = {
                let ended = ends.lock().unwrap_or_else(PoisonError::into_inner);
                if *ended {
                    return false;
                }
                kept.read(&entry, locked, &following)
            };
            watcher.set(files, &snapshot);
            loop {
                {
                    let ended = ends.lock().unwrap_or_else(PoisonError::into_inner);
                    if *ended {
                        return false;
                    }
                    if let Some(found) = following.found() {
                        kept.checked(found);
                    }
                    kept.tell_found();
                }
                if watcher.poll().is_some() {
                    return true;
                }
                watcher.wait(POLL);
            }
        };
        std::thread::Builder::new()
            .name("velt-dev-script".into())
            .stack_size(8 << 20)
            .spawn(move || while read() {})
            .map_err(|e| format!("cannot start the script's thread: {e}"))?;
        Ok(Script { dir, check, ended })
    }

    /// The folder for [`SCRIPT_ENV`].
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `velt dev` ends.
    pub fn end(&self) {
        *self.ended.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.check.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The path `name` of a module as a browser asks for it: what a URL's path doesn't hold as it is, by the URL
/// standard, is percent-encoded, and so are `#`, `?` and `%`, which mean something else there. No more than
/// that is, so that the address somebody writes in a page by hand is the one the list has.
fn asked(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.bytes() {
        match b {
            0..=b' '
            | 0x7f..
            | b'"'
            | b'#'
            | b'%'
            | b'<'
            | b'>'
            | b'?'
            | b'\\'
            | b'^'
            | b'`'
            | b'{'
            | b'}' => out += &format!("%{b:02X}"),
            _ => out.push(char::from(b)),
        }
    }
    out
}

/// What a module was when it was last written.
struct Known {
    /// Its text with the names of its imports, not their addresses: what the person changed.
    own: String,
    address: String,
}

/// The script as the folder has it.
#[derive(Default)]
struct Kept {
    dir: PathBuf,
    listeners: Listeners,
    number: u64,
    /// The changes after this one are in `changes`.
    from: u64,
    /// Addresses that are no longer any module's, and since which change.
    old: Vec<(u64, String)>,
    /// By the name of each module there is.
    known: HashMap<String, Known>,
    files: BTreeMap<String, String>,
    changes: Vec<(u64, Vec<String>)>,
    /// How many texts were written.
    texts: u64,
    /// Texts that the list doesn't name any more, or won't when it is written.
    unlisted: Vec<String>,
    /// Those the list before this one named last.
    dropped: Vec<String>,
    entry: String,
    error: Option<String>,
    /// A mistake that isn't told yet, and when it was found.
    found: Option<(Instant, String)>,
    /// The packages that were said to be left to the page.
    left: BTreeSet<String>,
    /// There is a script.
    begun: bool,
}

impl Kept {
    /// Reads the script and writes what changed; the files it was read from.
    fn read(&mut self, entry: &Path, locked: bool, check: &Check) -> Vec<PathBuf> {
        self.found = None;
        let start = Instant::now();
        check.stop();
        let manifests = manifest_files(Some(entry));
        match Page::read(Session::new(), entry, locked, false) {
            Ok(page) => {
                let files = page.sources();
                for package in page.external() {
                    if self.left.insert(package.to_string()) {
                        crate::style::line(format_args!(
                            "velt dev: page: `{package}` is left to the page: give its address in an import map"
                        ));
                    }
                }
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
                match self.begun {
                    true => self.found = Some((Instant::now(), said)),
                    false => self.set_error(Some(said)),
                }
                // What is mended is one of these, a file beside them, or one that an import misses.
                let read = sess.sm.files().map(|(_, f)| f.path.clone());
                let missed = sess.sm.missed().iter().cloned();
                read.chain(missed)
                    .chain([entry.to_path_buf()])
                    .chain(manifests)
                    .collect()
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
        // One that isn't reached any more is new when it is again: what it imports may have changed.
        let gone: Vec<Known> = (self.known)
            .extract_if(|name, _| !names.contains(name))
            .map(|(_, module)| module)
            .collect();
        if changed.is_empty() {
            self.set_error(None);
            return Ok(0);
        }
        let number = self.number + u64::from(self.begun || self.error.is_some());
        if !self.begun {
            // A page that was sent when there was no script is loaded again.
            self.from = number;
        }
        // `/@/tiny` for a package's, so that it isn't where the program has a page `/tiny`.
        let first = |i: usize| match page.is_package_s(i) {
            true => format!("/@/{}", asked(&names[i])),
            false => format!("/{}", asked(&names[i])),
        };
        for &i in &changed {
            let address = match self.begun {
                true => format!("{}?v={number}", first(i)),
                false => first(i),
            };
            let own = own[i].clone();
            let was = (self.known).insert(names[i].clone(), Known { own, address });
            self.old.extend(was.map(|was| (number, was.address)));
        }
        for module in gone {
            for (_, modules) in &mut self.changes {
                modules.retain(|address| *address != module.address);
            }
            self.old.push((number, module.address));
        }
        let address = |i: usize| self.known[&names[i]].address.clone();
        let written: Vec<_> = (changed.iter())
            .map(|&i| (address(i), page.write(i, &address)))
            .collect();
        let modules: Vec<String> = in_order(page)
            .into_iter()
            .filter(|i| changed.contains(i))
            .map(address)
            .collect();
        let entry = address(0);
        for (address, module) in written {
            self.text(address, &module.text, &module.map)?;
        }
        self.entry = entry;
        let first = first(0);
        if self.entry != first {
            let from = serde_json::Value::from(self.entry.as_str());
            let mut text = format!("export * from {from};\n");
            if page.gives(0, "default") {
                text += &format!("export {{ default }} from {from};\n");
            }
            const MAP: &str = r#"{"version":3,"sources":[],"names":[],"mappings":""}"#;
            self.text(first.clone(), &text, MAP)?;
        }
        self.old.retain(|(_, address)| *address != first);
        self.number = number;
        self.error = None;
        if std::mem::replace(&mut self.begun, true) {
            self.changes.push((number, modules));
        }
        self.forget();
        self.list()?;
        self.listeners.tell(self.number);
        Ok(changed.len())
    }

    /// Keeps the last [`KEPT`] changes, and the texts that a page from after the others can ask for.
    fn forget(&mut self) {
        let over = self.changes.len().saturating_sub(KEPT);
        let Some((from, _)) = self.changes.drain(..over).next_back() else {
            return;
        };
        self.from = from;
        let gone: Vec<_> = (self.old)
            .extract_if(.., |(since, _)| *since <= from)
            .collect();
        for (_, address) in gone {
            self.unlist(&address);
        }
    }

    /// Writes the module at `address`.
    fn text(&mut self, address: String, text: &str, map: &str) -> Result<(), String> {
        let name = format!("{}.js", self.texts);
        self.texts += 1;
        self.put(&name, text)?;
        self.put(&format!("{name}.map"), map)?;
        self.unlist(&address);
        self.files.insert(address, name);
        Ok(())
    }

    /// Takes the module at `address` out of the list, and its files away with the next one.
    fn unlist(&mut self, address: &str) {
        self.unlisted.extend(self.files.remove(address));
    }

    /// What the check `found`. It reads the files by itself: a mistake saved since it began is told of by the
    /// reading that is to come, which has it in other words, and would be told of twice.
    fn checked(&mut self, found: Option<String>) {
        match found {
            None => self.set_error(None),
            Some(said) => self.found = Some((Instant::now(), said)),
        }
    }

    /// Tells of the mistake that was found, once nothing was saved for [`SETTLE`]: an editor may
    /// have been in the middle of writing the file, which is empty or cut off then.
    fn tell_found(&mut self) {
        if let Some((_, said)) = self.found.take_if(|(at, _)| at.elapsed() >= SETTLE) {
            self.set_error(Some(said));
        }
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

    fn list(&mut self) -> Result<(), String> {
        let list = serde_json::json!({
            "number": self.number,
            "from": self.from,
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
                Ok(()) => break,
                Err(e) if left == 0 => {
                    return Err(format!("cannot write `{}`: {e}", list.display()))
                }
                Err(_) => std::thread::sleep(POLL),
            }
            left -= 1;
        }
        // Those of the list before this one stay until the next: a program may have just read it.
        for name in std::mem::replace(&mut self.dropped, std::mem::take(&mut self.unlisted)) {
            let _ = std::fs::remove_file(self.dir.join(format!("{name}.map")));
            let _ = std::fs::remove_file(self.dir.join(name));
        }
        Ok(())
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
        listeners.tell(2);
        let dev = Handover::start(Some(listeners.clone()), |_| {}).unwrap();
        let program = connect(dev.name()).unwrap();
        (&program).write_all(b"watch-script\n").unwrap();
        let mut lines = BufReader::new(&program).lines().map(Result::unwrap);
        assert_eq!([lines.next().unwrap(), lines.next().unwrap()], ["ok", "2"]);
        // (It is added right after that.)
        while listeners.lock().1.is_empty() {
            std::thread::yield_now();
        }
        listeners.tell(3);
        listeners.tell(4);
        assert_eq!([lines.next().unwrap(), lines.next().unwrap()], ["3", "4"]);
    }

    /// A file that is caught half written is no mistake to tell of.
    #[test]
    fn a_mistake_is_told_once_nothing_was_saved_for_a_moment() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Kept {
            dir: dir.path().into(),
            ..Default::default()
        };
        kept.found = Some((Instant::now() + SETTLE, "wrong".into()));
        kept.tell_found();
        assert_eq!((kept.number, &kept.error), (0, &None));
        kept.found = Some((Instant::now() - SETTLE, "wrong".into()));
        kept.tell_found();
        assert_eq!((kept.number, kept.error.as_deref()), (1, Some("wrong")));
        assert!(kept.found.is_none());
    }

    /// The check reads the files by itself, and may have a mistake before the page is read again, in other words.
    #[test]
    fn a_mistake_the_check_finds_first_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Kept {
            dir: dir.path().into(),
            ..Default::default()
        };
        kept.checked(Some("wrong, says the check".into()));
        kept.tell_found();
        assert_eq!((kept.number, &kept.error), (0, &None));
        // (The page is read again: `Kept::read`.)
        kept.found = Some((Instant::now() - SETTLE, "wrong".into()));
        kept.tell_found();
        assert_eq!((kept.number, kept.error.as_deref()), (1, Some("wrong")));
        kept.checked(None);
        assert_eq!((kept.number, &kept.error), (2, &None));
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
