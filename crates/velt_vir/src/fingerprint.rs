//! Fingerprints of functions and layouts that do not depend on VIR ids, so a function can be
//! compared with a function of another program or another version of the program.
//!
//! VIR refers to functions, aggregates and statics by index, and indices shift with any edit.
//! A fingerprint therefore names functions and externs by symbol, statics by their contents
//! and aggregates by their structure (name, size, alignment, fields); link mode also spells an
//! extern's declaration. Source locations and debug
//! variables are left out: they do not change what the code does (panic locations are strings,
//! which are part of the statics). Two [`Mode`]s:
//!
//! - [`Mode::HotReload`] (`velt dev`, docs/internals/design/hot-reload.md, phase 3). The
//!   aggregates of async state machines (`… state`, `… promise`) are named only: their layout
//!   follows from the poll function that owns them, and the code that embeds them is recompiled
//!   through its reference to that poll function (`classify`), so a child's new layout does not
//!   count as an edit of every function that awaits it (or of `main`). A text names an aggregate
//!   by the digest of its spelling, and statics deeper than 8 levels are named only, for speed.
//!   The location an error records for an `Uncaught …` report (the argument of std's
//!   `setThrownAt` and `fillThrownAt`) is left out: nearly every call that may throw records one, so
//!   counting it would make an edit that only moves lines change `main` and force a restart. So
//!   is every other text that says where in the source something is (`StaticData::position`).
//! - [`Mode::Link`] (the cached std object, docs/internals/design/std-object.md): whether a
//!   function's code compiled elsewhere is right for this program. Nothing recompiles a function
//!   the other way, so every omission above is unsound there: state aggregates and every nesting
//!   level count by structure, statics by their whole relocation graph, and the throw location
//!   is part of the code, and so are whether the function is a poll function, its gated target
//!   and every extern's declaration (signature and `noreturn`, which LLVM declares on it and
//!   lowering keeps from the first declaration of the symbol). The parameter
//!   attributes callers uphold (vir.rs invariant 9) are compared apart ([`attrs_hold`]): they
//!   depend on the whole program (a type module state can reach loses `frozen`), and code that
//!   assumed fewer of them is right for a program whose callers guarantee more.
//!
//!   Equal link fingerprints do not prove two things. Callees: functions are named by symbol,
//!   so a callee whose body changed leaves its caller's fingerprint unchanged. A function may
//!   link only when every function it reaches matches too: direct calls, `Const::Func` in its
//!   operands (closures, glue pointers) and in relocations of the statics it reaches, internal
//!   functions included (closures, glue, generic instances, and small functions the object
//!   build inlined into its copy). And statics compared or written by address: statics are
//!   equal by contents, but a copy of a static in another object is another address than the
//!   program's, so a static atomic (`StaticData::mutable`, such as the words of
//!   std/sync/epoch/reclaim.velt) or a table compared by address would be two words or two
//!   tables. The std cache doesn't copy them: it names them (vir.rs invariant 13), and linked
//!   code uses the program's one copy (std-object.md "Identity of statics").
//!   [`Canon::reaches_mutable_static`] tells whether code reaches such a word, for a cache that
//!   copies code instead of naming its statics; no build uses it.
//!
//! Fingerprints are std's SipHash with fixed keys: the same for one compiler binary, which is all
//! either use needs (a session; a std object is keyed by the compiler that built it).

mod code;

use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use crate::vir::{
    AggId, BasicBlock, Callee, Const, ExternId, Function, Operand, Place, Program, Proj, Rvalue,
    StaticId, Stmt, Terminator, Ty,
};

pub use code::code_bytes;

/// A 128-bit fingerprint (two independent 64-bit hashes of the canonical text).
pub type Fingerprint = u128;

/// What the fingerprints are for (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Versions of one program in a `velt dev` session.
    HotReload,
    /// Code compiled into another object (the cached std object), linked into this program.
    Link,
}

/// Is `name` the aggregate of an async state machine (pinned to its version in hot reload)?
pub fn is_state_layout(name: &str) -> bool {
    name.ends_with(" state") || name.ends_with(" promise")
}

/// The prints of statics by how far down they were reached ([`Canon::static_print`]).
type Printed = std::collections::HashMap<(StaticId, usize), Fingerprint>;

