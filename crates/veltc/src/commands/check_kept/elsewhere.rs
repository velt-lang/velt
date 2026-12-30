//! The answer of a check for the same sources in another place: a second checkout of a repository, whose
//! first `velt check` prints what the first one's did and loads nothing.
//!
//! An answer is kept a second time under the place of the program's file in the checkout, its package's name and
//! what was asked, with the paths of its stamp written from the checkout. All of the stamp is asked in the
//! other place, by contents alone: every file that was read, every directory that was listed and every place
//! where nothing was. So the name only says where to look: checkouts have many versions, and the last [`KEPT`]
//! answers stay. What was looked for above the checkout, a manifest, a workspace or an npm package, is noted by its
//! name, and is to be nowhere above the other one. That `.git` is a file in a worktree and that velt has written
//! no `target` there yet is no difference.
//!
//! An answer is as good there as here where the program names all of its own from itself. So none is kept
//! - that read or listed something outside the checkout, but for std and the cache of fetched packages, which
//!   are the same from everywhere ([`shared`]), and none of a checkout that lies in one of these. An import by
//!   the way from a file (`../../lib/l`) lists each directory from the one that both places are in, so it
//!   is refused wherever it leads;
//! - that read a file with the checkout's own path in it, by links too (in what it printed that is the place of a file,
//!   and is the other checkout's there: [`Places`]);
//! - that followed a symbolic link, of which a stamp has only where it led.

mod names;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use velt_build_cache::{Cache, Key, KeyHasher};
use vpm::probe::{self, content_hash, Kind};
use vpm::relpath::absolute;

use self::names::Names;
use super::{parse, render, Answer, Question, HEADER};
use crate::driver::stamp;

/// The build cache's kind of the answers, and of the list of a program's.
const KIND: &str = "check-named";
const LIST: &str = "check-names";

/// So many answers of one question stay, the last used ones.
const KEPT: usize = 8;

/// Stands for the checkout at the start of a path.
const HERE: &str = "<checkout>";
/// The entry of a name that is in no directory above the checkout.
const ABOVE: &str = "above";
/// The entry of a `.git` that is there, whatever it is.
const GIT: &str = "git";

/// A question by the program's name and its place in a checkout.
pub(super) struct Elsewhere {
    key: Key,
    checkout: PathBuf,
    /// Its path without links and short names, by which some of what was read is known.
    real: PathBuf,
}

/// The directory that another checkout has its own of: the repository's around `dir`.
fn repository(dir: &Path) -> Option<PathBuf> {
    let found = dir.ancestors().find(|d| d.join(".git").exists());
    found.map(Path::to_path_buf)
}

impl Elsewhere {
    /// `None` for a file in no package and no repository.
    pub fn of(question: &Question) -> Option<Elsewhere> {
        let input = absolute(&question.opts.input);
        let packages = question.opts.packages.as_ref();
        let package = packages.and_then(|p| p.package_of(&input));
        let checkout = match package {
            Some(package) => {
                let root = absolute(&package.root);
                // Without a repository that of a workspace, or the package itself.
                let workspace = || vpm::workspace::find_root(&root).map(|d| absolute(&d));
                repository(&root).or_else(workspace).unwrap_or(root)
            }
            None => repository(input.parent()?)?,
        };
        let at = checkout.to_str()?;
        let real = vpm::relpath::plain(&std::fs::canonicalize(&checkout).ok()?);
        if let Some(dir) = shared()
            .iter()
            .find(|dir| checkout.starts_with(dir) || real.starts_with(dir))
        {
            return refused(|| format!("the checkout is in {}", dir.display()));
        }
        let real_at = real.to_str()?;
        let said = |text: String| {
            let spelled = Places::spellings(real_at).chain(Places::spellings(at));
            spelled.fold(text, |t, at| t.replace(&at, HERE))
        };
        let mut h = KeyHasher::new();
        h.part(HEADER.as_bytes());
        // Which spellings of its path are one: in an answer from a place where they are, nothing tells which
        // one is meant where they aren't.
        let mut spelled = Places::spellings(at);
        h.part(
            format!(
                "{:?}",
                [(); 3].map(|()| spelled.next().is_some_and(|s| s == at))
            )
            .as_bytes(),
        );
        h.part(package.map_or("", |p| p.name.as_str()).as_bytes());
        let Ok(place) = input.strip_prefix(&checkout) else {
            return refused(|| format!("{} is not in {at}", input.display()));
        };
        h.part(format!("{place:?}").as_bytes());
        // The packages as they were resolved here.
        h.part(said(format!("{packages:?}")).as_bytes());
        question.add_to(&mut h, &said);
        let key = h.finish();
        Some(Elsewhere {
            key,
            checkout,
            real,
        })
    }

