//! DWARF written by hand: bytes with holes ([`Placed`]) for what only the object knows, and the
//! abbreviations of every kind of entry a unit has.

use cranelift_codegen::gimli;

use super::dwarf_str;
use crate::kept::{Hole, Placed};

/// The kinds of entries, by the number of their abbreviation ([`abbreviations`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Unit = 1,
    Function,
    /// One without a known line.
    FunctionNowhere,
    Block,
    Param,
    Variable,
    Typedef,
    /// A pointer to anything.
    Pointer,
    PointerTo,
    Struct,
    Member,
    /// A member without a name.
    Holder,
    Union,
    Enumeration,
    Enumerator,
    Base,
}

/// The abbreviation table: what each [`Kind`] is and the order its attributes are written in.
pub(super) fn abbreviations() -> Vec<u8> {
    use gimli::*;
    let function = [
        (DW_AT_name, DW_FORM_string),
        (DW_AT_linkage_name, DW_FORM_string),
        (DW_AT_external, DW_FORM_flag),
        (DW_AT_low_pc, DW_FORM_addr),
        (DW_AT_high_pc, DW_FORM_udata),
        (DW_AT_frame_base, DW_FORM_exprloc),
        (DW_AT_decl_file, DW_FORM_udata),
        (DW_AT_decl_line, DW_FORM_udata),
    ];
    let unit = [
        (DW_AT_producer, DW_FORM_string),
        (DW_AT_language, DW_FORM_data2),
        (DW_AT_name, DW_FORM_string),
        (DW_AT_comp_dir, DW_FORM_string),
        (DW_AT_low_pc, DW_FORM_addr),
        (DW_AT_ranges, DW_FORM_sec_offset),
        (DW_AT_stmt_list, DW_FORM_sec_offset),
    ];
    let variable = [
        (DW_AT_name, DW_FORM_string),
        (DW_AT_type, DW_FORM_ref4),
        (DW_AT_location, DW_FORM_exprloc),
        (DW_AT_decl_file, DW_FORM_udata),
        (DW_AT_decl_line, DW_FORM_udata),
    ];
    let (name, size) = (
        (DW_AT_name, DW_FORM_string),
        (DW_AT_byte_size, DW_FORM_udata),
    );
    let ty = (DW_AT_type, DW_FORM_ref4);
    let at = (DW_AT_data_member_location, DW_FORM_udata);
    type Attributes<'a> = &'a [(DwAt, DwForm)];
    let all: [(Kind, DwTag, bool, Attributes); 16] = [
        (Kind::Unit, DW_TAG_compile_unit, true, &unit),
        (Kind::Function, DW_TAG_subprogram, true, &function),
        (
            Kind::FunctionNowhere,
            DW_TAG_subprogram,
            true,
            &function[..6],
        ),
        (
            Kind::Block,
            DW_TAG_lexical_block,
            true,
            &[(DW_AT_ranges, DW_FORM_sec_offset)],
        ),
        (Kind::Param, DW_TAG_formal_parameter, false, &variable),
        (Kind::Variable, DW_TAG_variable, false, &variable),
        (Kind::Typedef, DW_TAG_typedef, false, &[name, ty]),
        (Kind::Pointer, DW_TAG_pointer_type, false, &[size]),
        (Kind::PointerTo, DW_TAG_pointer_type, false, &[size, ty]),
        (Kind::Struct, DW_TAG_structure_type, true, &[name, size]),
        (Kind::Member, DW_TAG_member, false, &[name, ty, at]),
        (Kind::Holder, DW_TAG_member, false, &[ty, at]),
        (Kind::Union, DW_TAG_union_type, true, &[size]),
        (
            Kind::Enumeration,
            DW_TAG_enumeration_type,
            true,
            &[name, size, ty],
        ),
        (
            Kind::Enumerator,
            DW_TAG_enumerator,
            false,
            &[name, (DW_AT_const_value, DW_FORM_sdata)],
        ),
        (
            Kind::Base,
            DW_TAG_base_type,
            false,
            &[name, (DW_AT_encoding, DW_FORM_data1), size],
        ),
    ];
    let mut b = Bytes::default();
    for (kind, tag, children, attributes) in all {
        b.kind(kind);
        b.uleb(tag.0.into());
        b.byte(u8::from(children));
        for (name, form) in attributes {
            b.uleb(name.0.into());
            b.uleb(form.0.into());
        }
        b.raw(&[0, 0]);
    }
    b.byte(0);
    b.0.bytes
}

/// A file number takes this many bytes, whatever it is, so that it can be written in place.
pub(super) const FILE_BYTES: usize = 3;

/// A line number, and a step between two, take this many.
pub(super) const LINE_BYTES: usize = 4;
pub(super) const STEP_BYTES: usize = 4;

/// The bytes that `hole` takes.
pub(super) fn width(hole: &Hole) -> usize {
    match hole {
        Hole::Address(_) => 8,
        Hole::File(_) => FILE_BYTES,
        Hole::Own(_) | Hole::Type(_) | Hole::Ranges(_) => 4,
        Hole::Line(_) => LINE_BYTES,
        Hole::Down(_) | Hole::Up(_) => STEP_BYTES,
    }
}

/// Write `v` as LEB128 over all of `to`, whatever its size.
pub(super) fn fill_leb(to: &mut [u8], v: i64) {
    let last = to.len() - 1;
    for (i, byte) in to.iter_mut().enumerate() {
        let more = if i < last { 0x80 } else { 0 };
        *byte = (v >> (7 * i)) as u8 & 0x7f | more;
    }
}

/// Bytes in the making. An entry with children ends with [`Bytes::end`].
#[derive(Default)]
pub(super) struct Bytes(pub Placed);

impl Bytes {
    pub fn len(&self) -> u32 {
        self.0.bytes.len() as u32
    }

    pub fn byte(&mut self, b: u8) {
        self.0.bytes.push(b);
    }

    pub fn raw(&mut self, bytes: &[u8]) {
        self.0.bytes.extend(bytes);
    }

    /// Start an entry; its attributes follow in the order of [`abbreviations`].
    pub fn kind(&mut self, kind: Kind) {
        self.byte(kind as u8);
    }

    /// The end of an entry's children.
    pub fn end(&mut self) {
        self.byte(0);
    }

    pub fn op(&mut self, op: gimli::DwLns) {
        self.byte(op.0);
    }

    pub fn string(&mut self, s: &str) {
        self.raw(dwarf_str(s).as_bytes());
        self.byte(0);
    }

    pub fn uleb(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.byte(v as u8 | 0x80);
            v >>= 7;
        }
        self.byte(v as u8);
    }

    pub fn sleb(&mut self, mut v: i64) {
        loop {
            let byte = v as u8 & 0x7f;
            v >>= 7;
            let done = (v == 0 && byte & 0x40 == 0) || (v == -1 && byte & 0x40 != 0);
            self.byte(if done { byte } else { byte | 0x80 });
            if done {
                return;
            }
        }
    }

    /// Room for what `hole` says.
    pub fn hole(&mut self, hole: Hole) {
        let at = self.len();
        let width = width(&hole);
        self.0.holes.push((at, hole));
        self.0.bytes.resize(at as usize + width, 0);
    }
}