/// Canonical spellings of one program's aggregates and statics, computed once.
pub struct Canon<'p> {
    program: &'p Program,
    mode: Mode,
    names: Cow<'p, Names>,
}

/// What a [`Canon`] computed of a program's aggregates and statics, apart from the program: kept
/// between the versions of a `velt dev` session, whose tables mostly grow ([`Canon::resume`]).
#[derive(Clone, Default)]
pub struct Names {
    aggs: Vec<String>,
    /// How [`Mode::HotReload`]'s texts name each aggregate: a digest of its spelling. A module
    /// state's tuple holds every module-level value, and each function that reads one names it:
    /// spelled out, the texts of 480 modules' functions were 667 MB.
    agg_names: Vec<String>,
    statics: Vec<Fingerprint>,
    /// The symbols of std's `setThrownAt` and `fillThrownAt` (std/lang/hooks/uncaught.velt),
    /// whose argument [`Mode::HotReload`] leaves out.
    throw_places: [String; 2],
}

impl Names {
    /// [`Canon::static_fingerprint`] of static `id`.
    pub fn static_fingerprint(&self, id: StaticId) -> Fingerprint {
        self.statics.get(id.0 as usize).copied().unwrap_or(0)
    }
}

impl<'p> Canon<'p> {
    /// Precompute the program's aggregate and static spellings.
    pub fn new(program: &'p Program, mode: Mode) -> Self {
        let names = Names {
            throw_places: [
                crate::mangle::mangle(velt_common::std_hook!(set_thrown_at)),
                crate::mangle::mangle(velt_common::std_hook!(fill_thrown_at)),
            ],
            ..Names::default()
        };
        Canon::resume(program, mode, names)
    }

    /// The spellings of `program`, whose first aggregates and statics are the ones `names` holds:
    /// only those after them are spelled.
    pub fn resume(program: &'p Program, mode: Mode, names: Names) -> Self {
        let mut canon = Canon {
            program,
            mode,
            names: Cow::Owned(names),
        };
        let mut aggs = vec![None; program.aggs.len()];
        for i in canon.names.aggs.len()..program.aggs.len() {
            canon.agg_text(AggId(i as u32), &mut aggs);
        }
        let new = aggs.drain(canon.names.aggs.len()..);
        let new: Vec<String> = new.map(Option::unwrap_or_default).collect();
        if mode == Mode::HotReload {
            let names = new.iter().map(|text| format!(" {}", digest(text)));
            canon.names.to_mut().agg_names.extend(names);
        }
        canon.names.to_mut().aggs.extend(new);
        // A static's text names those far below it as ones not spelled yet (`static_print`).
        let mut statics = std::mem::take(&mut canon.names.to_mut().statics);
        let mut done = Printed::default();
        for i in statics.len()..program.statics.len() {
            statics.push(canon.static_print(StaticId(i as u32), &mut vec![], &mut done));
        }
        canon.names.to_mut().statics = statics;
        canon
    }

    /// The spellings of `program` as `names` holds them, all of them: another [`Canon`] of the same
    /// program made them. For threads that spell functions while the program is taken apart.
    pub fn with(program: &'p Program, mode: Mode, names: &'p Names) -> Self {
        Canon {
            program,
            mode,
            names: Cow::Borrowed(names),
        }
    }

    /// The spellings, for a later version of the program ([`Canon::resume`]).
    pub fn into_names(self) -> Names {
        self.names.into_owned()
    }

    /// The fingerprint of static `id`: its bytes, alignment, writability and what its
    /// relocations point at, by content, and its symbol and linkage when it has them (vir.rs
    /// invariant 13). Before any static is named, this is its contents alone.
    pub fn static_fingerprint(&self, id: StaticId) -> Fingerprint {
        self.names.static_fingerprint(id)
    }

    /// The structural spelling of aggregate `id` (hot reload: state machines by name only).
    pub fn agg(&self, id: AggId) -> &str {
        self.names
            .aggs
            .get(id.0 as usize)
            .map_or("?", String::as_str)
    }

    /// The fingerprint of `func`: signature, locals and code.
    pub fn function(&self, func: &Function) -> Fingerprint {
        fingerprint(&self.text(func))
    }

