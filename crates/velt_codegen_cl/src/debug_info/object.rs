//! DWARF sections in ELF, Mach-O and COFF objects.
//!
//! Code addresses are relocations against the function symbols. Offsets into other DWARF
//! sections (abbreviations, lines, strings, ranges) are relocations against those sections on
//! ELF and COFF, whose linkers concatenate them with other objects' debug info (on COFF they
//! are section-relative, `SECREL`); Mach-O leaves DWARF in the objects (debuggers find it
//! through the executable's debug map), so there they are plain.
//!
//! On COFF the sections keep their `.debug_*` names, longer than COFF's 8 bytes, through the
//! string table (as MinGW's objects do); the bundled `lld-link /DEBUG` keeps them in the
//! executable, where LLDB reads them, beside the PDB. MSVC's `link.exe` would cut their names to
//! 8 bytes, so a build it links gets none (the driver drops the line information,
//! `BuildOptions::has_line_info`).
//!
//! On Mach-O, debuggers read code addresses as they stand in the object (LLDB maps them to the
//! executable through the debug map without applying relocations), so the value in place must
//! be the function's address in the object: its `__text` section's address plus its offset. The
//! relocation (against the section, as clang emits for local code) keeps it valid for
//! `dsymutil`.

use cranelift_codegen::gimli::write::{Address, EndianVec, Sections, Writer};
use cranelift_codegen::gimli::{self, RunTimeEndian, SectionId};
use cranelift_object::object::write::SymbolSection;
use cranelift_object::object::write::{Relocation, StandardSegment, SymbolId};
use cranelift_object::object::{
    BinaryFormat, RelocationEncoding, RelocationFlags, RelocationKind, SectionKind,
};
use cranelift_object::ObjectProduct;
use object::{Object, ObjectSection};

use super::kept::KeptUnit;
use super::{build_unit, FunctionLines};
use crate::CodegenResult;
use velt_vir::vir;

/// Append the debug sections describing `functions` of `program`, and `kept`'s unit. Each form of
/// the information (the functions' tables, gimli's entries, the sections' bytes and references) is
/// freed once the next is made from it: each is as large as the program's code.
pub(crate) fn add_debug_info(
    product: &mut ObjectProduct,
    program: &vir::Program,
    functions: Vec<FunctionLines>,
    kept: KeptUnit,
) -> CodegenResult<()> {
    let format = product.object.format();
    let supported = matches!(
        format,
        BinaryFormat::Elf | BinaryFormat::MachO | BinaryFormat::Coff
    );
    if (functions.is_empty() && kept.functions.is_empty()) || !supported {
        return Ok(());
    }
    let symbols: Vec<SymbolId> = (functions.iter().map(|f| f.id))
        .chain(kept.functions.iter().map(|&(id, _)| id))
        .map(|id| product.function_symbol(id))
        .collect();
    let frame = super::frame_register(product.object.architecture());
    // Every supported target (x86_64, aarch64) is little-endian.
    let mut sections = Sections::new(RelocWriter::new(RunTimeEndian::Little));
    let failed = |e| format!("codegen: writing debug info: {e}");
    let own = functions.len();
    if own > 0 {
        let mut dwarf = build_unit(
            program,
            &functions,
            |i| Address::Symbol {
                symbol: i,
                addend: 0,
            },
            frame,
        );
        drop(functions);
        dwarf.write(&mut sections).map_err(failed)?;
    }
    kept.write(&mut sections, own).map_err(failed)?;
    drop(kept);

    // Mach-O: the addresses the code sections get in the object.
    let addresses = match format {
        BinaryFormat::MachO => Some(section_addresses(&product.object)?),
        _ => None,
    };
    let obj = &mut product.object;
    // Every non-empty section first, so offsets can refer to any of them.
    let mut ids = vec![];
    let mut contents = vec![];
    sections
        .for_each_mut(|id, w| -> Result<(), String> {
            if !w.data.slice().is_empty() {
                let section = obj.add_section(
                    obj.segment_name(StandardSegment::Debug).to_vec(),
                    section_name(id, format).into_bytes(),
                    SectionKind::Debug,
                );
                ids.push((id, section));
                contents.push((section, w.data.take(), std::mem::take(&mut w.relocs)));
            }
            Ok(())
        })
        .map_err(|e| format!("codegen: debug info: {e}"))?;
    let section_of = |id: SectionId| ids.iter().find(|(s, _)| *s == id).map(|(_, o)| *o);
    for (section, data, relocs) in contents {
        obj.set_section_data(section, data, 1);
        for reloc in relocs {
            let (symbol, addend, size) = match reloc.target {
                Target::Symbol(i) => match &addresses {
                    Some(addresses) => {
                        let sym = obj.symbol(symbols[i]);
                        let SymbolSection::Section(section) = sym.section else {
                            return Err("ICE: debug info for a function without code".into());
                        };
                        let name = obj.section(section).name().unwrap_or_default();
                        let base = addresses
                            .iter()
                            .find(|(n, _)| n == name)
                            .map_or(0, |(_, a)| *a);
                        let address = (base + sym.value) as i64 + reloc.addend;
                        (obj.section_symbol(section), address, reloc.size)
                    }
                    None => (symbols[i], reloc.addend, reloc.size),
                },
                Target::Section(_) if format == BinaryFormat::MachO => continue,
                Target::Section(target) => {
                    let target =
                        section_of(target).ok_or("ICE: debug info refers to an empty section")?;
                    (obj.section_symbol(target), reloc.addend, reloc.size)
                }
            };
            // COFF: an offset into another debug section is relative to that section (`SECREL`),
            // not an address.
            let kind = match reloc.target {
                Target::Section(_) if format == BinaryFormat::Coff => RelocationKind::SectionOffset,
                _ => RelocationKind::Absolute,
            };
            let relocation = Relocation {
                offset: reloc.offset,
                symbol,
                addend,
                flags: RelocationFlags::Generic {
                    kind,
                    encoding: RelocationEncoding::Generic,
                    size: size * 8,
                },
            };
            obj.add_relocation(section, relocation)
                .map_err(|e| format!("codegen: debug info relocation: {e}"))?;
        }
    }
    Ok(())
}

