//! JS string methods over `VeltStr`: all of them are std's now (std/lang/string/, std/prelude/
//! string.velt; #2198, #2816, #2196). What is left here is the runtime's own cut of a byte range
//! and position helpers, for the runtime's tests ([`slice`]).
//!
//! Positions and lengths count UTF-16 code units, as in JavaScript (#377 phase 2b,
//! docs/internals/design/strings.md); a string may hold lone surrogates (#377).

pub mod slice;