    /// How `func` is called: what it takes and gives.
    pub fn signature(&self, func: &Function) -> Fingerprint {
        let mut out = String::new();
        func.params.iter().for_each(|t| self.ty(&mut out, *t));
        out.push(')');
        self.ty(&mut out, func.ret);
        fingerprint(&out)
    }

    /// [`Self::function`] with each reference to a prebuilt hook's function spelled as one to its
    /// entry point in the hook's object (`velt_hook_<name>`, an extern): the same for code that
    /// calls a module compiled into the program and code that calls it in `velt dev`'s hook
    /// library (veltc `prebuilt_jit.rs`), as a reload moves modules between the two. For a key
    /// that asks whether two versions' code makes the same values (the module state's, which a
    /// reload keeps when the key holds); whether a function changed is [`Self::function`]'s.
    pub fn function_hooks_as_entries(&self, func: &Function) -> Fingerprint {
        hooks_as_entries(&self.text(func))
    }

    /// The canonical text [`Self::function`] fingerprints, for a key of its own (the std cache
    /// hashes it, BLAKE3, next to the compiler and target).
    pub fn text(&self, func: &Function) -> String {
        let mut out = String::new();
        let _ = write!(out, "fn(");
        func.params.iter().for_each(|t| self.ty(&mut out, *t));
        let _ = write!(out, ")");
        self.ty(&mut out, func.ret);
        // How a function C calls takes or returns C structs by value is part of its code.
        if let Some(c) = &func.c_abi {
            let _ = write!(out, " C{c:?}");
        }
        if self.mode == Mode::Link {
            let _ = write!(out, " poll={} target={:?}", func.is_poll, func.target);
            // Calls LLVM inlines as call-site hints (`Function::inline_calls`) are part of the
            // code.
            for f in &func.inline_calls {
                let _ = write!(out, " inline F{}", self.func_name(f.0));
            }
        }
        for local in &func.locals {
            self.ty(&mut out, local.ty);
        }
        for (i, block) in func.blocks.iter().enumerate() {
            let _ = write!(out, "\nbb{i}:");
            for stmt in &block.stmts {
                self.stmt(&mut out, stmt);
            }
            self.term(&mut out, &block.term);
        }
        out
    }

    /// The spelling of aggregate `id`, once per aggregate (`memo`; aggregates nest by value, never
    /// in a cycle). Link: whole, but for a long one inside it, which goes by the digest of its
    /// spelling: written out, types that hold two of the next one double at each level. Hot
    /// reload: each one inside it by its digest, state machines by name.
    fn agg_text(&self, id: AggId, memo: &mut Vec<Option<String>>) -> String {
        let done = self.names.aggs.get(id.0 as usize);
        if let Some(done) = done.or_else(|| memo.get(id.0 as usize)?.as_ref()) {
            return done.clone();
        }
        let link = self.mode == Mode::Link;
        let Some(layout) = self.program.aggs.get(id.0 as usize) else {
            return format!("agg?{}", id.0);
        };
        let mut out = format!("{{{}", layout.name);
        if link || !is_state_layout(&layout.name) {
            let _ = write!(out, " {}/{}", layout.size, layout.align);
            for (ty, offset) in &layout.fields {
                match ty {
                    Ty::Agg(inner) => {
                        let mut inner = self.agg_text(*inner, memo);
                        if !link || inner.len() > WHOLE {
                            inner = digest(&inner);
                        }
                        let _ = write!(out, " {inner}@{offset}");
                    }
                    scalar => {
                        let _ = write!(out, " {scalar:?}@{offset}");
                    }
                }
            }
        }
        out.push('}');
        if let Some(slot) = memo.get_mut(id.0 as usize) {
            *slot = Some(out.clone());
        }
        out
    }

    /// How a function's text names aggregate `id`: the same for two aggregates exactly when their
    /// spellings are.
    fn agg_name(&self, id: AggId) -> &str {
        match self.mode {
            Mode::Link => self.agg(id),
            Mode::HotReload => self
                .names
                .agg_names
                .get(id.0 as usize)
                .map_or("?", String::as_str),
        }
    }