/// The address of each section in the Mach-O object as it will be written: `__text` comes after
/// any section created before it (constants). The debug sections are added after all of these,
/// so the addresses do not change.
fn section_addresses(
    obj: &cranelift_object::object::write::Object,
) -> CodegenResult<Vec<(String, u64)>> {
    let bytes = obj
        .write()
        .map_err(|e| format!("codegen: debug info: {e}"))?;
    let file = object::File::parse(&*bytes).map_err(|e| format!("codegen: debug info: {e}"))?;
    Ok(file
        .sections()
        .map(|s| (s.name().unwrap_or_default().to_string(), s.address()))
        .collect())
}

/// `.debug_info` on ELF, `__debug_info` (in the `__DWARF` segment) on Mach-O.
fn section_name(id: SectionId, format: BinaryFormat) -> String {
    let name = id.name();
    match format {
        BinaryFormat::MachO => format!("__{}", name.trim_start_matches('.')),
        _ => name.to_string(),
    }
}

#[derive(Clone, Copy)]
enum Target {
    /// Index into the caller's function symbols.
    Symbol(usize),
    /// The start of another DWARF section.
    Section(SectionId),
}

#[derive(Clone)]
struct PendingReloc {
    offset: u64,
    target: Target,
    addend: i64,
    size: u8,
}

/// gimli writer that leaves zeros (plus the addend, for section offsets on Mach-O) where an
/// address or section offset goes, and records a relocation for each.
#[derive(Clone)]
pub(super) struct RelocWriter {
    data: EndianVec<RunTimeEndian>,
    relocs: Vec<PendingReloc>,
}

impl RelocWriter {
    fn new(endian: RunTimeEndian) -> Self {
        RelocWriter {
            data: EndianVec::new(endian),
            relocs: vec![],
        }
    }

    /// Write `bytes`, with an address of 8 bytes at each of `places` in them.
    pub(super) fn write_placed(
        &mut self,
        bytes: &[u8],
        places: impl Iterator<Item = (usize, Address)>,
    ) -> gimli::write::Result<()> {
        let start = self.data.len();
        self.data.write(bytes)?;
        for (at, address) in places {
            let Address::Symbol { symbol, addend } = address else {
                continue;
            };
            self.relocs.push(PendingReloc {
                offset: (start + at) as u64,
                target: Target::Symbol(symbol),
                addend,
                size: 8,
            });
        }
        Ok(())
    }
}

impl Writer for RelocWriter {
    type Endian = RunTimeEndian;

    fn endian(&self) -> Self::Endian {
        self.data.endian()
    }

    fn len(&self) -> usize {
        self.data.len()
    }

    fn write(&mut self, bytes: &[u8]) -> gimli::write::Result<()> {
        self.data.write(bytes)
    }

    fn write_at(&mut self, offset: usize, bytes: &[u8]) -> gimli::write::Result<()> {
        self.data.write_at(offset, bytes)
    }

    fn write_address(&mut self, address: Address, size: u8) -> gimli::write::Result<()> {
        match address {
            Address::Constant(value) => self.write_udata(value, size),
            Address::Symbol { symbol, addend } => {
                self.relocs.push(PendingReloc {
                    offset: self.data.len() as u64,
                    target: Target::Symbol(symbol),
                    addend,
                    size,
                });
                self.write_udata(0, size)
            }
        }
    }

    fn write_offset(
        &mut self,
        val: usize,
        section: SectionId,
        size: u8,
    ) -> gimli::write::Result<()> {
        // The value stays in place: Mach-O uses it as is, and ELF relocations (RELA) carry the
        // same value as their addend.
        self.relocs.push(PendingReloc {
            offset: self.data.len() as u64,
            target: Target::Section(section),
            addend: val as i64,
            size,
        });
        self.write_udata(val as u64, size)
    }

    fn write_offset_at(
        &mut self,
        offset: usize,
        val: usize,
        section: SectionId,
        size: u8,
    ) -> gimli::write::Result<()> {
        self.relocs.push(PendingReloc {
            offset: offset as u64,
            target: Target::Section(section),
            addend: val as i64,
            size,
        });
        self.write_udata_at(offset, val as u64, size)
    }
}
