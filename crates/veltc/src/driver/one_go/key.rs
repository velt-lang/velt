//! What a debug build's compiled function depends on, found before the passes over it, the
//! translation and the compilation run: its lowered code and everything they read besides it
//! ([`Parts`]). Two functions with the same parts are compiled to the same code, whatever else is
//! in their programs.
//!
//! Each part stands alone, so that a check can leave one out and see what it is for. What is
//! common to many functions (an aggregate, how a callee is declared, a file's path) goes in by a
//! digest made once ([`Table`]).

use std::sync::OnceLock;

use velt_build_cache::{Key, KeyHasher};
use velt_codegen_cl::Refs;
use velt_opt::{Asked, DebugPlan};
use velt_vir::fingerprint::{code_bytes, Canon, Mode, Names};
use velt_vir::vir::{Const, DebugTyId, FuncId, Function, Program, SrcLoc, Ty};

/// The parts by name, in the order [`Parts::of`] gives them.
pub(super) const PARTS: [&str; 10] = [
    "build", "symbol", "kind", "code", "same", "named", "names", "vars", "lines", "asked",
];

/// What the code of one function depends on, as [`PARTS`] says.
#[derive(Default)]
pub(super) struct Parts {
    bytes: Vec<u8>,
    /// Where each part ends.
    ends: Vec<usize>,
}

impl Parts {
    /// Those of `func`, function `id` as it is before the passes, and what it refers to.
    pub fn of(
        table: &Table,
        program: &Program,
        plan: &DebugPlan,
        id: FuncId,
        func: &Function,
    ) -> (Parts, Refs) {
        let mut asked = plan.asked(id, func);
        // The same order in every program.
        let symbol = |f: &FuncId| program.func(*f).symbol.as_str();
        asked.makes.sort_by(|a, b| symbol(a).cmp(symbol(b)));
        let refs = Refs::of(id, func, &asked.makes);
        let mut p = Parts::default();
        p.bytes.reserve(4 << 10);
        p.digest(&table.build);
        p.end();
        p.text(&func.symbol);
        p.end();
        p.kind(program, func);
        p.end();
        code_bytes(func, &|agg| table.aggs[agg.0 as usize], &mut p.bytes);
        p.end();
        p.numbers(refs.pattern());
        p.end();
        for c in refs.list().iter().skip(1) {
            p.named(table, program, c);
        }
        p.end();
        p.names(func);
        p.end();
        p.vars(table, program, func, refs.start());
        p.end();
        p.lines(table, program, func, refs.start());
        p.end();
        p.asked(&asked);
        p.end();
        (p, refs)
    }

    /// Each part by itself.
    pub fn each(&self) -> impl Iterator<Item = &[u8]> {
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        starts
            .zip(&self.ends)
            .map(|(from, &to)| &self.bytes[from..to])
    }

    /// The key of them all.
    pub fn key(&self) -> Key {
        let ends: Vec<u8> = (self.ends.iter())
            .flat_map(|&e| (e as u64).to_le_bytes())
            .collect();
        let mut h = KeyHasher::new();
        h.part(b"velt function 1");
        h.part(&ends);
        h.part(&self.bytes);
        h.finish()
    }

    fn end(&mut self) {
        self.ends.push(self.bytes.len());
    }

