//! The text of a source file read on its first use ([`crate::SourceMap::add_deferred`]).

use std::sync::OnceLock;

/// What reads a deferred file's text: the text, or why it cannot be read (the file changed after
/// the check saw it, say).
pub type DeferredRead = Box<dyn Fn() -> Result<String, String> + Send + Sync>;

/// A deferred file's read and, once done, its outcome.
pub(crate) struct Deferred {
    read: DeferredRead,
    text: OnceLock<Result<String, String>>,
}

impl Deferred {
    pub(crate) fn new(read: DeferredRead) -> Deferred {
        Deferred {
            read,
            text: OnceLock::new(),
        }
    }

    /// The text, read on the first call; `None` when the read failed.
    pub(crate) fn text(&self) -> Option<&str> {
        self.text.get_or_init(|| (self.read)()).as_deref().ok()
    }

    /// Why the read failed, when it was done and failed.
    pub(crate) fn error(&self) -> Option<&str> {
        self.text.get()?.as_ref().err().map(String::as_str)
    }

    pub(crate) fn is_read(&self) -> bool {
        self.text.get().is_some()
    }
}

#[cfg(test)]
mod tests {
    use crate::{FileId, SourceMap};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[test]
    fn deferred_text_is_read_once_on_first_use_and_shared_by_copies() {
        let reads = Arc::new(AtomicU32::new(0));
        let counter = reads.clone();
        let mut sm = SourceMap::new();
        sm.add("a.velt", "let a = 1\n");
        let id = sm.add_deferred(
            "b.velt",
            Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok("x\ny\n".to_string())
            }),
        );
        assert!(sm.get(id).is_unread());
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        let mut copy = SourceMap::new();
        copy.add_file(sm.get(FileId(0)));
        let copied = copy.add_file(sm.get(id));
        assert_eq!(copy.get(FileId(0)).text(), "let a = 1\n");
        assert_eq!(sm.line_col(id, 2), (2, 1));
        assert_eq!(copy.get(copied).text(), "x\ny\n");
        assert!(!copy.get(copied).is_unread());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(sm.read_failures().is_empty());
        sm.truncate(1);
        assert_eq!(sm.files().count(), 1);
    }

    #[test]
    fn a_failed_deferred_read_is_empty_text_and_a_read_failure() {
        let mut sm = SourceMap::new();
        let id = sm.add_deferred("c.velt", Box::new(|| Err("it changed".to_string())));
        // Not read: no failure yet.
        assert!(sm.read_failures().is_empty());
        assert_eq!(sm.get(id).text(), "");
        assert_eq!(sm.line_col(id, 5), (1, 1));
        assert_eq!(sm.read_failures(), vec![(id, "it changed".to_string())]);
        assert_eq!(sm.get(id).deferred_error(), Some("it changed"));
    }
}
