//! The static objects lowering makes while it goes (program.rs): bytes, strings, `undefined`'s box.

use super::Cx;
use crate::vir::{self, StaticData, StaticId};

/// Before a position's text in `Cx::str_objects`, apart from an ordinary string of that text.
pub(super) const POSITION: char = '\u{0}';

impl Cx<'_> {
    /// The immortal box of `undefined` as an `any` (an `Option<bool>` that holds nothing: its
    /// first two bytes, zero): `any_nothing_into` points every `undefined` at it, and the box's
    /// drop glue frees every box but this one (`dyn_drop_body`). It is a static of its own, never
    /// shared with other zero bytes, and its relocation (a pointer to itself, past the payload)
    /// gives it identity: std code served from the std cache refers to the program's box, not a
    /// copy of its own (veltc `std_cache::statics::has_identity`). Memoized under a key no
    /// content has (alignment 0).
    pub(super) fn undefined_box(&mut self) -> StaticId {
        let key = (b"undefined box".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 16],
            align: 8,
            relocs: vec![(8, vir::Const::Static(id))],
            mutable: None,
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// The read-only static `bytes`, whose address means nothing (`StaticData::address_free`):
    /// equal bytes are one static, and the program may have copies of it.
    pub(super) fn static_bytes(&mut self, bytes: Vec<u8>, align: u32) -> StaticId {
        let key = (bytes, align);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: key.0.clone(),
            align,
            address_free: true,
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// A read-only `VeltStr` object (not just its bytes) holding `s`, for pointers that must
    /// outlive any stack frame (e.g. the throw location kept by the runtime). Memoized.
    pub(super) fn static_str_object(&mut self, s: &str) -> StaticId {
        if let Some(&id) = self.str_objects.get(s) {
            return id;
        }
        let mut bytes = s.as_bytes().to_vec();
        if bytes.is_empty() {
            bytes.push(0);
        }
        let text = self.static_bytes(bytes, 1);
        let mut object = vec![0u8; 24];
        object[8..16].copy_from_slice(&super::strings::str_w1(s).to_le_bytes());
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: object,
            align: 8,
            relocs: vec![(0, vir::Const::Static(text))],
            mutable: None,
            ..Default::default()
        });
        self.str_objects.insert(s.to_string(), id);
        id
    }

    /// The string object of `s`, a text that says where in the source something is
    /// (`StaticData::position`), at `place`. Memoized apart from other strings of that text.
    pub(super) fn position_object(&mut self, s: &str, place: Option<vir::SrcLoc>) -> StaticId {
        let key = format!("{POSITION}{s}");
        if let Some(&id) = self.str_objects.get(&key) {
            return id;
        }
        let text = self.static_bytes(s.as_bytes().to_vec(), 1);
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vir::position_words(s).to_vec(),
            align: 8,
            relocs: vec![(0, vir::Const::Static(text))],
            address_free: true,
            position: true,
            place,
            ..Default::default()
        });
        self.str_objects.insert(key, id);
        id
    }
}