    /// The fingerprint of static `id`'s contents and of what its relocations point at. Hot
    /// reload: statics 8 levels down count by contents only. Link: the whole graph; a static
    /// already on the way to this one (`path`, a cycle such as two vtables naming each other)
    /// counts by its position on the way.
    fn static_print(
        &self,
        id: StaticId,
        path: &mut Vec<StaticId>,
        done: &mut Printed,
    ) -> Fingerprint {
        // Hot reload: the same at the same depth, whatever the way there. Tables name each other
        // many times over (a type's names its fields', each of which names others'), so spelled
        // anew on each way they took seconds of a large program's start.
        let at = (self.mode == Mode::HotReload).then_some((id, path.len()));
        if let Some(print) = at.and_then(|at| done.get(&at)) {
            return *print;
        }
        let print = self.static_print_anew(id, path, done);
        if let Some(at) = at {
            done.insert(at, print);
        }
        print
    }

    fn static_print_anew(
        &self,
        id: StaticId,
        path: &mut Vec<StaticId>,
        done: &mut Printed,
    ) -> Fingerprint {
        let Some(data) = self.program.statics.get(id.0 as usize) else {
            return 0;
        };
        // Only shown: `velt dev` writes the text an edit moved into the running program.
        if data.position && self.mode == Mode::HotReload {
            return fingerprint("a position");
        }
        // The cycle collector's list of types, given to it by `main`, which has run: what the list
        // of a later version adds, the collector takes for something it can't look through.
        if self.mode == Mode::HotReload && data.is_glue_list() {
            return fingerprint("a list of glue");
        }
        let depth = path.len();
        path.push(id);
        // The bytes by their hash: written out as text they were most of a build's time here.
        let bytes = fingerprint_of(data.bytes.as_slice());
        let mut out = format!("{} {} {bytes:x}", data.align, data.bytes.len());
        // Static atomics with the same starting value are different words.
        if let Some(id) = data.mutable {
            let _ = write!(out, " M{id:x}");
        }
        // One whose address means something is another static than its bytes alone.
        if !data.address_free && data.relocs.is_empty() {
            out.push_str(" one");
        }
        // A named static (invariant 13) is that symbol's copy.
        if let Some(symbol) = &data.symbol {
            let _ = write!(out, " {symbol} {:?}", data.linkage);
        }
        for (offset, target) in &data.relocs {
            let _ = write!(out, " @{offset}=");
            let on_path = path.iter().position(|p| p == target_static(target));
            match target {
                Const::Static(_) if self.mode == Mode::Link && on_path.is_some() => {
                    let _ = write!(out, "back{}", on_path.unwrap_or_default());
                }
                // Hot reload: static tables point at each other only shallowly (vtables, string
                // objects).
                Const::Static(s) if self.mode == Mode::Link || depth < 8 => {
                    let _ = write!(out, "S{:x}", self.static_print(*s, path, done));
                }
                other => self.constant(&mut out, other),
            }
        }
        path.pop();
        fingerprint(&out)
    }

    fn ty(&self, out: &mut String, ty: Ty) {
        match ty {
            Ty::Agg(id) => out.push_str(self.agg_name(id)),
            scalar => out.push_str(scalar_name(scalar)),
        }
    }

    fn constant(&self, out: &mut String, c: &Const) {
        let _ = match c {
            Const::Int(v) => write!(out, " {v}"),
            Const::Float(v) => write!(out, " f{:x}", v.to_bits()),
            Const::Bool(b) => write!(out, " {b}"),
            Const::Unit => write!(out, " ()"),
            Const::Static(s) => write!(
                out,
                " S{:x}",
                self.names.statics.get(s.0 as usize).copied().unwrap_or(0)
            ),
            Const::Func(f) => write!(out, " F{}", self.func_name(f.0)),
            Const::Extern(e) => {
                self.extern_ref(out, e.0);
                Ok(())
            }
        };
    }

    /// Extern `id` as the texts name it.
    pub fn extern_text(&self, id: ExternId) -> String {
        let mut out = String::new();
        self.extern_ref(&mut out, id.0);
        out
    }

    /// An extern by symbol; link mode adds its declaration (a host function's import too).
    fn extern_ref(&self, out: &mut String, id: u32) {
        let _ = write!(out, " E{}", self.extern_name(id));
        if let Some(e) = self.program.externs.get(id as usize) {
            if self.mode == Mode::Link {
                let _ = write!(out, "({:?}){:?}{}", e.params, e.ret, e.noreturn);
                if e.variadic {
                    out.push_str(" ...");
                }
                // How C structs by value cross (#2187 layer 3) is part of the call.
                if let Some(c) = &e.c_abi {
                    let _ = write!(out, " C{c:?}");
                }
                // A host function's import and manifest line (what crosses) are part of it.
                if let Some(h) = &e.host {
                    let _ = write!(out, " H{:?}", h.manifest_line());
                }
            }
        }
    }

