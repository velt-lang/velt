//! The functions C calls (`vir::Function::stops_unwind`, `@export("c_name")`): a panic that
//! unwinds into one aborts the process, as clang does for a `noexcept` function and Rust for an
//! `extern "C"` one. Each call in it that can unwind is an `invoke` whose unwind edge goes to one
//! landing pad calling `abort`, for the Itanium unwinder of Linux and macOS a personality that
//! runs a cleanup for any exception, Rust's panics among them. On macOS it is libSystem's
//! (`__gcc_personality_v0`). On Linux the module defines its own ([`OWN_PERSONALITY`]), which
//! aborts itself when the unwind reaches the frame: the musl kit has no libgcc, and against glibc
//! libgcc's would bring the whole unwinder into a program that never catches (#5514: std has
//! functions C calls, a thread's entry for one). On Windows a `cleanuppad`
//! under `__C_specific_handler`, a termination handler (`__finally`), which runs for every
//! exception that unwinds the frame: Velt's
//! (`RaiseException`) and Rust's panics (C++ exceptions) alike. (`__CxxFrameHandler3` skips its
//! cleanups for an exception that is not C++, so a Velt panic passed it.)
//!
//! Missing unwind information alone would not do: LLVM writes it anyway with `-g` (its CFI goes to
//! `.eh_frame` as the other functions'), and a call in tail position becomes a jump, which leaves
//! no frame of the export to stop at. An `invoke` is never a tail call, and its landing pad is
//! reached in the unwinder's second phase, after the first one found the `catchPanic` above.

use crate::target::{Os, Target};

use super::Emitter;

/// The landing pad's label.
const PAD: &str = "velt.abort";

/// The personality of an export on Linux. Every call that can unwind out of such a frame has
/// the abort pad, so nothing is looked up: the search phase passes (`_URC_CONTINUE_UNWIND`, 8), to
/// find the catch above, and the cleanup phase (`_UA_CLEANUP_PHASE`, 2) ends the process.
const OWN_PERSONALITY: &str = "\
define linkonce_odr hidden i32 @velt_eh_stop_unwind(i32 %v, i32 %a, i64 %c, ptr %e, ptr %x) nounwind {
  %cleanup = and i32 %a, 2
  %here = icmp ne i32 %cleanup, 0
  br i1 %here, label %stop, label %pass
stop:
  call void @abort() noreturn nounwind
  unreachable
pass:
  ret i32 8
}";

/// How a function C calls stops an unwind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pad {
    /// Itanium: `landingpad … cleanup` with libSystem's personality (macOS).
    Landing,
    /// Itanium on Linux: `landingpad … cleanup` with [`OWN_PERSONALITY`].
    LandingOwn,
    /// Windows: `cleanuppad` under `__C_specific_handler`.
    Cleanup,
}

impl Pad {
    /// The pad `function` needs, if it is one C calls.
    pub(super) fn of(function: &velt_vir::vir::Function, target: &Target) -> Option<Pad> {
        function.stops_unwind.then_some(match target.os {
            Os::Windows => Pad::Cleanup,
            Os::Linux => Pad::LandingOwn,
            _ => Pad::Landing,
        })
    }

    fn personality(self) -> &'static str {
        match self {
            Pad::Landing => "@__gcc_personality_v0",
            Pad::LandingOwn => "@velt_eh_stop_unwind",
            Pad::Cleanup => "@__C_specific_handler",
        }
    }
}

impl Emitter<'_> {
    /// Whether a call of `target` becomes an `invoke` (LLVM's intrinsics stay calls: most can't be
    /// invoked, and none unwinds).
    pub(super) fn invokes(&self, target: &str) -> bool {
        self.pad.is_some() && !target.starts_with("@llvm.")
    }

    /// `invoke` in place of the call `text` (`call <ret> <target>(<args>)[ attrs]`), continuing
    /// at a fresh label, which the caller places after it.
    pub(super) fn invoke_text(&mut self, text: &str) -> (String, String) {
        let label = format!("inv{}", self.invokes_made);
        self.invokes_made += 1;
        let rest = text.strip_prefix("call ").unwrap_or(text);
        (
            format!("invoke {rest} to label %{label} unwind label %{PAD}"),
            label,
        )
    }

    /// The landing pad, after the function's blocks, and ` personality …` for its `define` line;
    /// empty for a function that isn't one C calls or has no `invoke` (its calls were inlined).
    pub(super) fn finish_pad(&mut self) -> String {
        let Some(pad) = self.pad.filter(|_| self.invokes_made > 0) else {
            return String::new();
        };
        let p = pad.personality();
        self.intrinsics.need(match pad {
            Pad::LandingOwn => OWN_PERSONALITY.to_string(),
            Pad::Landing | Pad::Cleanup => format!("declare i32 {p}(...)"),
        });
        self.intrinsics
            .need("declare void @abort() noreturn nounwind".to_string());
        self.label(PAD);
        match pad {
            Pad::Landing | Pad::LandingOwn => {
                self.line("%velt.lp = landingpad { ptr, i32 } cleanup");
                self.line("call void @abort() noreturn nounwind");
            }
            Pad::Cleanup => {
                self.line("%velt.cp = cleanuppad within none []");
                self.line("call void @abort() noreturn nounwind [ \"funclet\"(token %velt.cp) ]");
            }
        }
        self.line("unreachable");
        format!(" personality ptr {p}")
    }
}