    /// LEB128.
    fn number(&mut self, mut n: u32) {
        while n >= 0x80 {
            self.bytes.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.bytes.push(n as u8);
    }

    fn numbers(&mut self, list: &[u32]) {
        list.iter().for_each(|&n| self.number(n));
    }

    fn digest(&mut self, d: &u128) {
        self.bytes.extend_from_slice(&d.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u32);
        self.bytes.extend_from_slice(text.as_bytes());
    }

    /// What is said of the function itself. Some of it no debug build's code goes by today (what
    /// callers guarantee, that it is cold): it is here so that a backend may.
    fn kind(&mut self, program: &Program, func: &Function) {
        let Function {
            symbol: _,
            params: _,
            ret: _,
            locals: _,
            blocks: _,
            linkage,
            locs: _,
            param_attrs,
            is_poll,
            target,
            baseline,
            cold,
            rare,
            keeps_registers,
            inline,
            inline_calls,
            stops_unwind,
            called_by_name,
            c_abi,
            // (One that was put away has been taken out: the group it is compiled in does that.)
            packed: _,
        } = func;
        let flags = [
            is_poll,
            baseline,
            cold,
            rare,
            keeps_registers,
            stops_unwind,
            called_by_name,
        ];
        self.bytes.extend(flags.map(|&f| u8::from(f)));
        self.bytes.extend([*linkage as u8, *inline as u8]);
        // Few functions have either.
        let rare = target.is_empty() && c_abi.is_none();
        self.bytes.push(u8::from(rare));
        if !rare {
            self.text(&format!("{target:?} {c_abi:?}"));
        }
        self.number(param_attrs.len() as u32);
        for a in param_attrs {
            let flags = [a.noalias, a.readonly, a.frozen, a.nonnull];
            self.bytes.extend(flags.map(u8::from));
            self.bytes.extend(a.dereferenceable.to_le_bytes());
        }
        for f in inline_calls {
            self.text(&program.func(*f).symbol);
        }
    }

    /// How something it names, or may name once the passes are through, is declared; of a static,
    /// all that is in it, but for a place in the source.
    fn named(&mut self, table: &Table, program: &Program, c: &Const) {
        match c {
            Const::Func(f) => {
                let i = f.0 as usize;
                let made = table.funcs[i].get_or_init(|| table.declared(program, *f));
                self.digest(made);
            }
            Const::Extern(e) => self.digest(&table.externs[e.0 as usize]),
            // Code takes only the address of a text that says where in the source something is.
            Const::Static(s) if program.statics[s.0 as usize].position => self.digest(&1),
            Const::Static(s) => self.digest(&table.names.static_fingerprint(*s)),
            _ => {}
        }
    }

    /// The names a debugger shows, and those of the parameters (the out-pointer's says what it is).
    fn names(&mut self, func: &Function) {
        for (i, l) in func.locals.iter().enumerate() {
            let name = l.name.as_ref();
            let name = name.filter(|_| i < func.params.len() || l.debug.is_some());
            let said = u8::from(l.lent) | u8::from(l.counts_live) << 1;
            self.bytes.push(said | u8::from(name.is_some()) << 2);
            if let Some(name) = name {
                self.text(name);
            }
        }
    }

    /// The variables a debugger shows: the types by their keys, which hold what they are made of.
    fn vars(&mut self, table: &Table, program: &Program, func: &Function, start: Option<SrcLoc>) {
        for (i, l) in (0..).zip(&func.locals) {
            let Some(d) = &l.debug else {
                continue;
            };
            self.number(i);
            self.debug_ty(program, d.ty);
            self.bytes.extend([d.by_ref, d.param].map(u8::from));
            self.at(table, Some(d.decl), start);
            self.at(table, d.end, start);
        }
    }

    fn debug_ty(&mut self, program: &Program, id: DebugTyId) {
        let t = program.debug_ty(id);
        self.digest(&t.key);
        // One that means something in this program alone.
        if t.key == 0 {
            self.number(id.0);
            self.text(&t.name);
        }
    }

    /// Each from where the function starts: the code of a function that only moved is as it was, also
    /// one whose package lies elsewhere, so the path of its file is no part. Runs of statements are at one place, which is said once.
    fn lines(&mut self, table: &Table, program: &Program, func: &Function, start: Option<SrcLoc>) {
        self.bytes.push(u8::from(program.files.is_empty()));
        let file = start.and_then(|at| table.files.get(at.file as usize));
        self.bytes.push(u8::from(file.is_some()));
        let mut run: Option<(Option<SrcLoc>, u32)> = None;
        for block in &func.locs {
            self.number(block.len() as u32);
            for &at in block {
                match &mut run {
                    Some((of, n)) if *of == at => *n += 1,
                    _ => {
                        if let Some((_, n)) = run.replace((at, 1)) {
                            self.number(n);
                        }
                        self.at(table, at, start);
                    }
                }
            }
        }
        if let Some((_, n)) = run {
            self.number(n);
        }
    }

    /// A place: one in the file the function starts in by how far below `start` it is.
    fn at(&mut self, table: &Table, at: Option<SrcLoc>, start: Option<SrcLoc>) {
        let Some(SrcLoc { file, line, col }) = at else {
            self.bytes.push(0);
            return;
        };
        match start.filter(|s| s.file == file) {
            Some(start) => {
                self.bytes.push(2);
                let below = line.wrapping_sub(start.line) as i32;
                self.number(((below << 1) ^ (below >> 31)) as u32);
            }
            None => {
                self.bytes.push(1);
                self.digest(table.files.get(file as usize).unwrap_or(&0));
                self.number(line);
            }
        }
        self.number(col);
    }

    fn asked(&mut self, asked: &Asked) {
        // `makes` is among what it refers to.
        let Asked {
            done,
            facts,
            makes: _,
        } = asked;
        self.bytes.push(u8::from(*done));
        self.text(facts);
    }
}

/// What many functions of one program have in common, each by a digest.
pub(super) struct Table {
    /// What is the same for every function of the build: the compiler, the target, the CPU and
    /// what the start-up check is told of it.
    build: u128,
    pub names: Names,
    aggs: Vec<u128>,
    externs: Vec<u128>,
    files: Vec<u128>,
    /// How each function is declared, worked out when a caller asks.
    funcs: Vec<OnceLock<u128>>,
}

impl Table {
    pub fn new(program: &Program, build: &str) -> Table {
        let canon = Canon::new(program, Mode::Link);
        let ids = 0..program.aggs.len() as u32;
        let aggs = ids.map(|i| digest(canon.agg(velt_vir::vir::AggId(i)).as_bytes()));
        let ids = 0..program.externs.len() as u32;
        let externs = ids.map(|i| {
            let text = canon.extern_text(velt_vir::vir::ExternId(i));
            digest(text.as_bytes())
        });
        Table {
            build: digest(build.as_bytes()),
            aggs: aggs.collect(),
            externs: externs.collect(),
            files: program.files.iter().map(|f| digest(f.as_bytes())).collect(),
            funcs: program.funcs.iter().map(|_| OnceLock::new()).collect(),
            names: canon.into_names(),
        }
    }

    /// How a caller sees function `id`.
    fn declared(&self, program: &Program, id: FuncId) -> u128 {
        let f = program.func(id);
        let mut p = Parts::default();
        p.text(&f.symbol);
        for &ty in f.params.iter().chain([&f.ret]) {
            match ty {
                Ty::Agg(agg) => p.digest(&self.aggs[agg.0 as usize]),
                scalar => p.text(&format!("{scalar:?}")),
            }
        }
        // The name of its last parameter says whether a caller lends it a slot.
        let last = (f.params.len().checked_sub(1)).and_then(|i| f.locals.get(i)?.name.as_deref());
        p.bytes.push(u8::from(last == Some("ret.out")));
        p.bytes.push(f.linkage as u8);
        p.text(&format!("{:?}", f.c_abi));
        digest(&p.bytes)
    }
}

fn digest(bytes: &[u8]) -> u128 {
    let key = Key::of(&[bytes]).0;
    u128::from_le_bytes(std::array::from_fn(|i| key[i]))
}