    /// Whether `func` reaches a static the program writes (`StaticData::mutable`): through its
    /// operands, and through the relocations of the statics it reaches. Its copy in another
    /// object would write another word (module docs). It looks only at `func`'s own code and
    /// statics, not its callees', so it must run on every function of the link fixpoint.
    pub fn reaches_mutable_static(&self, func: &Function) -> bool {
        let mut seen = vec![false; self.program.statics.len()];
        let mut work: Vec<StaticId> = vec![];
        let mut push = |c: &Const, work: &mut Vec<StaticId>| {
            if let Const::Static(s) = c {
                if let Some(slot) = seen.get_mut(s.0 as usize).filter(|done| !**done) {
                    *slot = true;
                    work.push(*s);
                }
            }
        };
        for op in operands(func) {
            if let Operand::Const(c, _) = op {
                push(c, &mut work);
            }
        }
        while let Some(id) = work.pop() {
            let Some(data) = self.program.statics.get(id.0 as usize) else {
                continue;
            };
            if data.mutable.is_some() {
                return true;
            }
            data.relocs.iter().for_each(|(_, c)| push(c, &mut work));
        }
        false
    }

    fn func_name(&self, id: u32) -> &str {
        self.program
            .funcs
            .get(id as usize)
            .map_or("?", |f| f.symbol.as_str())
    }

    fn extern_name(&self, id: u32) -> &str {
        self.program
            .externs
            .get(id as usize)
            .map_or("?", |e| e.symbol.as_str())
    }

    fn place(&self, out: &mut String, place: &Place) {
        out.push_str(" _");
        number(out, place.local.0);
        for proj in &place.proj {
            match proj {
                Proj::Field(n) => {
                    out.push('.');
                    number(out, *n);
                }
                Proj::Deref(ty) => {
                    out.push_str(".*");
                    self.ty(out, *ty);
                }
                Proj::Cast(id) => {
                    out.push_str(" as ");
                    out.push_str(self.agg_name(*id));
                }
            }
        }
    }

    fn operand(&self, out: &mut String, op: &Operand) {
        match op {
            Operand::Copy(place) => self.place(out, place),
            Operand::Const(c, ty) => {
                self.constant(out, c);
                self.ty(out, *ty);
            }
        }
    }

    fn rvalue(&self, out: &mut String, rv: &Rvalue) {
        match rv {
            Rvalue::Use(op) => self.operand(out, op),
            Rvalue::Unary(op, a) => {
                let _ = write!(out, " {op:?}");
                self.operand(out, a);
            }
            Rvalue::Binary(op, a, b) => {
                let _ = write!(out, " {op:?}");
                self.operand(out, a);
                self.operand(out, b);
            }
            Rvalue::Cast(a, ty) => {
                out.push_str(" cast");
                self.operand(out, a);
                self.ty(out, *ty);
            }
            Rvalue::AddrOf(place) => {
                out.push_str(" &");
                self.place(out, place);
            }
            Rvalue::Aggregate(id, ops) => {
                out.push_str(" agg ");
                out.push_str(self.agg_name(*id));
                ops.iter().for_each(|op| self.operand(out, op));
            }
            Rvalue::Intrinsic(i, ops) => {
                let _ = write!(out, " {}", i.name());
                ops.iter().for_each(|op| self.operand(out, op));
            }
        }
    }

    fn stmt(&self, out: &mut String, stmt: &Stmt) {
        out.push_str("\n ");
        match stmt {
            Stmt::Assign(place, rv) => {
                self.place(out, place);
                out.push_str(" =");
                self.rvalue(out, rv);
            }
            Stmt::MemCopy { dst, src, size } => {
                let _ = write!(out, "memcopy {size}");
                self.operand(out, dst);
                self.operand(out, src);
            }
            Stmt::MemCopyDyn {
                dst,
                src,
                len,
                overlapping,
            } => {
                let _ = write!(out, "memcopy {overlapping}");
                [dst, src, len].iter().for_each(|op| self.operand(out, op));
            }
            Stmt::MemSet { dst, byte, len } => {
                out.push_str("memset");
                [dst, byte, len].iter().for_each(|op| self.operand(out, op));
            }
            Stmt::Nop => {}
        }
    }

