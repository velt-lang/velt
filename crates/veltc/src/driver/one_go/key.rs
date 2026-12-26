//! What a debug build's compiled function depends on, found before the passes over it, the
//! translation and the compilation run: its lowered code and everything they read besides it
//! ([`Parts`]). Two functions with the same parts are compiled to the same code, whatever else is
//! in their programs.
//!
//! Each part stands alone, so that a check can leave one out and see what it is for.

use std::fmt::Write as _;

use velt_codegen_cl::Refs;
use velt_opt::Asked;
use velt_vir::fingerprint::Canon;
use velt_vir::vir::{self, Const, Function, Program, Ty};

/// The parts by name, in the order [`Parts::of`] gives them.
pub(super) const PARTS: [&str; 10] = [
    "build", "symbol", "kind", "code", "same", "callees", "names", "vars", "lines", "asked",
];

/// What the code of one function depends on, spelled as [`PARTS`] says.
pub(super) struct Parts(pub [String; PARTS.len()]);

impl Parts {
    /// `func`'s, as it is before the passes. `build`: what is the same for every function of the
    /// build (the compiler, the target, the CPU and what the start-up check is told of it).
    pub fn of(
        build: &str,
        program: &Program,
        canon: &Canon,
        func: &Function,
        asked: &Asked,
        refs: &Refs,
    ) -> Parts {
        let spell = Spell { program, canon };
        // Some of this no debug build's code goes by today (what callers guarantee, that it is
        // cold); it is said of the function itself, so that a backend may.
        let kind = format!(
            "{:?} {} {} {} {:?} {} {} {:?} {:?}",
            func.linkage,
            func.baseline,
            func.cold,
            func.rare,
            func.inline,
            func.stops_unwind,
            func.called_by_name,
            func.c_abi,
            func.param_attrs,
        );
        Parts([
            build.to_string(),
            func.symbol.clone(),
            kind,
            canon.text(func),
            format!("{:?}", refs.pattern()),
            spell.callees(refs),
            spell.names(func),
            spell.vars(func),
            spell.lines(func),
            format!("{} {}", asked.done, asked.facts),
        ])
    }
}

struct Spell<'a> {
    program: &'a Program,
    canon: &'a Canon<'a>,
}

impl Spell<'_> {
    fn ty(&self, ty: Ty) -> String {
        match ty {
            Ty::Agg(id) => self.canon.agg(id).to_string(),
            scalar => format!("{scalar:?}"),
        }
    }

    /// How each function it names is declared, or may name once the passes are through.
    fn callees(&self, refs: &Refs) -> String {
        let funcs = refs.list().iter().skip(1).filter_map(|c| match c {
            Const::Func(f) => Some(self.declared(*f)),
            _ => None,
        });
        funcs.collect()
    }

    fn declared(&self, id: vir::FuncId) -> String {
        let f = self.program.func(id);
        let mut out = format!("{}(", f.symbol);
        for &ty in &f.params {
            let _ = write!(out, "{}, ", self.ty(ty));
        }
        // The name of its last parameter says whether a caller lends it a slot.
        let last = (f.params.len().checked_sub(1)).and_then(|i| f.locals.get(i)?.name.as_deref());
        let _ = writeln!(
            out,
            ") {} {:?} {:?} {}",
            self.ty(f.ret),
            f.linkage,
            f.c_abi,
            last == Some("ret.out")
        );
        out
    }

    fn names(&self, func: &Function) -> String {
        let locals = func.locals.iter();
        let names = locals.map(|l| format!("{:?} {} {}\n", l.name, l.lent, l.counts_live));
        names.collect()
    }

    /// The variables a debugger shows: the types by their keys, which hold what they are made of.
    fn vars(&self, func: &Function) -> String {
        let mut out = String::new();
        for (i, l) in func.locals.iter().enumerate() {
            let Some(d) = &l.debug else {
                continue;
            };
            let t = self.program.debug_ty(d.ty);
            let own = (t.key == 0).then_some((d.ty, &t.name));
            let kind = std::mem::discriminant(&t.kind);
            let _ = writeln!(
                out,
                "{i} {:x} {own:?} {kind:?} {} {}",
                t.key, d.by_ref, d.param
            );
            self.at(&mut out, Some(d.decl));
            self.at(&mut out, d.end);
        }
        out
    }

    fn lines(&self, func: &Function) -> String {
        let mut out = format!("{}", self.program.files.is_empty());
        for block in &func.locs {
            out.push('\n');
            block.iter().for_each(|&at| self.at(&mut out, at));
        }
        out
    }

    fn at(&self, out: &mut String, at: Option<vir::SrcLoc>) {
        let _ = match at {
            Some(at) => {
                let file = self.program.files.get(at.file as usize);
                write!(
                    out,
                    " {}:{}:{}",
                    file.map_or("?", String::as_str),
                    at.line,
                    at.col
                )
            }
            None => write!(out, " -"),
        };
    }
}
