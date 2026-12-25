//! [`Code`] defined in a module.

use cranelift_codegen::isa::unwind::UnwindInfo;
use cranelift_module::{
    DataDescription, DataId, FuncId, FuncOrDataId, Linkage, Module, ModuleReloc, ModuleRelocTarget,
};
use rustc_hash::FxHashMap;
use velt_vir::vir::{self, Const, ExternFn};

use super::{call_shape, Code, CodeData, CodeUnwind, KeptCode, SharedStatic, Target};
use crate::module::Declarations;
use crate::unwind::Unwind;
use crate::CodegenResult;

/// A constant's contents: alignment, bytes, and the addresses in it.
type Contents = (u32, Vec<u8>, Vec<(u32, Address)>);
/// A function (`true`) or data object, by its id in the module.
type Address = (bool, u32);

/// The externs the kept functions of `program` use beyond the program's own list.
pub(crate) fn externs(program: &vir::Program, kept: &dyn KeptCode) -> Vec<ExternFn> {
    let mut known: rustc_hash::FxHashSet<&str> = Default::default();
    let mut found = vec![];
    for i in 0..program.funcs.len() {
        for e in kept
            .code(vir::FuncId(i as u32))
            .iter()
            .flat_map(|c| &c.externs)
        {
            if known.insert(&e.symbol) {
                found.push(e.clone());
            }
        }
    }
    found
}

/// What the kept functions defined so far share.
pub(crate) struct Giving<'a> {
    kept: &'a dyn KeptCode,
    program: &'a vir::Program,
    statics: &'a [DataId],
    /// The program's functions' [`call_shape`]s, by their id in the module.
    shapes: Vec<u32>,
    constants: FxHashMap<Contents, DataId>,
    /// Static atomics' words, by their id.
    words: FxHashMap<u64, DataId>,
}

impl<'a> Giving<'a> {
    pub(crate) fn new(
        program: &'a vir::Program,
        decls: &'a Declarations,
        kept: &'a dyn KeptCode,
    ) -> Self {
        let mut constants = FxHashMap::default();
        let mut words = FxHashMap::default();
        for (s, &id) in program.statics.iter().zip(&decls.statics) {
            if let Some(word) = s.mutable {
                words.insert(word, id);
            } else if s.address_free && s.symbol.is_none() {
                if let Some(key) = contents(s, decls) {
                    constants.entry(key).or_insert(id);
                }
            }
        }
        let mut shapes = vec![];
        for (id, f) in decls.funcs.iter().zip(&program.funcs) {
            let id = id.as_u32() as usize;
            if shapes.len() <= id {
                shapes.resize(id + 1, 0);
            }
            shapes[id] = call_shape(program, f);
        }
        Giving {
            kept,
            program,
            shapes,
            statics: &decls.statics,
            constants,
            words,
        }
    }

