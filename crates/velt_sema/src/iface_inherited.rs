//! The members interface `I` has from those it extends, before they are in it: collection flattens
//! inherited members into each interface (`collect::iface_extends`), but a type a signature writes
//! (`function f(x: Partial<I>, k: keyof I)`) is made before that. The interfaces `I` extends are
//! walked instead, so the type is the one made after (#6624).

use velt_common::Span;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::defs::Bound;
use crate::generic_fns::CALL;
use crate::hir::{DefId, LitValue, TyId, TyKind};

/// How many interfaces deep `extends` is followed (a cycle is reported by collection).
const MAX_DEPTH: u32 = 32;

impl Ctx<'_> {
    /// The interfaces `d` (at type arguments `args`) extends, each with its own type arguments:
    /// a parent, then what it extends, in the order flattening appends their members.
    pub(crate) fn extended_ifaces(&mut self, d: DefId, args: &[TyId]) -> Vec<Bound> {
        let mut out = vec![];
        self.extended_into(d, args, 0, &mut out);
        out
    }

    fn extended_into(&mut self, d: DefId, args: &[TyId], depth: u32, out: &mut Vec<Bound>) {
        if depth > MAX_DEPTH {
            return;
        }
        // A parent's arguments are written in `d`'s parameters (and its `Self`, which no member's
        // type mentions).
        let mut own = args.to_vec();
        own.push(self.ty.error);
        for p in self.iface_ancestors(&Bound {
            iface: d,
            args: own,
        }) {
            if !(out.iter()).any(|o| o.iface == p.iface && o.args == p.args) {
                out.push(p.clone());
                self.extended_into(p.iface, &p.args, depth + 1, out);
            }
        }
    }

    /// The fields and accessors interface `d` (at `args`) inherits, once each, the nearest's.
    pub(crate) fn inherited_iface_members(&mut self, d: DefId, args: &[TyId]) -> Vec<ShapeField> {
        let mut out: Vec<ShapeField> = vec![];
        for p in self.extended_ifaces(d, args) {
            let t = self.ty.intern(TyKind::Dyn(p.iface, p.args));
            for f in self.indexed_iface_members(t).unwrap_or_default() {
                if !out.iter().any(|g| g.name == f.name) {
                    out.push(f);
                }
            }
        }
        out
    }

    /// `keyof` an interface with methods, `d`: the names of its fields, methods and accessors,
    /// inherited ones too, as TypeScript has it.
    pub(crate) fn iface_keys(&mut self, d: DefId, args: &[TyId], span: Span) -> TyId {
        let mut all = vec![d];
        all.extend(self.extended_ifaces(d, args).into_iter().map(|p| p.iface));
        let mut names: Vec<String> = vec![];
        for i in all {
            let Some(info) = self.iface(i) else {
                continue;
            };
            names.extend(info.fields.iter().map(|f| f.name.clone()));
            names.extend(info.methods.iter().map(|m| m.name.clone()));
            // The declared ones too: another module's may not be collected yet.
            let decl = info.decl.get().into_iter();
            names.extend(decl.flat_map(|x| x.methods.iter().map(|m| m.sig.name.name.clone())));
        }
        names.retain(|n| n != CALL);
        for n in &mut names {
            // A setter, and one signature of an overloaded method.
            if let Some(member) = n.strip_prefix("set ") {
                *n = member.to_string();
            }
            if let Some(method) = crate::overloads::sig_of(n) {
                *n = method.to_string();
            }
        }
        self.member_keys(names, span)
    }

    /// The literal union of member names `names` (once each, hidden ones left out): a class's or
    /// an interface's `keyof`.
    pub(crate) fn member_keys(&mut self, mut names: Vec<String>, span: Span) -> TyId {
        names.retain(|n| !crate::property_order::is_hidden_key(n));
        let mut keys: Vec<TyId> = vec![];
        for n in names {
            let k = self.lit_type(LitValue::Str(n));
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        match keys.len() {
            0 => self.ty.never,
            1 => keys[0],
            _ => self.union_of(&keys, false, span),
        }
    }
}
