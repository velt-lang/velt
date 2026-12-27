//! A compiled function as it is stored under the key of its lowered code ([`Stored`]): what it
//! refers to is by number in the function's [`Refs`], which the build that takes it makes of its
//! own program's lowered code. So nothing is looked up by name, and a static whose address counts
//! is the program's own.

use cranelift_codegen::isa::unwind::UnwindInfo;
use cranelift_module::{ModuleReloc, ModuleRelocTarget};
use velt_vir::notes::FnNotes;
use velt_vir::tls::TlsCall;
use velt_vir::vir::{self, Const, FuncId, Program};

use super::refs::Named;
use super::{CodeLines, CodeUnwind, Refs};
use crate::compile::{Compiled, Machine};
use crate::eh::Site;
use crate::function::{LibFunction, Target};
use crate::ids::{Data, Func};
use crate::unwind::Unwind;

/// What a relocation of [`Stored`] points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum To {
    /// This offset in the function itself.
    Own(u32),
    /// This of its [`Refs`].
    Ref(u32),
    /// The storage of the `ThreadLocal` that this of its [`Refs`], an extern, is a call of.
    Storage(u32),
    /// `LibFunction`, by number.
    CLibrary(u32),
    /// A function of Cranelift's own (`LibCall`), by its name there.
    Lib(String),
    /// A symbol the linker knows (`KnownSymbol`), by its name in Cranelift.
    Known(String),
    /// `_Unwind_Resume`.
    Resume,
    /// What raises a Velt panic again on Windows x64.
    Raise,
    /// The slot of Windows' cleanup pads.
    Slot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StoredReloc {
    pub at: u32,
    pub kind: u8,
    pub addend: i64,
    pub to: To,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StoredSite {
    pub ret_addr: u32,
    pub pad: u32,
    pub catch: bool,
}

/// A place in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    /// The path of its file; `None`: the one the function starts in ([`Refs::start`]).
    pub file: Option<String>,
    /// In that file, how far below its start.
    pub line: i32,
    pub col: u32,
}

/// What a function refers to once it is compiled (`FnNotes`), by number and sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Uses {
    pub calls: Vec<u32>,
    pub addresses: Vec<u32>,
    pub extern_calls: Vec<u32>,
    pub extern_addresses: Vec<u32>,
    pub statics: Vec<u32>,
    pub returns: bool,
}

/// A compiled function that names nothing of its program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub(super) bytes: Vec<u8>,
    pub(super) align: u32,
    pub(super) relocs: Vec<StoredReloc>,
    pub(super) sites: Vec<StoredSite>,
    pub(super) seh_rets: Vec<u32>,
    /// With the size it is for.
    pub(super) unwind: Option<(u32, CodeUnwind)>,
    pub(super) lines: Option<CodeLines>,
    pub(super) start: Option<Place>,
    pub(super) contained: bool,
    pub(super) uses: Uses,
}

