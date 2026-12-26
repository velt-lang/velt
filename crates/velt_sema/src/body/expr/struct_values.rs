//! The values of a struct literal's fields (`object`).

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::FieldInfo;
use crate::hir::{self, AdtKind, DefId, TyId};

impl FnCx<'_, '_> {
    /// The literal's values by field index, inferring type args from them.
    pub(super) fn struct_values(
        &mut self,
        d: DefId,
        sname: &str,
        fields: &[FieldInfo],
        (slots, hints): (&mut [Option<TyId>], &[Option<TyId>]),
        props: &[ast::ObjectProp],
    ) -> (Vec<Option<hir::Expr>>, Vec<u32>) {
        let ps = self.props(props);
        let mut values: Vec<Option<hir::Expr>> = fields.iter().map(|_| None).collect();
        let mut written: Vec<u32> = vec![];
        for (pname, value) in &ps {
            let Some(i) = fields.iter().position(|f| f.name == pname.name) else {
                if self.finished_result_value(fields, &pname.name, *value) {
                    continue;
                }
                if crate::collect::exports::def_member_maybe_dropped(self.cx, d, &pname.name) {
                    // The parser may have dropped its declaration (`Ctx::recovered`).
                    self.prop_value(pname, *value, None, true);
                    continue;
                }
                self.cx.error(
                    Diagnostic::error(
                        format!(
                            "no field `{}` on type `{sname}`",
                            self.cx.shown_name(&pname.name)
                        ),
                        pname.span,
                    )
                    .with_note(
                        "objects have a fixed shape; use a `Map<string, V>` for dynamic keys",
                    ),
                );
                self.prop_value(pname, *value, None, true);
                continue;
            };
            self.check_private(fields[i].private_to, &pname.name, pname.span);
            self.check_protected(
                self.cx.protected_field(d, &pname.name),
                None,
                &pname.name,
                pname.span,
            );
            self.cx
                .rec_ref(pname.span, crate::ide::record::Target::Field(d, i as u32));
            let known: Vec<Option<TyId>> = slots
                .iter()
                .enumerate()
                .map(|(k, s)| s.or(hints.get(k).copied().flatten()))
                .collect();
            let expected = self.cx.subst_known(fields[i].ty, &known);
            if fields[i].optional {
                let slot = crate::body::OptionalSlot::Field;
                match value {
                    Some(v) => self.optional_slot(v, slot),
                    None => self.optional_slots.push((pname.span, slot)),
                }
            }
            let kind = self.cx.adt(d).map_or(AdtKind::Struct, |a| a.kind);
            let watched = crate::anon::absent_is_null(&self.cx.ty, kind, &fields[i]);
            // Stored into the field's site (`throws::fn_flows`).
            let site = (self.cx.decl_site(fields[i].span, fields[i].declared)).or_else(|| {
                let object = self.cx.fn_sites.target?;
                self.cx.object_field_range(object, &pname.name)
            });
            let h = self.stored_into(site, |s| {
                s.field_value(pname, *value, Some(expected), watched)
            });
            self.cx.match_ty(fields[i].ty, h.ty, slots);
            values[i] = Some(h);
            written.push(i as u32);
        }
        (values, written)
    }

    /// `value: undefined` in a literal of a finished iterator result without a `value` (an object
    /// type with a field `done: true` and no `value`, as a program may declare one): TS's
    /// `IteratorReturnResult` carries it, so the property is left out (issue #930). Only the
    /// `undefined` literal is left out: it has no effect.
    fn finished_result_value(
        &mut self,
        fields: &[FieldInfo],
        name: &str,
        value: Option<&ast::Expr>,
    ) -> bool {
        let is_undefined =
            value.is_some_and(|v| crate::body::narrow::nothing_word(v) == Some("undefined"));
        name == "value"
            && is_undefined
            && fields.iter().any(|f| {
                f.name == "done" && self.cx.lit_value(f.ty) == Some(hir::LitValue::Bool(true))
            })
    }
}