    /// The answer of one of the program's checks elsewhere that read what is here now. `own`, the key of the
    /// question in this place, has it from here on.
    pub fn kept(&self, cache: &Cache, own: &Key) -> Option<Answer> {
        let list = self.list(cache);
        let (at, entries, answer) = list.iter().enumerate().find_map(|(at, key)| {
            let entry = cache.get_key(KIND, key)?;
            let (text, answer) = parse(&entry)?;
            let entries = self.here(text)?;
            if !stamp::holds(&entries) {
                let one = |e: &&String| !stamp::holds(std::slice::from_ref(e));
                return refused(|| match entries.iter().find(one) {
                    Some(entry) => format!("another here: {entry}"),
                    None => "a time that is none".into(),
                });
            }
            Some((at, entries, Places::of(&self.checkout)?.put_in(answer)))
        })?;
        let entries: Vec<String> = entries.into_iter().map(with_time).collect();
        let text = stamp::compose(own, 0, &entries);
        cache.replace_key(super::KIND, own, &render(&text, &answer));
        if at > 0 {
            self.first(cache, list[at], &list);
        }
        Some(answer)
    }

    /// Keeps `answer`, whose stamp is `text`, for other places.
    pub fn keep(&self, cache: &Cache, text: &str, answer: &Answer) {
        let text = self.for_others(text);
        let marked = Places::of(&self.checkout).and_then(|p| p.taken_out(answer));
        let marked = marked.or_else(|| refused(|| format!("a place in its text: {answer:?}")));
        let (Some(text), Some(answer)) = (text, marked) else {
            return;
        };
        let entry = render(&text, &answer);
        // Its first line has the hash of the others.
        let hash = entry.split(|b| *b == b'\n').next().unwrap_or_default();
        let key = Key::of(&[&self.key.0, hash]);
        if cache.put_key(KIND, &key, &entry) {
            self.first(cache, key, &self.list(cache));
        }
    }

    fn list(&self, cache: &Cache) -> Vec<Key> {
        let bytes = cache.get_key(LIST, &self.key).unwrap_or_default();
        bytes.as_chunks().0.iter().copied().map(Key).collect()
    }

    /// Makes `key` the first of `list`.
    fn first(&self, cache: &Cache, key: Key, list: &[Key]) {
        let others = list.iter().filter(|k| **k != key).take(KEPT - 1);
        let bytes: Vec<u8> = [&key].into_iter().chain(others).flat_map(|k| k.0).collect();
        cache.replace_key(LIST, &self.key, &bytes);
    }