    fn term(&self, out: &mut String, term: &Terminator) {
        out.push_str("\n ");
        match term {
            Terminator::Goto(b) => {
                let _ = write!(out, "goto {}", b.0);
            }
            Terminator::Branch { cond, then, els } => {
                let _ = write!(out, "branch {} {}", then.0, els.0);
                self.operand(out, cond);
            }
            Terminator::Switch {
                value,
                cases,
                default,
            } => {
                let _ = write!(out, "switch {cases:?} {}", default.0);
                self.operand(out, value);
            }
            Terminator::Return(op) => {
                out.push_str("return");
                self.operand(out, op);
            }
            Terminator::Call {
                callee,
                args,
                dest,
                next,
                unwind,
            } => {
                self.call(out, callee, args, dest.as_ref(), next.0);
                // Only programs that catch have unwind edges: every other text is unchanged.
                if let Some(pad) = unwind {
                    let _ = write!(out, " unwind {}", pad.0);
                }
            }
            Terminator::Unreachable => out.push_str("unreachable"),
        }
    }

    fn call(
        &self,
        out: &mut String,
        callee: &Callee,
        args: &[Operand],
        dest: Option<&Place>,
        next: u32,
    ) {
        let _ = write!(out, "call {next}");
        match callee {
            Callee::Func(f) => {
                let name = self.func_name(f.0);
                let _ = write!(out, " F{name}");
                if self.mode == Mode::HotReload
                    && self.names.throw_places.iter().any(|p| *p == name)
                {
                    return;
                }
            }
            Callee::Extern(e) => {
                self.extern_ref(out, e.0);
            }
            Callee::Ptr(through) => {
                let (target, params, ret) = (&through.target, &through.params, &through.ret);
                self.operand(out, target);
                params.iter().for_each(|t| self.ty(out, *t));
                self.ty(out, *ret);
            }
        }
        args.iter().for_each(|a| self.operand(out, a));
        if let Some(dest) = dest {
            out.push_str(" ->");
            self.place(out, dest);
        }
    }
}

/// Whether code compiled for `compiled`'s parameter attributes is right for callers that uphold
/// `here`'s (vir.rs invariant 9): every fact it assumed holds here too. Assuming fewer is fine.
pub fn attrs_hold(compiled: &Function, here: &Function) -> bool {
    compiled.params.len() == here.params.len()
        && (0..compiled.params.len()).all(|i| {
            let (a, b) = (compiled.param_attr(i), here.param_attr(i));
            (!a.noalias || b.noalias)
                && (!a.readonly || b.readonly)
                && (!a.frozen || b.frozen)
                && (!a.nonnull || b.nonnull)
                && a.dereferenceable <= b.dereferenceable
        })
}

/// The positions `func`'s code names (`StaticData::position`), in the order of its operands:
/// functions with one hot-reload fingerprint name as many, each where the other does.
pub fn positions(program: &Program, func: &Function) -> Vec<StaticId> {
    let mut out = vec![];
    for op in operands(func) {
        if let Operand::Const(Const::Static(s), _) = op {
            if (program.statics.get(s.0 as usize)).is_some_and(|d| d.position) {
                out.push(*s);
            }
        }
    }
    out
}

/// Every operand of `func`'s code.
pub fn operands(func: &Function) -> Vec<&Operand> {
    func.blocks.iter().flat_map(block_operands).collect()
}

/// Every operand of `block`, its terminator's too.
pub fn block_operands(block: &BasicBlock) -> Vec<&Operand> {
    let mut out = vec![];
    for stmt in &block.stmts {
        match stmt {
            Stmt::Assign(_, rv) => match rv {
                Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => out.push(a),
                Rvalue::Binary(_, a, b) => out.extend([a, b]),
                Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => out.extend(ops),
                Rvalue::AddrOf(_) => {}
            },
            Stmt::MemCopy { dst, src, .. } => out.extend([dst, src]),
            Stmt::MemCopyDyn { dst, src, len, .. } => out.extend([dst, src, len]),
            Stmt::MemSet { dst, byte, len } => out.extend([dst, byte, len]),
            Stmt::Nop => {}
        }
    }
    match &block.term {
        Terminator::Branch { cond: a, .. }
        | Terminator::Switch { value: a, .. }
        | Terminator::Return(a) => out.push(a),
        Terminator::Call { callee, args, .. } => {
            if let Callee::Ptr(through) = callee {
                out.push(&through.target);
            }
            out.extend(args);
        }
        Terminator::Goto(_) | Terminator::Unreachable => {}
    }
    out
}

