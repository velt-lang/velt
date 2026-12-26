//! A function just compiled, as [`Code`].

use cranelift_module::{DataId, FuncId, ModuleDeclarations, ModuleRelocTarget};
use rustc_hash::FxHashMap;
use velt_vir::tls::TlsCall;
use velt_vir::vir::{self, ExternFn, StaticId};

use super::{
    call_shape, Code, CodeData, CodePosition, CodeReloc, CodeUnwind, Extent, KeptCode,
    SharedStatic, Target,
};
use crate::compile::Compiled;
use crate::function::LibFunction;
use crate::module::Declarations;
use crate::unwind::Unwind;

/// What the module's ids stand for in the program.
pub(crate) struct Names<'a> {
    program: &'a vir::Program,
    kept: &'a dyn KeptCode,
    statics: FxHashMap<DataId, u32>,
    externs: FxHashMap<FuncId, usize>,
    /// The program's functions' [`call_shape`]s.
    shapes: FxHashMap<FuncId, u32>,
    /// The extern whose storage (`velt_tls_data_<id>`) a data object is.
    tls: FxHashMap<DataId, usize>,
    /// The extern that continues an unwind (`velt_eh_resume`).
    resume: Option<usize>,
    unwind_resume: Option<FuncId>,
}

impl<'a> Names<'a> {
    pub(crate) fn new(
        program: &'a vir::Program,
        decls: &Declarations,
        kept: &'a dyn KeptCode,
    ) -> Self {
        let statics = (decls.statics.iter().enumerate()).map(|(i, &d)| (d, i as u32));
        let externs = decls.externs.iter().take(program.externs.len());
        let externs = externs.enumerate().filter_map(|(i, id)| Some(((*id)?, i)));
        let shapes = decls.funcs.iter().zip(&program.funcs);
        let shapes = shapes
            .map(|(&id, f)| (id, call_shape(program, f)))
            .collect();
        let tls = (program.externs.iter().enumerate())
            .filter_map(|(i, e)| {
                let call = TlsCall::of_symbol(&e.symbol)?;
                Some((*decls.tls.get(&call.id())?, i))
            })
            .collect();
        Names {
            program,
            kept,
            statics: statics.collect(),
            externs: externs.collect(),
            shapes,
            tls,
            resume: (program.externs.iter()).position(|e| velt_vir::eh::is_resume(&e.symbol)),
            unwind_resume: decls.unwind_resume,
        }
    }
}

/// One function's code in the making.
struct Making<'a> {
    names: &'a Names<'a>,
    declared: &'a ModuleDeclarations,
    /// Where its lines are counted from.
    start: vir::SrcLoc,
    extent: Option<Extent>,
    code: Code,
    symbols: FxHashMap<String, u32>,
    statics: FxHashMap<u32, Target>,
    /// The constants being taken, so that one that leads back to itself is noticed.
    open: Vec<u32>,
}

/// `func` as compiled, free of the module. Of `func` it reads what is left of a function whose code
/// was freed (bodies.rs). `Err`: why it can't be.
pub(crate) fn take(
    names: &Names,
    declared: &ModuleDeclarations,
    func: &vir::Function,
    compiled: &Compiled,
    extent: Option<Extent>,
) -> Result<Code, String> {
    known_by_name(&func.symbol)?;
    let mut types = compiled.lines.iter().flat_map(|l| &l.types);
    if !types.all(|t| t.lasts()) {
        return Err("a variable's type is this program's alone".into());
    }
    let mut m = Making {
        names,
        declared,
        start: compiled.start,
        extent,
        code: Code {
            shape: call_shape(names.program, func),
            baseline: func.baseline,
            moves: extent.is_some_and(|_| compiled.contained),
            line: compiled.start.line,
            bytes: compiled.code.bytes.clone(),
            align: compiled.code.align,
            unwind: (compiled.unwind.as_ref())
                .map(|(_, _, u)| encode_unwind(u))
                .transpose()?,
            sites: (compiled.sites.iter().map(|s| (s.ret_addr, s.pad))).collect(),
            pad_returns: compiled.seh_rets.clone(),
            lines: compiled.lines.clone(),
            ..Code::default()
        },
        symbols: FxHashMap::default(),
        statics: FxHashMap::default(),
        open: vec![],
    };
    if !m.code.sites.is_empty() || !m.code.pad_returns.is_empty() {
        m.resumes()?;
    }
    for r in &compiled.code.relocs {
        let target = m.target(&r.name)?;
        let kind = super::reloc_kind::number(r.kind)
            .ok_or_else(|| format!("a relocation of kind {:?}", r.kind))?;
        m.code.relocs.push(CodeReloc {
            at: r.offset,
            kind,
            addend: r.addend,
            target,
        });
    }
    Ok(m.code)
}