    /// Stamp `text` as other places have it; `None` where they may not (module docs).
    fn for_others(&self, text: &str) -> Option<String> {
        let name = self.checkout.to_str()?;
        let is_below = |path: &str, dir: &str| {
            let rest = path.strip_prefix(dir);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(std::path::is_separator))
        };
        let shared: Vec<String> = (shared().iter())
            .map(|dir| dir.to_str().map(str::to_string))
            .collect::<Option<_>>()?;
        let is_shared = |path: &str| shared.iter().any(|dir| is_below(path, dir));
        // A checkout may lie in one of the shared directories.
        let stays = |dir: &str| is_shared(dir) && !is_below(dir, name) && !is_below(name, dir);
        stamp::with_others(text, &self.key, &stays, |entries| {
            self.own_for_others(entries, &is_shared)
        })
    }

    /// The way from the checkout to `path`, if it is in it.
    fn below(&self, path: &Path) -> Option<PathBuf> {
        let plain = vpm::relpath::plain(path);
        let below = path.strip_prefix(&self.checkout).ok();
        let below = below.or_else(|| plain.strip_prefix(&self.real).ok());
        below.map(Path::to_path_buf)
    }

    /// [`Elsewhere::for_others`] of the entries that are not in a shared directory.
    fn own_for_others(
        &self,
        entries: Vec<String>,
        is_shared: &dyn Fn(&str) -> bool,
    ) -> Option<Vec<String>> {
        let places = Places::of(&self.checkout)?;
        let mut names: Vec<&String> = places.spelled.iter().map(|(name, _)| name).collect();
        names.extend(&places.real);
        names.sort();
        names.dedup();
        let mut names = Names::new(names, std::fs::canonicalize(&self.checkout).ok()?);
        let missing = format!("probe {}", Kind::Missing.letter());
        // Whether velt has written beside a source is no part of a listing: nor of what was asked for each of
        // its names. What was asked for in there stays.
        let dirs = entries.iter().filter(|e| e.starts_with("dir "));
        let dirs: Vec<PathBuf> =
            (dirs.filter_map(|e| Some(e.split_once('\t')?.1.into()))).collect();
        let listed = |dir: &Path| dirs.iter().any(|d| d == dir);
        let is_output =
            |path: &Path| probe::is_velts_output(path) && path.parent().is_some_and(listed);
        let mut above = BTreeSet::new();
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            let (head, path) = entry.split_once('\t')?;
            let (path, is_shared) = (Path::new(path), is_shared(path));
            let mut words = head.split(' ');
            let (kind, word) = (words.next()?, words.next()?);
            if let Some(below) = self.below(path) {
                if kind == "probe" && head != missing && is_output(path) {
                    continue;
                }
                let head = match kind {
                    "file" => {
                        // As it was read, and without the time it has here.
                        let bytes = std::fs::read(path).ok()?;
                        let why = match content_hash(&bytes) == word {
                            true => names.why_of_here(&bytes),
                            false => Some("changed meanwhile"),
                        };
                        if let Some(why) = why {
                            return refused(|| format!("{} {why}", path.display()));
                        }
                        format!("file {word}")
                    }
                    "dir" => format!("dir {}", probe::listing_before_velt(path, word)?),
                    // A file in a worktree of git's, a directory in its repository.
                    "probe" if path.ends_with(".git") && head != missing => GIT.to_string(),
                    "probe" => head.to_string(),
                    _ => return None,
                };
                out.push(format!("{head}\t{HERE}/{}", below.to_str()?));
            } else if is_shared {
                out.push(entry);
            } else {
                if head != missing {
                    return refused(|| format!("read outside the checkout: {entry}"));
                }
                // From the closest directory that both are in.
                let mut dirs = self.checkout.ancestors().skip(1);
                let Some(name) = dirs.find_map(|dir| path.strip_prefix(dir).ok()) else {
                    return refused(|| format!("looked for in another place: {entry}"));
                };
                above.insert(name.to_str()?.to_string());
            }
        }
        out.extend(above.into_iter().map(|name| format!("{ABOVE}\t{name}")));
        Some(out)
    }

    /// The entries of stamp `text` in this place; `None` when something it says isn't above the checkout is.
    fn here(&self, text: &str) -> Option<Vec<String>> {
        let mut out = vec![];
        for entry in stamp::entry_lines(text)? {
            let (head, path) = entry.split_once('\t')?;
            if head == ABOVE {
                let there = |dir: &Path| dir.join(path).exists() || dir.join(path).is_symlink();
                if let Some(dir) = self.checkout.ancestors().skip(1).find(|dir| there(dir)) {
                    return refused(|| format!("{path} is in {}", dir.display()));
                }
            } else if let Some(below) = path.strip_prefix(HERE) {
                let below = below.strip_prefix('/')?;
                let at = match below.is_empty() {
                    true => self.checkout.clone(),
                    false => self.checkout.join(below),
                };
                let now = || match Kind::of(&at) {
                    Kind::Missing => None,
                    kind => Some(format!("probe {}", kind.letter())),
                };
                let head = if head == GIT {
                    now()?
                } else {
                    head.to_string()
                };
                out.push(format!("{head}\t{}", at.to_str()?));
            } else {
                out.push(entry);
            }
        }
        Some(out)
    }
}

