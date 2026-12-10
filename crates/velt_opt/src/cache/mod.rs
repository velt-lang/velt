//! A cache of optimized VIR (#2943, "optimize only what changed"): the release pipeline's output
//! per group of functions, stored in the build cache and spliced into a later build whose group
//! has the same key, so an edit re-optimizes the groups it changed and their callers only.
//!
//! - `codec`: a function's optimized VIR as bytes that name what lies outside the function by
//!   what it is, not by its index in one program (functions and externs by symbol, aggregates by
//!   structure, statics by their contents and relocations, files by path), and back into another
//!   program's indices. A reference the other program cannot resolve makes the entry unusable
//!   there (a miss), never a wrong function.
//!
//! - `keys`: the groups of the lowered program and the key of each.
//! - `store`: a group's entry, and the checking mode that compares hits with a fresh run.
//!
//! Every entry starts with [`version`], a hash of the VIR definitions the codec reads: a change
//! of any of them makes every older entry a miss instead of a misread.

pub(crate) mod codec;
mod decode;
pub(crate) mod keys;
pub(crate) mod store;

pub(crate) use codec::{encode_function, Names};
pub(crate) use decode::{decode_function, Resolve};

/// The codec's version: a fingerprint of the sources of the types it writes, so an entry
/// written by a build with other VIR definitions never decodes (a miss).
pub(crate) fn version() -> u128 {
    static VERSION: std::sync::OnceLock<u128> = std::sync::OnceLock::new();
    *VERSION.get_or_init(|| {
        let sources = [
            include_str!("../../../velt_vir/src/vir.rs"),
            include_str!("../../../velt_vir/src/vir/intrinsic.rs"),
            include_str!("../../../velt_vir/src/vir/debug.rs"),
            include_str!("../../../velt_vir/src/math.rs"),
            include_str!("../../../velt_common/src/cpu_features.rs"),
            include_str!("codec.rs"),
            include_str!("decode.rs"),
        ];
        velt_vir::fingerprint::fingerprint(&sources.concat())
    })
}

/// `VELT_OPT_CODEC_CHECK=1`: every function of the optimized `program` (but those describing
/// variables, which the cache doesn't hold) must come back from the codec as it was, or the
/// build stops with an ICE naming the first that doesn't. The goldens and the benchmark
/// programs run with it to show the codec loses nothing.
pub(crate) fn check_round_trip(program: &velt_vir::vir::Program) {
    if std::env::var_os("VELT_OPT_CODEC_CHECK").is_none() {
        return;
    }
    let (names, resolve) = (Names::of(program), Resolve::of(program));
    for f in &program.funcs {
        let Some(bytes) = encode_function(&names, f) else {
            continue;
        };
        let back = decode_function(&resolve, &bytes);
        let (want, got) = (format!("{f:?}"), back.as_ref().map(|b| format!("{b:?}")));
        if got.as_deref() != Some(want.as_str()) {
            // Two statics with the same contents: the cache would miss, which is not a loss.
            if back.is_none() && ambiguous_static(program, f) {
                continue;
            }
            let got = got.unwrap_or_else(|| "(no function: a name didn't resolve)".into());
            let at = (want.bytes().zip(got.bytes()))
                .position(|(a, b)| a != b)
                .unwrap_or(want.len().min(got.len()));
            let around = |s: &str| {
                s.get(at.saturating_sub(60)..(at + 60).min(s.len()))
                    .unwrap_or("")
                    .to_string()
            };
            panic!(
                "ICE: the optimized-VIR codec doesn't round-trip `{}`: at byte {at}, want …{}… got …{}…",
                f.symbol,
                around(&want),
                around(&got)
            );
        }
    }
}

/// Whether `f` names a static another static of `program` has the same contents as.
fn ambiguous_static(program: &velt_vir::vir::Program, f: &velt_vir::vir::Function) -> bool {
    let canon = velt_vir::fingerprint::Canon::new(program, velt_vir::fingerprint::Mode::Link);
    let mut seen = std::collections::HashMap::new();
    for i in 0..program.statics.len() {
        *seen
            .entry(canon.static_fingerprint(velt_vir::vir::StaticId(i as u32)))
            .or_insert(0) += 1;
    }
    let text = format!("{f:?}");
    (0..program.statics.len()).any(|i| {
        seen[&canon.static_fingerprint(velt_vir::vir::StaticId(i as u32))] > 1
            && text.contains(&format!("Static(StaticId({i}))"))
    })
}

#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tests;
