//! Compiled functions kept between builds: [`Code`] is a function's machine code free of the
//! module it was compiled in, so a later build defines it without translating or compiling it,
//! and without its VIR (docs/internals/design/build-architecture.md).
//!
//! What it refers to is by name: functions and what the module declares by symbol; its constants
//! go with it, and equal ones become one again. A static whose address counts
//! (`vir::StaticData::address_free` is false: a type's table, a symbol) isn't the function's: the
//! program has one copy, whose contents may depend on the whole program. The code names it
//! ([`KeptCode::table_name`]) and the program that takes the code provides it.
//!
//! `out` makes a [`Code`] of a function just compiled; `into` defines one in a module.

use velt_vir::vir::{ExternFn, FuncId, StaticId};

mod check;
pub(crate) mod into;
pub(crate) mod out;
mod reloc_kind;
mod shape;

pub use shape::call_shape;
pub(crate) use shape::has_out_pointer;

/// Where a build finds the functions compiled before and leaves those it compiles. The caller
/// answers for the code being right for the program: the same target, settings and compiler, and
/// the same answers to all the function's lowering asked.
pub trait KeptCode: Sync {
    /// The code of `program.funcs[func]`, which needs no blocks then: only its symbol, signature,
    /// linkage and `stops_unwind` are read. What it calls is in `program.funcs` too. It passed
    /// [`Code::check`] and [`Code::fits`]: without its VIR there is nothing to fall back to here.
    fn code(&self, func: FuncId) -> Option<&Code>;
    /// The program's static of this name ([`KeptCode::table_name`]).
    fn table(&self, name: &[u8]) -> Option<StaticId>;
    /// Whether to hand `func`'s code to [`KeptCode::made`] once it is compiled.
    fn wants(&self, func: FuncId) -> bool;
    /// A name for the static `table`, whose address counts, that means the same in every
    /// program; `None`: a function using it can't be kept.
    fn table_name(&self, table: StaticId) -> Option<Vec<u8>>;
    /// `func`'s code, or why it can't be kept. In the functions' order, on the calling thread.
    fn made(&self, func: FuncId, code: Result<Code, String>);
    /// A type the debug information of kept code names, or one such a type does.
    fn debug_type(&self, key: u128) -> Option<&CodeType>;
    /// A type that code handed to [`KeptCode::made`] names, once per build, before that code.
    fn made_type(&self, key: u128, ty: CodeType);
}

/// A compiled function, free of the module it was compiled in.
#[derive(Clone, Debug, Default)]
pub struct Code {
    /// The function's own [`call_shape`].
    pub shape: u32,
    /// Compiled for the baseline CPU, as start-up code (`vir::Function::baseline`).
    pub baseline: bool,
    pub bytes: Vec<u8>,
    pub align: u32,
    pub relocs: Vec<CodeReloc>,
    /// The symbols [`Target::Symbol`] names: functions of the program, externs, and what the
    /// module makes for them (a `ThreadLocal`'s storage).
    pub symbols: Vec<String>,
    /// The [`call_shape`] each of `symbols` had: 0 for one that is no function of the program.
    pub shapes: Vec<u32>,
    /// The externs it uses, for a program that doesn't have them itself. Those a backend makes
    /// code or data for (`velt_tls_*`, `velt_eh_*`) are among them.
    pub externs: Vec<ExternFn>,
    /// Its constants; one refers only to those before it.
    pub data: Vec<CodeData>,
    /// Statics the program has one copy of, known by an id or a symbol.
    pub shared: Vec<SharedStatic>,
    /// The names of the statics whose address counts.
    pub tables: Vec<Vec<u8>>,
    pub unwind: Option<CodeUnwind>,
    /// Its calls with a landing pad: return address and pad (offsets).
    pub sites: Vec<(u32, u32)>,
    /// The return addresses of its calls with a cleanup pad on Windows x64 (offsets).
    pub pad_returns: Vec<u32>,
    pub lines: Option<CodeLines>,
}

/// An address the linker writes into the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeReloc {
    pub at: u32,
    /// Its kind, by a number that stays the same (`reloc_kind`).
    pub kind: u8,
    pub addend: i64,
    pub target: Target,
}

/// What a relocation points at; the numbers index [`Code`]'s lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// This offset in the function itself.
    Own(u32),
    Symbol(u32),
    Data(u32),
    Shared(u32),
    Table(u32),
    /// A function of Cranelift's own (`LibCall`), by its name there.
    Lib(String),
    /// A symbol the linker knows (`KnownSymbol`), by its name in Cranelift.
    Known(String),
}

/// A constant (`vir::StaticData`) of which every object may hold its own copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeData {
    pub bytes: Vec<u8>,
    pub align: u32,
    /// Absolute addresses in it: a `Symbol`, `Data`, `Shared` or `Table`.
    pub relocs: Vec<(u32, Target)>,
}

/// A static the program has one copy of, without addresses in it: a static atomic's word, or one
/// under a symbol. A program without it gets it from here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedStatic {
    /// `vir::StaticData::mutable`.
    pub id: Option<u64>,
    pub symbol: Option<String>,
    /// Another object defines it.
    pub import: bool,
    pub c_global: bool,
    pub bytes: Vec<u8>,
    pub align: u32,
}

/// A function's unwind information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeUnwind {
    /// Cranelift's own (`UnwindInfo`), encoded.
    Cranelift(Vec<u8>),
    /// A Windows x64 record, without its handler.
    WindowsX64(Vec<u8>),
}

/// The function's source lines, its name and its variables, as finished debug information
/// (`crate::debug_info`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeLines {
    /// The paths of its files.
    pub files: Vec<String>,
    /// Its part of the line program.
    pub sequence: Placed,
    /// Its entry in `.debug_info`.
    pub entry: Placed,
    /// The lists of code ranges its variables' blocks have.
    pub ranges: Placed,
    /// The types of its variables, by key ([`KeptCode::debug_type`]).
    pub types: Vec<u128>,
}

/// A type as debug information, finished, under a key that means the same in every program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeType {
    pub entry: Placed,
    /// The types it refers to, by key.
    pub types: Vec<u128>,
}

/// Bytes that are placed as they are, but for what only the object knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    pub bytes: Vec<u8>,
    /// In the order they come; the bytes there are zero.
    pub holes: Vec<(u32, Hole)>,
}

/// What goes into a place of [`Placed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hole {
    /// The function's address plus this.
    Address(u32),
    /// The number of a file, by its index in [`CodeLines::files`].
    File(u32),
    /// The place of the entry at this offset in the same bytes.
    Own(u32),
    /// The place of a type, by its index in `types`.
    Type(u32),
    /// The place of the list at this offset in [`CodeLines::ranges`].
    Ranges(u32),
}
