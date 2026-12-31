//! Calls: the reads of places, helpers that are followed, the standard library and intrinsics.

use super::*;

impl Eval<'_> {
    pub(super) fn called(&mut self, r: &mut Run, e: &Expr, callee: &Callee, args: &[Expr]) -> Val {
        let mut vs: Vec<Val> = args.iter().map(|x| self.expr(r, x)).collect();
        let mut deps = Deps::default();
        vs.iter().for_each(|v| deps.add(&v.deps));
        match callee {
            Callee::Def(d, _) => {
                let name = fn_name(self.p, *d);
                if let Some(member) = self.reads_place(*d, args) {
                    return self.place(&vs[0], &member, e.ty);
                }
                if self.renders(name, args) {
                    // What it shows is written there; the pieces it is handed are ours.
                    for v in &vs {
                        if let Kind::Fn(k, env) = &v.kind {
                            if self.has_asked(*k) && self.function(*k).is_some_and(|f| !f.is_async)
                            {
                                self.call(*k, env.clone(), vec![]);
                            }
                        }
                    }
                    return Val {
                        deps,
                        kind: Kind::Plain,
                    };
                }
                if of_std(name) {
                    return self.std_call(r, e, name, args, vs, deps);
                }
                let Some(f) = self.function(*d) else {
                    self.effect(format!("calls `{}`", short(name)));
                    return self.not_known(*d, vs);
                };
                if f.generics > 0 {
                    // There, the types don't say any more what may change.
                    for (v, a) in vs.iter_mut().zip(args) {
                        let mut more = Deps::default();
                        self.looked_into(v, a.ty, None, &mut more);
                        v.deps.add(&more);
                    }
                }
                let v = self.call(*d, None, vs);
                self.lent(r, args, &deps);
                v
            }
            Callee::Indirect(f) => {
                let v = self.expr(r, f);
                deps.add(&v.deps);
                match v.kind {
                    Kind::Fn(k, env) => {
                        let out = self.call(k, env, vs).with(&v.deps);
                        self.lent(r, args, &deps);
                        out
                    }
                    _ => {
                        deps.unknown
                            .insert("a function that isn't known".to_string());
                        self.effect("calls a function that isn't known");
                        Val {
                            deps,
                            kind: self.lost(e.ty, "a function that isn't known"),
                        }
                    }
                }
            }
            Callee::Intrinsic(i) => self.intrinsic(r, e, *i, args, vs, deps),
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                deps.unknown.insert("a method that isn't known".to_string());
                self.effect("calls a method that isn't known");
                Val {
                    deps,
                    kind: self.lost(e.ty, "a method that isn't known"),
                }
            }
        }
    }

    /// Arguments a call may change get what the others depend on.
    pub(super) fn lent(&mut self, r: &mut Run, args: &[Expr], deps: &Deps) {
        for a in args.iter().filter(|a| changes(a)) {
            let v = Val::plain().with(deps).with(&r.path);
            self.write_into(r, a, &v);
        }
    }

    pub(super) fn write_into(&mut self, r: &mut Run, a: &Expr, v: &Val) {
        match &a.kind {
            // `xs.push(x)`: a part of `xs`, not the variable.
            E::Local(l, _) => {
                let f = self.function(r.def).expect("a function that runs");
                let old = r.env.borrow().get(l).cloned().unwrap_or_else(Val::plain);
                let captured = f.captures.iter().any(|c| c.inner == *l);
                let own = matches!(old.kind, Kind::Fresh | Kind::Fields(_) | Kind::Plain);
                if !own || captured {
                    let name = &f.body.locals[l.0 as usize].name;
                    self.effect(format!("changes what `{name}` holds"));
                }
                let kind = match old.kind {
                    Kind::Fields(_) => Kind::Fresh,
                    k => k,
                };
                let deps = old.deps.with(&v.deps);
                r.env.borrow_mut().insert(*l, Val { deps, kind });
            }
            _ => self.write(r, a, v),
        }
    }

    /// The member, if `d` is the getter of a place.
    pub(super) fn reads_place(&self, d: DefId, args: &[Expr]) -> Option<String> {
        let f = self.function(d)?;
        let TyKind::Adt(class, _) = self.p.types.kind(f.self_ty?) else {
            return None;
        };
        let Def::Adt(a) = self.p.def(*class) else {
            return None;
        };
        let member = f.name.rsplit('.').next()?;
        let member = member.strip_prefix("get ").unwrap_or(member);
        let member = member.split('#').next()?;
        (args.len() == 1 && self.is_place(&a.name, member)).then(|| member.to_string())
    }

    /// Is `name` a function of a TSX runtime, a component written for one, or a write to the
    /// output such a runtime gives (`jsxBuilder(out).append("<p>")`)?
    pub(super) fn renders(&self, name: &str, args: &[Expr]) -> bool {
        let of_runtime = |name: &str| {
            name.contains("jsx-runtime::")
                || name.starts_with("std/jsx")
                || name.contains("(JSX out)")
        };
        let to_output = |a: &Expr| matches!(&a.kind, E::Call { callee: Callee::Def(d, _), .. } if of_runtime(fn_name(self.p, *d)));
        of_runtime(name)
            || (name.contains("StringBuilder.append") && args.first().is_some_and(to_output))
    }

    /// Does a value asked for stand in `d`?
    pub(super) fn has_asked(&self, d: DefId) -> bool {
        let Some(f) = self.function(d) else {
            return false;
        };
        let file = f.span.file.0;
        (self
            .asked
            .range((file, f.span.lo, 0)..=(file, f.span.hi, u32::MAX)))
        .any(|(_, _, hi)| *hi <= f.span.hi)
    }

    /// A function of the standard library: it reads what it is given and calls the functions it
    /// is given, unless it is one that does something.
    pub(super) fn std_call(
        &mut self,
        r: &mut Run,
        e: &Expr,
        name: &str,
        args: &[Expr],
        vs: Vec<Val>,
        mut deps: Deps,
    ) -> Val {
        if !reads_only(name) {
            self.effect(format!("calls `{}`", short(name)));
        }
        for (v, a) in vs.iter().zip(args) {
            self.looked_into(v, a.ty, None, &mut deps);
        }
        let on = vs.first().cloned().unwrap_or_else(Val::plain);
        let on_ty = args.first().map(|a| a.ty);
        for v in &vs {
            if let Kind::Fn(k, env) = &v.kind {
                let given = self.function(*k).map(|f| {
                    let own = f.params.iter().skip(f.captures.len());
                    own.map(|x| x.ty).collect::<Vec<_>>()
                });
                let given = given.unwrap_or_default().into_iter().map(|t| {
                    let mut x = match on_ty {
                        Some(l) => self.element(&on, t, l),
                        None => Val::of(self.lost(t, "the standard library")),
                    };
                    x.deps.add(&deps);
                    x
                });
                let given = given.collect();
                // It runs or doesn't by what it is run over.
                let out = self.nested(r, *k, env.clone(), given);
                deps.add(&out.deps);
            }
        }
        self.lent(r, args, &deps);
        let kind = match (&on.kind, on_ty) {
            // `shown.filter(…)`, `list.slice(…)`: elements of the same.
            (Kind::At(p), Some(l)) if e.ty == l => Kind::At(p.clone()),
            _ => self.lost(e.ty, &format!("`{}`", short(name))),
        };
        Val { deps, kind }
    }

    /// Calls `k` where the code being walked may not run at all.
    pub(super) fn nested(&mut self, r: &Run, k: DefId, env: Option<Env>, args: Vec<Val>) -> Val {
        let from = self.values.len();
        let args: Vec<Val> = args.into_iter().map(|a| a.with(&r.path)).collect();
        let mut around = Deps::default();
        args.iter().for_each(|a| around.add(&a.deps));
        let out = self.call(k, env, args);
        for (_, d) in &mut self.values[from..] {
            d.add(&around);
        }
        out
    }

    pub(super) fn intrinsic(
        &mut self,
        r: &mut Run,
        e: &Expr,
        i: I,
        args: &[Expr],
        vs: Vec<Val>,
        mut deps: Deps,
    ) -> Val {
        match i {
            I::PerfNow | I::DateNow => {
                deps.loose.insert("the clock".to_string());
            }
            _ if !quiet(i) => self.effect(format!("does `{i:?}`")),
            _ => {}
        }
        // Another reference to the same object looks at nothing in it.
        if i != I::Share {
            for (v, a) in vs.iter().zip(args) {
                self.looked_into(v, a.ty, None, &mut deps);
            }
        }
        self.lent(r, args, &deps);
        let kind = match (&i, vs.first()) {
            (I::Share | I::Clone, Some(v)) => v.kind.clone(),
            _ => self.lost(e.ty, &format!("`{i:?}`")),
        };
        Val { deps, kind }
    }
}

/// Modules of the standard library whose functions only work out something from what they are
/// given. Any other's do something, as far as this knows.
fn reads_only(name: &str) -> bool {
    const PURE: [&str; 12] = [
        "std/lang/string",
        "std/lang/array",
        "std/lang/number",
        "std/lang/map",
        "std/lang/set",
        "std/lang/hooks/str",
        "std/lang/equal",
        "std/prelude/string",
        "std/prelude/array",
        "std/prelude/number",
        "std/prelude/object",
        "std/encoding/json",
    ];
    PURE.iter().any(|m| name.starts_with(m))
}

/// Intrinsics that only work out something from what they are given.
fn quiet(i: I) -> bool {
    let name = format!("{i:?}");
    const LOUD: [&str; 20] = [
        "Print", "Exit", "Uncaught", "Spawn", "Sleep", "Yield", "Shared", "Mutex", "RwLock",
        "Lock", "Atomic", "Promise", "Module", "KeyWrite", "Freeze", "Drop", "Signal", "Thread",
        "Extern", "Random",
    ];
    !LOUD.iter().any(|l| name.starts_with(l))
}
