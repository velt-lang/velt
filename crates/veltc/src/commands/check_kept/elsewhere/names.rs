//! What the text of a program's file says of where its checkout lies.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Where a checkout lies, to look for it in the files of the program.
pub(super) struct Names<'a> {
    /// The checkout's path as it may be written.
    pub spelled: Vec<&'a String>,
    /// The checkout's path without links.
    pub real: PathBuf,
    /// The first directories of the absolute paths met: is there one of that name?
    roots: HashMap<Vec<u8>, bool>,
}

impl<'a> Names<'a> {
    pub fn new(spelled: Vec<&'a String>, real: PathBuf) -> Self {
        Self {
            spelled,
            real,
            roots: HashMap::new(),
        }
    }

    /// Why `text`, of a file of the program, is of this checkout alone.
    pub fn why_of_here(&mut self, text: &[u8]) -> Option<&'static str> {
        if (self.spelled.iter()).any(|name| has(text, name.as_bytes())) {
            return Some("names the checkout");
        }
        let by_links = words(text).any(|word| self.leads_here(word));
        by_links.then_some("names the checkout by another way")
    }

    /// Is `word` the path of a place in the checkout, by whichever links?
    fn leads_here(&mut self, word: &[u8]) -> bool {
        let is_absolute = word.starts_with(b"/") || word.get(1) == Some(&b':');
        let word = std::str::from_utf8(word).ok().filter(|_| is_absolute);
        let Some(path) = word.map(Path::new).filter(|path| path.is_absolute()) else {
            return false;
        };
        // Most are no files (`//`, `/api/users`): one look for all that begin alike.
        let Some(first) = path.ancestors().filter(|a| a.parent().is_some()).last() else {
            return false;
        };
        let known = first.as_os_str().as_encoded_bytes().to_vec();
        if !*(self.roots.entry(known)).or_insert_with(|| first.exists()) {
            return false;
        }
        let real = path.ancestors().find_map(|a| std::fs::canonicalize(a).ok());
        real.is_some_and(|real| real.starts_with(&self.real))
    }
}

/// The parts of `text` that may be paths.
fn words(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let ends = |b: &u8| b.is_ascii_whitespace() || b"\"'`()<>,;".contains(b);
    text.split(ends)
}

fn has(text: &[u8], name: &[u8]) -> bool {
    let first = name.first().copied().unwrap_or_default();
    let mut from = 0;
    while let Some(at) = text[from..].iter().position(|b| *b == first) {
        if text[from + at..].starts_with(name) {
            return true;
        }
        from += at + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkout_is_found_by_whichever_way() {
        let tmp = tempfile::tempdir().unwrap();
        let checkout = tmp.path().join("checkout");
        std::fs::create_dir(&checkout).unwrap();
        let name = checkout.to_str().unwrap().to_string();
        let real = std::fs::canonicalize(&checkout).unwrap();
        let mut names = Names::new(vec![&name], real);
        let mut why = |text: &str| names.why_of_here(text.as_bytes());
        assert_eq!(
            why("// /api/users, //, / and \"/no-such-directory/x\""),
            None
        );
        assert_eq!(why(&format!("\"{}/beside\"", tmp.path().display())), None);
        assert!(why(&format!("path: \"{name}/lib\"")).is_some());
        #[cfg(unix)]
        {
            let link = tmp.path().join("link");
            std::os::unix::fs::symlink(&checkout, &link).unwrap();
            for below in ["", "/lib/none.velt"] {
                let text = format!("path: \"{}{below}\"", link.display());
                assert_eq!(why(&text), Some("names the checkout by another way"));
            }
        }
    }
}