impl Making<'_> {
    fn target(&mut self, name: &ModuleRelocTarget) -> Result<Target, String> {
        Ok(match name {
            ModuleRelocTarget::FunctionOffset(_, at) => Target::Own(*at),
            ModuleRelocTarget::LibCall(call) => Target::Lib(format!("{call:?}")),
            ModuleRelocTarget::KnownSymbol(symbol) => Target::Known(format!("{symbol:?}")),
            ModuleRelocTarget::User {
                namespace: 0,
                index,
            } => self.function(FuncId::from_u32(*index))?,
            ModuleRelocTarget::User { index, .. } => {
                let id = DataId::from_u32(*index);
                match self.names.statics.get(&id) {
                    Some(&s) => self.static_(s)?,
                    None => self.module_data(id)?,
                }
            }
        })
    }

    fn function(&mut self, id: FuncId) -> Result<Target, String> {
        let decl = self.declared.get_function_decl(id);
        let Some(name) = decl.name.clone() else {
            return Err("it uses a function without a symbol".into());
        };
        if let Some(&e) = self.names.externs.get(&id) {
            self.add_extern(self.names.program.externs[e].clone());
        } else if self.names.unwind_resume == Some(id) {
            self.resumes()?;
        } else if let Some(lib) = LibFunction::of_name(&name) {
            // One translation declares by itself (`fmod`).
            self.add_extern(import(name.clone(), lib));
        }
        known_by_name(&name)?;
        Ok(self.symbol(name, self.names.shapes.get(&id).copied()))
    }

    /// Data the module made itself: a `ThreadLocal`'s storage, the slot of Windows' cleanup pads.
    fn module_data(&mut self, id: DataId) -> Result<Target, String> {
        let Some(name) = self.declared.get_data_decl(id).name.clone() else {
            return Err("it uses data without a symbol".into());
        };
        match self.names.tls.get(&id) {
            Some(&e) => self.add_extern(self.names.program.externs[e].clone()),
            None => self.resumes()?,
        }
        Ok(self.symbol(name, None))
    }

    /// It needs what cleanup pads need in the module: the extern that brings it.
    fn resumes(&mut self) -> Result<(), String> {
        let e = (self.names.resume).ok_or("it has cleanup pads the program knows nothing of")?;
        self.add_extern(self.names.program.externs[e].clone());
        Ok(())
    }

    fn add_extern(&mut self, mut e: ExternFn) {
        if self.code.externs.iter().any(|x| x.symbol == e.symbol) {
            return;
        }
        // Structs by value: the call is compiled, and the link needs only the symbol. The types
        // are the program's.
        if e.c_abi.take().is_some() {
            e.params = vec![];
            e.ret = vir::Ty::Unit;
        }
        self.code.externs.push(e);
    }

    fn symbol(&mut self, name: String, shape: Option<u32>) -> Target {
        let n = self.code.symbols.len() as u32;
        let n = *self.symbols.entry(name).or_insert_with_key(|name| {
            // The place of the call moves with the caller, and the name with it.
            self.code.moves &= !velt_vir::mangle::names_a_place(name);
            self.code.symbols.push(name.clone());
            self.code.shapes.push(shape.unwrap_or(0));
            n
        });
        Target::Symbol(n)
    }

    fn static_(&mut self, s: u32) -> Result<Target, String> {
        if let Some(t) = self.statics.get(&s) {
            return Ok(t.clone());
        }
        let data = &self.names.program.statics[s as usize];
        let target = if data.mutable.is_some() || data.symbol.is_some() {
            self.shared(data)?
        } else if let Some(at) = self.moves(data) {
            self.code.positions.push(at);
            Target::Position(self.code.positions.len() as u32 - 1)
        } else if data.address_free {
            self.constant(s, data)?
        } else {
            let name = self.names.kept.table_name(StaticId(s));
            let name = name.ok_or("it uses a static whose address counts")?;
            self.code.tables.push(name);
            Target::Table(self.code.tables.len() as u32 - 1)
        };
        self.statics.insert(s, target.clone());
        Ok(target)
    }

    /// The text of `data`, if that names a place in the function's own file.
    fn moves(&mut self, data: &vir::StaticData) -> Option<CodePosition> {
        let at = data.place.filter(|at| at.file == self.start.file)?;
        let Some((_, vir::Const::Static(text))) = data.relocs.first() else {
            return None;
        };
        let text = &self.names.program.statics.get(text.0 as usize)?.bytes;
        let place = format!(":{}:{}", at.line, at.col);
        let before = std::str::from_utf8(text).ok()?.strip_suffix(&place)?;
        self.code.moves &= self.extent.is_some_and(|e| e.has(at));
        Some(CodePosition {
            before: before.into(),
            below: (i64::from(at.line) - i64::from(self.start.line)) as i32,
            column: at.col,
        })
    }

    fn shared(&mut self, data: &vir::StaticData) -> Result<Target, String> {
        let import = data.linkage == vir::Linkage::Import;
        if !import && !data.relocs.is_empty() {
            return Err("it uses a static under a symbol with addresses in it".into());
        }
        self.code.shared.push(SharedStatic {
            id: data.mutable,
            symbol: data.symbol.clone(),
            import,
            c_global: data.c_global,
            bytes: match import {
                true => vec![],
                false => data.bytes.clone(),
            },
            align: data.align,
        });
        Ok(Target::Shared(self.code.shared.len() as u32 - 1))
    }

    fn constant(&mut self, s: u32, data: &vir::StaticData) -> Result<Target, String> {
        if self.open.contains(&s) {
            return Err("it uses constants that lead back to themselves".into());
        }
        self.open.push(s);
        let mut relocs = Vec::with_capacity(data.relocs.len());
        for (at, c) in &data.relocs {
            let program = self.names.program;
            let target = match c {
                vir::Const::Func(f) => {
                    let f = program.func(*f);
                    known_by_name(&f.symbol)?;
                    self.symbol(f.symbol.clone(), Some(call_shape(program, f)))
                }
                vir::Const::Extern(e) => {
                    let e = program.ext(*e).clone();
                    let symbol = e.symbol.clone();
                    self.add_extern(e);
                    self.symbol(symbol, None)
                }
                vir::Const::Static(s) => self.static_(s.0)?,
                other => return Err(format!("a constant with the address of {other}")),
            };
            relocs.push((*at, target));
        }
        self.open.pop();
        self.code.data.push(CodeData {
            bytes: data.bytes.clone(),
            align: data.align,
            relocs,
        });
        Ok(Target::Data(self.code.data.len() as u32 - 1))
    }
}

/// A symbol lowering told apart from an equal one by a number (velt_vir `lower/keys.rs`) is another
/// function in another program.
fn known_by_name(symbol: &str) -> Result<(), String> {
    match symbol.contains("$dup") {
        true => Err(format!("`{symbol}` is numbered in this program alone")),
        false => Ok(()),
    }
}

/// The C library function `lib`, called `symbol`, as an extern.
fn import(symbol: String, lib: LibFunction) -> ExternFn {
    ExternFn {
        symbol,
        params: vec![lib.ty(); 2],
        ret: lib.ty(),
        noreturn: false,
        host: None,
        c_decl: None,
        variadic: false,
        c_abi: None,
    }
}

pub(super) fn encode_unwind(unwind: &Unwind) -> Result<CodeUnwind, String> {
    match unwind {
        Unwind::Cranelift(info) => postcard::to_allocvec(info)
            .map(CodeUnwind::Cranelift)
            .map_err(|e| format!("its unwind information: {e}")),
        Unwind::WindowsX64(record) => Ok(CodeUnwind::WindowsX64(record.clone())),
        Unwind::WindowsX64Handler(..) => Err("it has a handler of its own".into()),
    }
}
