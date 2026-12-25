//! The counted types of a program's last debug build, in the build cache: the next one starts
//! lowering from them (`velt_vir::lower_started`) and then needs one pass over the program, not
//! two. They are a hint: a missing, old or damaged entry costs the second pass.

use velt_build_cache::Key;
use velt_vir::CountedSeed;

use super::{vir_key, BuildOptions, Emit, Session, VirFor};
use crate::build_cache;

/// The build cache's kind of entry.
const KIND: &str = "counted";

/// Where the last build of a program left its counted types, and what they were.
pub(super) struct LastCounted {
    key: Key,
    text: String,
}

impl LastCounted {
    /// For a debug build of an executable with a build cache; `None` for any other. A build that
    /// gives its key (`vir_key`) lowers as if it were the first.
    pub(super) fn of(sess: &Session, opts: &BuildOptions, dest: VirFor) -> Option<LastCounted> {
        let program = dest == VirFor::Link && opts.emit == Emit::Exe && !sess.generator_build;
        if !program || opts.release || sess.counted_seed.is_some() || vir_key::wanted() {
            return None;
        }
        let cache = build_cache::cache()?;
        let input = std::path::absolute(&opts.input).ok()?;
        let key = Key::of(&[
            build_cache::compiler_identity().hex().as_bytes(),
            opts.target().as_bytes(),
            input.as_os_str().as_encoded_bytes(),
        ]);
        let text = cache.get_key(KIND, &key);
        Some(LastCounted {
            key,
            text: (text.and_then(|t| String::from_utf8(t).ok())).unwrap_or_default(),
        })
    }

    /// The types to start from: none before the first build, or when it left none.
    pub(super) fn seed(&self) -> Option<CountedSeed> {
        CountedSeed::from_text(&self.text).filter(|s| !s.is_empty())
    }

    /// Keeps `seed` for the next build.
    pub(super) fn keep(&self, seed: &CountedSeed) {
        let text = seed.to_text();
        if text != self.text {
            if let Some(cache) = build_cache::cache() {
                cache.replace_key(KIND, &self.key, text.as_bytes());
            }
        }
    }
}