/// Why an answer is not for other places or not for this one, said to who asks what is checked.
fn refused<T>(why: impl FnOnce() -> String) -> Option<T> {
    if std::env::var_os("VELT_UNITS_SAY").is_some() {
        eprintln!("velt-units: no answer for another checkout: {}", why());
    }
    None
}

/// The checkout's path in what a check printed: the place of a file.
struct Places {
    /// Each spelling, and what stands for it in an answer that is kept.
    spelled: Vec<(String, &'static str)>,
    /// The path without links, where it is another: another checkout's may have none.
    real: Vec<String>,
}

/// In no text a check prints: control characters are escaped there.
const MARKS: [&str; 3] = [
    "\u{1}checkout in JSON\u{1}",
    "\u{1}checkout\u{1}",
    "\u{1}checkout with slashes\u{1}",
];

impl Places {
    fn of(checkout: &Path) -> Option<Places> {
        let name = checkout.to_str()?;
        let real = std::fs::canonicalize(checkout).ok()?;
        let real = vpm::relpath::plain(&real).to_str()?.to_string();
        Some(Places {
            spelled: Self::spellings(name).zip(MARKS).collect(),
            real: match real == name {
                true => vec![],
                false => Self::spellings(&real).collect(),
            },
        })
    }

    /// `path` as JSON and Rust's `Debug` write it, as it is, and with `/` for each `\`. Where two are the same
    /// the first one stands for both.
    fn spellings(path: &str) -> impl Iterator<Item = String> {
        let escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
        [escaped, path.to_string(), path.replace('\\', "/")].into_iter()
    }

    /// `answer` with the marks in place of the path; `None` where it can't be told what is one.
    fn taken_out(&self, answer: &Answer) -> Option<Answer> {
        let of = |text: &str| {
            let unclear = |t: &String| text.contains(t.as_str());
            if text.contains('\u{1}') || self.real.iter().any(unclear) {
                return None;
            }
            let mut text = text.to_string();
            for (name, mark) in &self.spelled {
                // The path of a directory beside it that only begins alike is no place in it.
                let ends = |rest: &str| rest.starts_with(['/', '\\']);
                if text.split(name.as_str()).skip(1).any(|rest| !ends(rest)) {
                    return None;
                }
                text = text.replace(name.as_str(), mark);
            }
            Some(text)
        };
        Some(Answer {
            out: of(&answer.out)?,
            err: of(&answer.err)?,
            code: answer.code,
        })
    }

    fn put_in(&self, mut answer: Answer) -> Answer {
        for text in [&mut answer.out, &mut answer.err] {
            for (name, mark) in &self.spelled {
                *text = text.replace(mark, name);
            }
        }
        answer
    }
}

/// The directories a program anywhere is given the same files of by velt itself, by whole paths: std's, and the
/// cache of fetched packages. Not all of velt's home or of the directory its `bin` is in: checkouts may lie
/// there, and `~/bin/velt` is in the home directory.
fn shared() -> Vec<PathBuf> {
    let cache = vpm::locations::Locations::from_env().ok().map(|l| l.cache);
    let all = [velt_loader::std_root(), cache].into_iter().flatten();
    all.map(|dir| absolute(&dir)).collect()
}

/// A `file` entry with the size and time of the file, whose contents were just found to be the entry's: with a
/// time that tells (`probe::is_settled`) it isn't read again next time.
fn with_time(entry: String) -> String {
    let Some((head, path)) = entry.split_once('\t') else {
        return entry;
    };
    let is_plain = head.starts_with("file ") && head.split(' ').count() == 2;
    let stat = is_plain.then(|| probe::stat(Path::new(path))).flatten();
    match stat.filter(|&(_, time)| probe::is_settled(time)) {
        Some((size, time)) => format!("{head} {size} {time}\t{path}"),
        None => entry,
    }
}