impl Stored {
    /// `made`, a function of `program` that refers to `refs`. `Err`: why it can't be stored.
    pub(crate) fn of(
        program: &Program,
        refs: &Refs,
        made: &Compiled,
        notes: &FnNotes,
    ) -> Result<Stored, String> {
        // A part added to a compiled function has to be stored too.
        let Compiled {
            code,
            sites,
            seh_rets,
            hit: _,
            unwind,
            lines,
            start,
            contained,
        } = made;
        if !lines.iter().flat_map(|l| &l.types).all(|t| t.lasts()) {
            return Err("a variable's type is this program's alone".into());
        }
        let numbers = refs.numbers();
        let number = |n: Named| {
            let found = numbers.get(&n).copied();
            found.ok_or("it refers to something its lowered code doesn't")
        };
        let to = |name: &ModuleRelocTarget| -> Result<To, String> {
            Ok(match name {
                ModuleRelocTarget::FunctionOffset(_, at) => To::Own(*at),
                ModuleRelocTarget::LibCall(call) => To::Lib(format!("{call:?}")),
                ModuleRelocTarget::KnownSymbol(symbol) => To::Known(format!("{symbol:?}")),
                ModuleRelocTarget::User { namespace, index } => match (*namespace, *index) {
                    (0, id) => match Func::of(cranelift_module::FuncId::from_u32(id)) {
                        Some(Func::Vir(n)) => To::Ref(number(Named::Func(n))?),
                        Some(Func::Extern(n)) => To::Ref(number(Named::Extern(n))?),
                        Some(Func::Lib(lib)) => To::CLibrary(lib as u32),
                        Some(Func::Resume) => To::Resume,
                        Some(Func::Raise) => To::Raise,
                        None => return Err(format!("no function has the id {id}")),
                    },
                    (_, id) => match Data::of(cranelift_module::DataId::from_u32(id)) {
                        Some(Data::Static(n)) => To::Ref(number(Named::Static(n))?),
                        Some(Data::Tls(n)) => {
                            To::Storage(storage(program, refs, vir::ExternId(n))?)
                        }
                        Some(Data::Slot) => To::Slot,
                        None => return Err(format!("no data has the id {id}")),
                    },
                },
            })
        };
        let relocs = code.relocs.iter().map(|r| {
            Ok(StoredReloc {
                at: r.offset,
                kind: super::reloc_kind::number(r.kind)
                    .ok_or_else(|| format!("a relocation of kind {:?}", r.kind))?,
                addend: r.addend,
                to: to(&r.name)?,
            })
        });
        let unwind = unwind
            .as_ref()
            .map(|(_, size, u)| super::out::encode_unwind(u).map(|u| (*size, u)));
        let begins = refs.start().filter(|at| at.file == start.file);
        let start = match (program.files.get(start.file as usize), begins) {
            (_, Some(at)) => Some((None, at.line)),
            (Some(file), None) => Some((Some(file.clone()), 0)),
            (None, None) => None,
        }
        .map(|(file, from)| Place {
            file,
            line: start.line.wrapping_sub(from) as i32,
            col: start.col,
        });
        Ok(Stored {
            bytes: code.bytes.clone(),
            align: code.align,
            relocs: relocs.collect::<Result<_, String>>()?,
            sites: (sites.iter())
                .map(|s| StoredSite {
                    ret_addr: s.ret_addr,
                    pad: s.pad,
                    catch: s.catch,
                })
                .collect(),
            seh_rets: seh_rets.clone(),
            unwind: unwind.transpose()?,
            lines: lines.clone().map(|mut l| {
                // The file the function starts in goes without its name, as `start` does.
                let own = own_file(program, refs);
                let named = l.files.iter_mut().filter(|f| Some(f.as_str()) == own);
                named.for_each(String::clear);
                l
            }),
            start,
            contained: *contained,
            uses: uses(notes, &number)?,
        })
    }

    /// It as function `id` of `program`, which refers to `refs`, and its notes. `file`: the number
    /// of a path among the program's. `None`: it doesn't fit, and the function is to be compiled.
    pub(crate) fn into_compiled(
        self,
        id: FuncId,
        program: &Program,
        refs: &Refs,
        target: &Target,
        file: &dyn Fn(&str) -> Option<u32>,
    ) -> Option<(Compiled, FnNotes)> {
        let own = Func::Vir(id.0).id();
        let at = |n: u32| refs.list().get(n as usize);
        let func = |f: Func| ModuleRelocTarget::user(0, f.id().as_u32());
        let data = |d: Data| ModuleRelocTarget::user(1, d.id().as_u32());
        let name = |to: &To| {
            Some(match to {
                To::Own(at) => ModuleRelocTarget::FunctionOffset(own, *at),
                To::Ref(n) => match at(*n)? {
                    Const::Func(f) => func(Func::Vir(f.0)),
                    Const::Extern(e) => func(Func::Extern(e.0)),
                    Const::Static(s) => data(Data::Static(s.0)),
                    _ => return None,
                },
                To::Storage(n) => match at(*n)? {
                    Const::Extern(e) => {
                        let call = TlsCall::of_symbol(&program.ext(*e).symbol)?;
                        data(target.tls(call.id())?)
                    }
                    _ => return None,
                },
                To::CLibrary(n) => func(Func::Lib(LibFunction::of_number(*n)?)),
                To::Lib(name) => ModuleRelocTarget::LibCall(name.parse().ok()?),
                To::Known(name) => ModuleRelocTarget::KnownSymbol(name.parse().ok()?),
                To::Resume => func(Func::Resume),
                To::Raise => func(Func::Raise),
                To::Slot => data(Data::Slot),
            })
        };
        let relocs = self.relocs.iter().map(|r| {
            Some(ModuleReloc {
                offset: r.at,
                kind: super::reloc_kind::kind(r.kind)?,
                name: name(&r.to)?,
                addend: r.addend,
            })
        });
        let relocs = relocs.collect::<Option<Vec<_>>>()?;
        let unwind = match self.unwind {
            None => None,
            Some((size, CodeUnwind::WindowsX64(record))) => {
                Some((own, size, Unwind::WindowsX64(record)))
            }
            Some((size, CodeUnwind::Cranelift(bytes))) => {
                let info: UnwindInfo = postcard::from_bytes(&bytes).ok()?;
                Some((own, size, Unwind::Cranelift(info)))
            }
        };
        let start = match &self.start {
            Some(p) => {
                let (file, from) = match &p.file {
                    Some(path) => (file(path)?, 0),
                    None => refs.start().map(|at| (at.file, at.line))?,
                };
                vir::SrcLoc {
                    file,
                    line: from.wrapping_add(p.line as u32),
                    col: p.col,
                }
            }
            None => crate::compile::NOWHERE,
        };
        let mut lines = self.lines;
        for file in lines.iter_mut().flat_map(|l| &mut l.files) {
            if file.is_empty() {
                *file = own_file(program, refs)?.to_string();
            }
        }
        let notes = self.uses.notes(refs)?;
        let sites = self.sites.iter().map(|s| Site {
            ret_addr: s.ret_addr,
            pad: s.pad,
            catch: s.catch,
        });
        let compiled = Compiled {
            sites: sites.collect(),
            code: Machine {
                bytes: self.bytes,
                align: self.align,
                relocs,
            },
            seh_rets: self.seh_rets,
            hit: true,
            unwind,
            lines,
            start,
            contained: self.contained,
        };
        Some((compiled, notes))
    }
}