/// A space and `ty` as `{:?}` writes it, which every operand of a function's text ends with:
/// through the formatter they were a third of its time.
fn scalar_name(ty: Ty) -> &'static str {
    match ty {
        Ty::I8 => " I8",
        Ty::I16 => " I16",
        Ty::I32 => " I32",
        Ty::I64 => " I64",
        Ty::U8 => " U8",
        Ty::U16 => " U16",
        Ty::U32 => " U32",
        Ty::U64 => " U64",
        Ty::F32 => " F32",
        Ty::F64 => " F64",
        Ty::Bool => " Bool",
        Ty::Ptr => " Ptr",
        Ty::V128 => " V128",
        Ty::Unit => " Unit",
        Ty::Agg(_) => " Agg",
    }
}

/// `n` in decimal, without the formatter.
fn number(out: &mut String, n: u32) {
    if n >= 10 {
        number(out, n / 10);
    }
    out.push((b'0' + (n % 10) as u8) as char);
}

/// The static a relocation target names, if it is one (else an id no static has).
fn target_static(target: &Const) -> &StaticId {
    const NONE: StaticId = StaticId(u32::MAX);
    match target {
        Const::Static(s) => s,
        _ => &NONE,
    }
}

/// [`Canon::function_hooks_as_entries`] of the function whose canonical text is `text`.
pub fn hooks_as_entries(text: &str) -> Fingerprint {
    let entries = hook_entries();
    // Words are separated by spaces and lines by newlines; a function's name is a word.
    let lines: Vec<String> = (text.split('\n'))
        .map(|line| {
            let words: Vec<std::borrow::Cow<str>> = (line.split(' '))
                .map(|w| match w.strip_prefix('F').and_then(|n| entries.get(n)) {
                    Some(entry) => format!("E{entry}").into(),
                    None => w.into(),
                })
                .collect();
            words.join(" ")
        })
        .collect();
    fingerprint(&lines.join("\n"))
}

/// Is `symbol` a function that [`hooks_as_entries`] spells as its entry point?
pub fn has_entry(symbol: &str) -> bool {
    hook_entries().contains_key(symbol)
}

/// Each prebuilt hook's function (its mangled qualified name) to its entry point's symbol in its
/// module's object ([`Canon::function_hooks_as_entries`]).
fn hook_entries() -> &'static std::collections::HashMap<String, String> {
    use velt_common::std_hooks::{prebuilt, HOOKS};
    static ENTRIES: std::sync::OnceLock<std::collections::HashMap<String, String>> =
        std::sync::OnceLock::new();
    ENTRIES.get_or_init(|| {
        (HOOKS.iter())
            .filter(|h| h.prebuilt)
            .map(|h| (crate::mangle::mangle(h.qualified()), prebuilt::symbol(h)))
            .collect()
    })
}

/// The longest spelling of an aggregate that one around it repeats (`Canon::agg_text`).
const WHOLE: usize = 256;

/// The [`fingerprint`] of an aggregate's spelling, as a word of a text.
fn digest(text: &str) -> String {
    format!("#{:x}", fingerprint(text))
}

/// Two independent 64-bit hashes of `text` (std's SipHash with fixed keys, so the result is the
/// same for one compiler binary).
pub fn fingerprint(text: &str) -> Fingerprint {
    fingerprint_of(text)
}

/// [`fingerprint`] of any value.
fn fingerprint_of(value: impl Hash) -> Fingerprint {
    let mut a = DefaultHasher::new();
    value.hash(&mut a);
    let mut b = DefaultHasher::new();
    0x5eed_u32.hash(&mut b);
    value.hash(&mut b);
    (u128::from(a.finish()) << 64) | u128::from(b.finish())
}
