//! The members interface `I` has from those it extends, before they are in it: collection flattens
//! inherited members into each interface (`collect::iface_extends`), but a type a signature writes
//! (`function f(x: Partial<I>, k: keyof I)`) is made before that. The interfaces `I` extends are
//! walked instead, so the type is the one made after (#6624).

use velt_common::Span;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::defs::Bound;
use crate::generic_fns::CALL;
use crate::hir::{DefId, LitValue, TyId};

impl Ctx<'_> {
    /// The interfaces `d` (at type arguments `args`) extends, each with its own type arguments:
    /// a parent, then what it extends, in the order flattening appends their members.
    pub(crate) fn extended_ifaces(&mut self, d: DefId, args: &[TyId]) -> Vec<Bound> {
        let mut out = vec![];
        self.extended_into(d, args, &mut vec![], &mut out);
        out
    }

    /// `way`: the interfaces from the first one down to `d`. One of them again is a cycle, which
    /// collection reports; its type arguments may grow at each step, so it would never end.
    fn extended_into(
        &mut self,
        d: DefId,
        args: &[TyId],
        way: &mut Vec<DefId>,
        out: &mut Vec<Bound>,
    ) {
        // A parent's arguments are written in `d`'s parameters (and its `Self`, which no member's
        // type mentions).
        let mut own = args.to_vec();
        own.push(self.ty.error);
        way.push(d);
        for p in self.iface_ancestors(&Bound {
            iface: d,
            args: own,
        }) {
            let seen = (out.iter()).any(|o| o.iface == p.iface && o.args == p.args);
            if !seen && !way.contains(&p.iface) {
                out.push(p.clone());
                self.extended_into(p.iface, &p.args, way, out);
            }
        }
        way.pop();
    }

    /// The fields and getters of interface `d` (at `args`), inherited ones too: the fields, its own
    /// first, then the getters, the order they have in it once they are flattened into it. Of one
    /// name, the nearest's; a getter is read-only where none of them has its setter, as in a
    /// flattened one (TypeScript looks at the nearest declaration alone).
    pub(crate) fn all_iface_members(&mut self, d: DefId, args: &[TyId]) -> Vec<ShapeField> {
        let mut all = vec![Bound {
            iface: d,
            args: args.to_vec(),
        }];
        all.extend(self.extended_ifaces(d, args));
        let (mut fields, mut getters): (Vec<ShapeField>, Vec<ShapeField>) = (vec![], vec![]);
        let mut setters: Vec<String> = vec![];
        for b in all {
            let Some(info) = self.iface(b.iface) else {
                continue;
            };
            let own_fields = info.fields.iter().map(|f| ShapeField {
                name: f.name.clone(),
                ty: f.declared,
                readonly: f.readonly,
                optional: f.optional,
            });
            let own_getters = (info.methods.iter().filter(|m| m.is_getter)).map(|m| ShapeField {
                name: m.name.clone(),
                ty: m.ret,
                readonly: false,
                optional: false,
            });
            let set = info
                .methods
                .iter()
                .filter_map(|m| m.name.strip_prefix("set "));
            setters.extend(set.map(str::to_string));
            let mut own_args = b.args;
            own_args.push(self.ty.error);
            for (own, out) in [
                (own_fields.collect::<Vec<_>>(), &mut fields),
                (own_getters.collect(), &mut getters),
            ] {
                for mut f in own {
                    if !out.iter().any(|g| g.name == f.name) {
                        f.ty = self.subst(f.ty, &own_args);
                        out.push(f);
                    }
                }
            }
        }
        for g in &mut getters {
            g.readonly = !setters.contains(&g.name);
        }
        fields.extend(getters);
        fields
    }

    /// `keyof` an interface with methods, `d`: the names of its fields, methods and accessors,
    /// inherited ones too, as TypeScript has it.
    pub(crate) fn iface_keys(&mut self, d: DefId, args: &[TyId], span: Span) -> TyId {
        let mut all = vec![d];
        all.extend(self.extended_ifaces(d, args).into_iter().map(|p| p.iface));
        let (mut names, mut slots): (Vec<String>, Vec<String>) = (vec![], vec![]);
        for i in all {
            let Some(info) = self.iface(i) else {
                continue;
            };
            names.extend(info.fields.iter().map(|f| f.name.clone()));
            // The declared methods too: another module's may not be collected yet.
            for m in info.decl.get().into_iter().flat_map(|x| x.methods.iter()) {
                let name = &m.sig.name.name;
                match m.is_setter {
                    true => slots.push(name.clone()),
                    false => names.push(name.clone()),
                }
            }
            slots.extend(info.methods.iter().map(|m| m.name.clone()));
        }
        // A slot has the name of its method, but for a setter's (`set x`), which a method may be
        // called too (`"set x"(): void`).
        for n in slots {
            if !names.contains(&n) {
                names.push(n.strip_prefix("set ").unwrap_or(&n).to_string());
            }
        }
        names.retain(|n| n != CALL);
        for n in &mut names {
            // One signature of an overloaded method.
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
