//! Places in the source.

/// A source position: 1-based line and column (in bytes) in `Program::files[file]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SrcLoc {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

/// Where a function's definition is in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// Its first word, after a doc comment (`export`, `async`, `function`, a method's name); a
    /// class starts at its name.
    pub start: SrcLoc,
    /// The last line that has a part of it: that of a function's closing brace.
    pub last: u32,
}