    /// Defines `func` (declared as `id`) with `code`; its definition starts at `start`.
    pub(crate) fn define<M: Module>(
        &mut self,
        module: &mut M,
        id: FuncId,
        func: &vir::Function,
        code: &Code,
        start: Option<vir::SrcLoc>,
    ) -> CodegenResult<()> {
        let at = |what: String| format!("codegen: the kept code of `{}`: {what}", func.symbol);
        let mut found = Found {
            symbols: Vec::with_capacity(code.symbols.len()),
            ..Found::default()
        };
        code.fits(self.program, func).map_err(at)?;
        if code.moves && start.is_none() {
            return Err(at("the program doesn't say where it is".into()));
        }
        for (name, &shape) in code.symbols.iter().zip(&code.shapes) {
            let known = module.declarations().get_name(name);
            let known = known.ok_or_else(|| at(format!("the program has no `{name}`")))?;
            if let FuncOrDataId::Func(f) = known {
                let here = self.shapes.get(f.as_u32() as usize).copied();
                if shape != 0 && here != Some(shape) {
                    return Err(at(format!("`{name}` has another signature here")));
                }
            }
            found.symbols.push(match known {
                FuncOrDataId::Func(f) => (true, f.as_u32()),
                FuncOrDataId::Data(d) => (false, d.as_u32()),
            });
        }
        for name in &code.tables {
            let table = self.kept.table(name);
            let table = table.and_then(|t| self.statics.get(t.0 as usize));
            let table = table.ok_or_else(|| {
                let name = String::from_utf8_lossy(name).into_owned();
                at(format!("the program has no table `{name}`"))
            })?;
            found.tables.push((false, table.as_u32()));
        }
        for s in &code.shared {
            let id = self.shared(module, s).map_err(at)?;
            found.shared.push((false, id.as_u32()));
        }
        for p in &code.positions {
            let line = start.map_or(0, |s| i64::from(s.line)) + i64::from(p.below);
            let text = format!("{}:{line}:{}", p.before, p.column);
            let id = self.position(module, &text).map_err(at)?;
            found.positions.push((false, id.as_u32()));
        }
        for d in &code.data {
            let id = self.constant(module, d, &found).map_err(at)?;
            found.data.push((false, id.as_u32()));
        }
        let mut relocs = Vec::with_capacity(code.relocs.len());
        for r in &code.relocs {
            let kind = super::reloc_kind::kind(r.kind);
            relocs.push(ModuleReloc {
                offset: r.at,
                kind: kind.ok_or_else(|| at(format!("relocation kind {}", r.kind)))?,
                name: found.name(&r.target, id).map_err(at)?,
                addend: r.addend,
            });
        }
        module
            .define_function_bytes(id, u64::from(code.align), &code.bytes, &relocs)
            .map_err(|e| at(e.to_string()))
    }

    /// The string object of `text` (`vir::StaticData::position`).
    fn position<M: Module>(&mut self, module: &mut M, text: &str) -> Result<DataId, String> {
        let bytes = CodeData {
            bytes: text.into(),
            align: 1,
            relocs: vec![],
        };
        let mut found = Found::default();
        let bytes = self.constant(module, &bytes, &found)?;
        found.data.push((false, bytes.as_u32()));
        let object = CodeData {
            bytes: velt_vir::vir::position_words(text).to_vec(),
            align: 8,
            relocs: vec![(0, Target::Data(0))],
        };
        self.constant(module, &object, &found)
    }

    fn constant<M: Module>(
        &mut self,
        module: &mut M,
        d: &CodeData,
        found: &Found,
    ) -> Result<DataId, String> {
        let addresses: Result<Vec<_>, String> = (d.relocs.iter())
            .map(|(at, t)| Ok((*at, found.address(t)?)))
            .collect();
        let key = (d.align, d.bytes.clone(), addresses?);
        if let Some(&id) = self.constants.get(&key) {
            return Ok(id);
        }
        let error = |e: cranelift_module::ModuleError| e.to_string();
        let id = module.declare_anonymous_data(false, false).map_err(error)?;
        let mut desc = description(&d.bytes, d.align);
        for &(at, (function, target)) in &key.2 {
            if function {
                let f = module.declare_func_in_data(FuncId::from_u32(target), &mut desc);
                desc.write_function_addr(at, f);
            } else {
                let g = module.declare_data_in_data(DataId::from_u32(target), &mut desc);
                desc.write_data_addr(at, g, 0);
            }
        }
        module.define_data(id, &desc).map_err(error)?;
        self.constants.insert(key, id);
        Ok(id)
    }