/// The path of the file the function starts in, which the same package has elsewhere on another
/// machine or in another project.
fn own_file<'a>(program: &'a Program, refs: &Refs) -> Option<&'a str> {
    let start = refs.start()?;
    program.files.get(start.file as usize).map(String::as_str)
}

/// The first of `refs` that is a call of the `ThreadLocal` extern `of` is one of.
fn storage(program: &Program, refs: &Refs, of: vir::ExternId) -> Result<u32, String> {
    let key = |e: vir::ExternId| TlsCall::of_symbol(&program.ext(e).symbol).map(|c| c.id());
    let wanted = key(of).ok_or("storage of no thread-local")?;
    let is = |c: &Const| matches!(c, Const::Extern(e) if key(*e) == Some(wanted));
    let found = refs.list().iter().position(is);
    Ok(found.ok_or("it uses a thread-local its lowered code doesn't")? as u32)
}

fn uses(
    notes: &FnNotes,
    number: &dyn Fn(Named) -> Result<u32, &'static str>,
) -> Result<Uses, &'static str> {
    let FnNotes {
        calls,
        addresses,
        extern_calls,
        extern_addresses,
        statics,
        returns,
    } = notes;
    let list = |of: &mut dyn Iterator<Item = Named>| {
        let mut list = of.map(number).collect::<Result<Vec<u32>, _>>()?;
        list.sort_unstable();
        Ok::<_, &'static str>(list)
    };
    Ok(Uses {
        calls: list(&mut calls.iter().map(|f| Named::Func(f.0)))?,
        addresses: list(&mut addresses.iter().map(|f| Named::Func(f.0)))?,
        extern_calls: list(&mut extern_calls.iter().map(|e| Named::Extern(e.0)))?,
        extern_addresses: list(&mut extern_addresses.iter().map(|e| Named::Extern(e.0)))?,
        statics: list(&mut statics.iter().map(|s| Named::Static(s.0)))?,
        returns: *returns,
    })
}

impl Uses {
    fn notes(&self, refs: &Refs) -> Option<FnNotes> {
        fn list<T: Ord>(
            of: &[u32],
            refs: &Refs,
            is: impl Fn(&Const) -> Option<T>,
        ) -> Option<Vec<T>> {
            let found = of.iter().map(|&n| is(refs.list().get(n as usize)?));
            let mut found = found.collect::<Option<Vec<T>>>()?;
            found.sort_unstable();
            Some(found)
        }
        let func = |c: &Const| match c {
            Const::Func(f) => Some(*f),
            _ => None,
        };
        let extern_ = |c: &Const| match c {
            Const::Extern(e) => Some(*e),
            _ => None,
        };
        let static_ = |c: &Const| match c {
            Const::Static(s) => Some(*s),
            _ => None,
        };
        Some(FnNotes {
            calls: list(&self.calls, refs, func)?,
            addresses: list(&self.addresses, refs, func)?,
            extern_calls: list(&self.extern_calls, refs, extern_)?,
            extern_addresses: list(&self.extern_addresses, refs, extern_)?,
            statics: list(&self.statics, refs, static_)?,
            returns: self.returns,
        })
    }
}
