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
        // An absolute path begins with `/`, on Windows with the letter before a `:` too; so do its spellings.
        let begins = |b: &u8| *b == b'/' || cfg!(windows) && *b == b':';
        let mut from = 0;
        while let Some(at) = text[from..].iter().position(begins) {
            let at = from + at;
            from = at + 1;
            let begin = match text[at] {
                b'/' => at,
                _ => match at.checked_sub(1) {
                    Some(letter) => letter,
                    None => continue,
                },
            };
            let rest = &text[begin..];
            if (self.spelled.iter()).any(|name| rest.starts_with(name.as_bytes())) {
                return Some("names the checkout");
            }
            let is_first = begin
                .checked_sub(1)
                .is_none_or(|before| ends(&text[before]));
            if is_first && self.leads_here(rest.split(ends).next().unwrap_or_default()) {
                return Some("names the checkout by another way");
            }
        }
        None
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

/// What is no part of a path written in a text.
fn ends(b: &u8) -> bool {
    b.is_ascii_whitespace() || b"\"'`()<>,;".contains(b)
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
