//! The calls that hand what owns a place to a function value.

use super::*;

pub(super) struct ValueCalls<'c, 'a, 'm> {
    pub(super) col: &'c Collector<'a, 'm>,
    pub(super) place: &'c Place,
    pub(super) equal: bool,
    pub(super) hit: Option<Use>,
    /// What the call being looked at may replace below its arguments, when its callees are known
    /// (`stores.rs`): a part of another param it replaces nothing on the way to stays put.
    pub(super) call_stores: Option<Vec<Path>>,
}

impl ValueCalls<'_, '_, '_> {
    /// The arguments `bits` says.
    fn arguments(&mut self, args: &[Expr], bits: u64) {
        for (i, a) in args.iter().enumerate().take(64) {
            if bits >> i & 1 == 1 {
                self.argument(a);
            }
        }
    }

    /// Argument `a` of such a call, when it is what owns the place.
    fn argument(&mut self, a: &Expr) {
        let mut x = a;
        while let E::Upcast(y) | E::WrapSome(y) | E::ToDyn { expr: y, .. } | E::Cast(y) = &x.kind {
            x = y;
        }
        let Some((p, _)) = self.col.place_of(x) else {
            return;
        };
        let col = self.col;
        self.owner(p, a.span, || col.text(x));
    }

    /// The captures of closure `def`, written (`e`) or run (a held closure's call) at `span`,
    /// that the closure may hand to a function value: `const h = () => KK(q); const x = w.c;
    /// h();` runs `KK(q)`.
    fn captures(&mut self, def: DefId, span: Span) {
        let col = self.col;
        let Some(Def::Fn(c)) = &col.cx.defs[def.0 as usize] else {
            return;
        };
        let bits = col.value_params.of_args(def, c.params.len());
        for (k, cap) in c.captures.iter().enumerate().take(64) {
            let held = matches!(cap.mode, PassMode::BorrowMut | PassMode::Owned);
            if held || bits >> k & 1 == 1 {
                let outer = cap.outer;
                let text = || col.locals[outer.0 as usize].name.clone();
                self.owner(col.root(outer), span, text);
            }
        }
    }

    /// `p`, used at `span`, when it is what owns the place.
    fn owner(&mut self, p: Place, span: Span, text: impl FnOnce() -> String) {
        // Another param that may be the same value as the one the place is in (`f(a, a)` of
        // `f(w, q)`, with `const x = w.c; KK(q)` or `const x = w.xs[0]; KX(q.xs)`) may own it
        // too: its part is taken as the same part of the place's root.
        let group = |l| self.col.params.get(&l);
        let beside = p.root != self.place.root
            && group(p.root).is_some_and(|g| group(self.place.root) == Some(g));
        let at = match beside {
            true => Place {
                root: self.place.root,
                proj: p.proj.clone(),
            },
            false => p.clone(),
        };
        let mut owner =
            (self.equal || at.proj.len() < self.place.proj.len()) && contains(&at, self.place);
        if let (true, Some(paths)) = (beside, &self.call_stores) {
            // What the loop binds is an element of the place.
            let mut part = self.place.clone();
            if self.equal {
                part.proj.push(Proj::Index);
            }
            owner &= replaces_on_the_way(paths, &at, &part);
        }
        if owner && self.hit.is_none() {
            self.hit = Some(Use {
                place: p,
                access: Access::Unique,
                span,
                text: text(),
                captured: false,
                capture: None,
                identity: false,
                inside: false,
                named: false,
                grows: false,
            });
        }
    }
}

impl VisitMut for ValueCalls<'_, '_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::New { def, args, .. } = &e.kind {
            let bits = self.col.value_params.of_new(*def, args.len());
            return self.arguments(args, bits);
        }
        if let E::Closure(def) = e.kind {
            return self.captures(def, e.span);
        }
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let stores = self.col.stores;
        self.call_stores = match self.col.held_call(callee) {
            Some(d) => stores.of_fn(d).map(<[Path]>::to_vec),
            None => stores.of_call(self.col.cx, callee, args),
        };
        if let Some(def) = self.col.held_call(callee) {
            self.captures(def, e.span);
        }
        let open = OPEN.get();
        match callee {
            Callee::Dyn { .. } | Callee::ParamMethod { .. } | Callee::Virtual { .. }
                if open > 0 =>
            {
                self.arguments(args, u64::MAX)
            }
            Callee::Def(d, _) if open > 1 && overridable(self.col.cx, *d) => {
                self.arguments(args, u64::MAX)
            }
            // A conversion, a print, a comparison: a `toString`, `valueOf` or `toJSON` of the
            // program's, a trap or a getter.
            Callee::Intrinsic(_) if open > 2 => {
                let objects = (args.iter()).filter(|a| !primitive(self.col.cx, a.ty));
                objects.for_each(|a| self.argument(a));
            }
            Callee::Def(..) if open > 2 => self.arguments(args, u64::MAX),
            Callee::Indirect(_) => args.iter().for_each(|a| self.argument(a)),
            Callee::Def(d, _) => {
                use crate::ownership::by_program::{may_be_another, may_override};
                let cx = self.col.cx;
                let bits = match may_override(cx, *d) || may_be_another(cx, *d) {
                    true => u64::MAX,
                    false => self.col.value_params.of_args(*d, args.len()),
                };
                self.arguments(args, bits);
            }
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                let name = method_name(self.col.cx, callee, args);
                let bits = self.col.value_params.of_method(name, args.len());
                self.arguments(args, bits);
            }
            _ => {}
        }
        self.call_stores = None;
    }
}
