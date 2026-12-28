//! Which functions were built with an answer about a field: whether the program's code writes it after
//! its object is made (replaceable.rs, ctor_writes.rs), or assigns it (index_order.rs). Fields are told
//! apart by name in object types, so a function of std's that comes with an edit (the first
//! `s.toUpperCase()`) and writes to an object of its own changes what is known of that name. Most of the
//! program never asked about it: a reload of `velt dev` lowers again the functions that did, and whose
//! answer is another now (kept_answers.rs).

use velt_sema::hir::TyId;

use super::kept::About;
use super::replaceable::FieldWrites;
use super::Cx;

/// Which question about the writes to a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::lower) enum Written {
    /// `Cx::field_written`.
    Any,
    /// `Cx::field_assigned`: no move out of it.
    Assigned,
    /// `Cx::loose_may_write`.
    Loose,
    /// `Cx::written_late`.
    Late,
    /// `Cx::initialized_late`.
    Init,
}

impl Cx<'_> {
    /// Whether the program's code writes field `index` of a value of type `base`, as `how` asks: for
    /// the function being built, which is built again when that changes.
    pub(super) fn ask_field(&mut self, how: Written, base: TyId, index: u32) -> bool {
        self.note_reader(About::Field(how, base, index));
        self.find_field(how, base, index)
    }

    /// [`Self::ask_field`] for nobody that keeps the answer.
    pub(super) fn find_field(&mut self, how: Written, base: TyId, index: u32) -> bool {
        match how {
            Written::Any => self.written_in(base, index, true, |w| &w.all),
            Written::Assigned => self.written_in(base, index, false, |w| &w.all),
            Written::Loose => self.written_in(base, index, true, |w| &w.loose),
            Written::Late => self.find_written_late(base, index),
            Written::Init => self.find_initialized_late(base, index),
        }
    }

    /// The answers about fields that functions were built with and that are others now, where `was`
    /// is what was known of the writes to fields before.
    pub(super) fn other_fields(&mut self, was: FieldWrites) -> Vec<About> {
        if std::env::var_os("VELT_TMP_FIELDS").is_some() {
            if let Some(now) = &self.field_writes {
                eprintln!("FIELDS {}", now.difference(&was));
            }
        }
        let asked: Vec<(Written, TyId, u32)> = (self.readers.keys())
            .filter_map(|a| match *a {
                About::Field(how, t, i) => Some((how, t, i)),
                _ => None,
            })
            .collect();
        let all = |cx: &mut Self| -> Vec<bool> {
            let each = asked.iter().map(|&(how, t, i)| cx.find_field(how, t, i));
            each.collect()
        };
        let now = all(self);
        let new = self.field_writes.replace(std::rc::Rc::new(was));
        let before = all(self);
        self.field_writes = new;
        let differ = asked.iter().zip(before.into_iter().zip(now));
        differ
            .filter(|(_, (before, now))| before != now)
            .map(|(&(how, t, i), _)| About::Field(how, t, i))
            .collect()
    }

    /// Field `index` of type `t`, for a message.
    pub(super) fn field_shown(&self, t: TyId, index: u32) -> String {
        let of = self.type_name(t);
        let name = match self.raw_kind(t) {
            velt_sema::hir::TyKind::Adt(d, _) => self.field_root(*d, index).map(|f| f.1),
            _ => None,
        };
        format!("`{}` of `{of}`", name.unwrap_or("an element"))
    }
}
