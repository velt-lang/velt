//! The words that are the session's, not a version's: one for each thread-local key and each static atomic, which
//! every version imports.

use velt_vir::vir;

use super::DevSession;

/// A word the loaded code reads and writes for the rest of the process, starting as `value`
/// (like a function's slot, `trampoline::Slot`).
pub(super) fn leaked(value: u64) -> &'static std::sync::atomic::AtomicU64 {
    Box::leak(Box::new(std::sync::atomic::AtomicU64::new(value)))
}

/// The host's word at `address` (a static atomic of the host's, in the symbol table
/// [`DevSession::new`] takes), set to `value`.
fn hosted(address: usize, value: u64) -> &'static std::sync::atomic::AtomicU64 {
    // SAFETY: the host's symbol table names a process static's word by the address of a
    // word of the host's (veltc `dev/host.c`, a `uint64_t`), which lives for the process.
    let word = unsafe { &*(address as *const std::sync::atomic::AtomicU64) };
    word.store(value, std::sync::atomic::Ordering::Relaxed);
    word
}

impl DevSession {
    /// The session's key slot of each `ThreadLocal` the program uses, made on first sight.
    pub(super) fn tls_key_slots(&mut self, program: &vir::Program) -> Vec<(String, usize)> {
        let mut out = vec![];
        for e in &program.externs {
            let Some(call) = velt_vir::tls::TlsCall::of_symbol(&e.symbol) else {
                continue;
            };
            let slot = *self.tls_keys.entry(call.id()).or_insert_with(|| leaked(0));
            let address = slot as *const std::sync::atomic::AtomicU64 as usize;
            let name = velt_vir::tls::key_symbol(call.id());
            if !out.iter().any(|(n, _)| *n == name) {
                out.push((name, address));
            }
        }
        out
    }

    /// The session's word of each static atomic the program uses, made on first sight. A named
    /// one the host's symbol table defines (std's process statics, `velt_process_*`: the host's
    /// words, which std's hook libraries import too) is the host's word, set to the program's
    /// starting value on first sight.
    pub(super) fn static_atomic_words(&mut self, program: &vir::Program) -> Vec<(String, usize)> {
        let mut out = vec![];
        for s in &program.statics {
            let Some(id) = s.mutable else {
                continue;
            };
            let runtime = &self.runtime;
            let word = *self.static_atomics.entry(id).or_insert_with(|| {
                if let Some(word) = crate::hook_libraries::word(s, id) {
                    return word;
                }
                let mut start = [0u8; 8];
                let n = s.bytes.len().min(8);
                start[..n].copy_from_slice(&s.bytes[..n]);
                let start = u64::from_le_bytes(start);
                let host = (s.symbol.as_deref())
                    .and_then(|sym| runtime.iter().find(|(n, _)| n == sym))
                    .map(|(_, address)| *address);
                match host {
                    Some(address) => hosted(address, start),
                    None => leaked(start),
                }
            });
            let address = word as *const std::sync::atomic::AtomicU64 as usize;
            out.push((velt_vir::atomic::static_symbol(id), address));
        }
        out
    }
}