    /// The program's one copy of `s`, defined now if it had none.
    fn shared<M: Module>(&mut self, module: &mut M, s: &SharedStatic) -> Result<DataId, String> {
        if let Some(&id) = s.id.and_then(|i| self.words.get(&i)) {
            return Ok(id);
        }
        let known = s
            .symbol
            .as_ref()
            .and_then(|n| module.declarations().get_name(n));
        match known {
            Some(FuncOrDataId::Data(id)) => return Ok(id),
            Some(FuncOrDataId::Func(_)) => return Err("a static under a function's symbol".into()),
            None => {}
        }
        let error = |e: cranelift_module::ModuleError| e.to_string();
        let writable = s.id.is_some() || s.c_global;
        let id = match &s.symbol {
            Some(symbol) => {
                let linkage = match s.import {
                    true => Linkage::Import,
                    false => Linkage::Hidden,
                };
                module.declare_data(symbol, linkage, writable, false)
            }
            None => module.declare_anonymous_data(writable, false),
        }
        .map_err(error)?;
        if !s.import {
            let desc = description(&s.bytes, s.align);
            module.define_data(id, &desc).map_err(error)?;
        }
        if let Some(word) = s.id {
            self.words.insert(word, id);
        }
        Ok(id)
    }
}

pub(crate) fn unwind(code: &Code) -> CodegenResult<Option<Unwind>> {
    Ok(match &code.unwind {
        None => None,
        Some(CodeUnwind::WindowsX64(record)) => Some(Unwind::WindowsX64(record.clone())),
        Some(CodeUnwind::Cranelift(bytes)) => {
            let info: UnwindInfo = postcard::from_bytes(bytes)
                .map_err(|e| format!("codegen: kept unwind information: {e}"))?;
            Some(Unwind::Cranelift(info))
        }
    })
}

/// Where one function's lists lead in this module.
#[derive(Default)]
struct Found {
    symbols: Vec<Address>,
    data: Vec<Address>,
    shared: Vec<Address>,
    tables: Vec<Address>,
    positions: Vec<Address>,
}

impl Found {
    fn address(&self, target: &Target) -> Result<Address, String> {
        let (list, n) = match target {
            Target::Symbol(n) => (&self.symbols, n),
            Target::Data(n) => (&self.data, n),
            Target::Shared(n) => (&self.shared, n),
            Target::Table(n) => (&self.tables, n),
            Target::Position(n) => (&self.positions, n),
            other => return Err(format!("{other:?} in a constant")),
        };
        let found = list.get(*n as usize).copied();
        found.ok_or_else(|| format!("{target:?} is not in its list"))
    }

    fn name(&self, target: &Target, own: FuncId) -> Result<ModuleRelocTarget, String> {
        Ok(match target {
            Target::Own(at) => ModuleRelocTarget::FunctionOffset(own, *at),
            Target::Lib(name) => {
                let call = name.parse();
                ModuleRelocTarget::LibCall(call.map_err(|()| format!("no function `{name}`"))?)
            }
            Target::Known(name) => {
                let symbol = name.parse();
                let symbol = symbol.map_err(|()| format!("no linker symbol `{name}`"))?;
                ModuleRelocTarget::KnownSymbol(symbol)
            }
            other => {
                let (function, id) = self.address(other)?;
                ModuleRelocTarget::user(u32::from(!function), id)
            }
        })
    }
}

/// What makes the program's constant `s` the same as a kept one.
fn contents(s: &vir::StaticData, decls: &Declarations) -> Option<Contents> {
    let mut addresses = Vec::with_capacity(s.relocs.len());
    for (at, c) in &s.relocs {
        let address = match c {
            Const::Func(f) => (true, decls.funcs.get(f.0 as usize)?.as_u32()),
            Const::Extern(e) => (true, (*decls.externs.get(e.0 as usize)?)?.as_u32()),
            Const::Static(s) => (false, decls.statics.get(s.0 as usize)?.as_u32()),
            _ => return None,
        };
        addresses.push((*at, address));
    }
    Some((s.align, s.bytes.clone(), addresses))
}

/// `bytes` as the module's data (module.rs `define_static`).
fn description(bytes: &[u8], align: u32) -> DataDescription {
    let mut desc = DataDescription::new();
    // Zero-sized data objects are awkward in some object formats; pad to one byte.
    let bytes = if bytes.is_empty() { &[0] } else { bytes };
    desc.define(bytes.into());
    desc.set_align(u64::from(align.max(1)));
    desc
}
