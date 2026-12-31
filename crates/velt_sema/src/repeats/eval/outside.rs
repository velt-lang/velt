//! Where the walk starts: the function that may run again, and what stands around it.

use super::*;

impl Eval<'_> {
    /// Walks the function that may run again: `maker` (written in the second), or the one it
    /// returns. Where it stands, or `None` if there is none to find.
    pub fn repeated(&mut self, (maker, outer): (DefId, DefId), again: &Again) -> Option<Span> {
        let around = self.outside(outer, None);
        if !again.result {
            let f = self.function(maker)?;
            self.call(maker, Some(around), vec![]);
            return Some(f.span);
        }
        let m = self.function(maker)?;
        let first = m.params.get(m.captures.len()).map(|x| x.ty);
        self.given = match (&again.given, first) {
            (None, t) => t,
            (Some(g), Some(t)) => self.type_of_field(t, g),
            (Some(_), None) => None,
        };
        let inside = self.outside(maker, Some((&around, again.given.as_deref())));
        let returned = returned(m)?;
        let (k, env) = match &bare(returned).kind {
            E::Closure(k) => (*k, Some(inside)),
            E::FnRef(d, _) => (*d, None),
            E::Local(l, _) => match inside.borrow().get(l).map(|v| v.kind.clone()) {
                Some(Kind::Fn(k, env)) => (k, env),
                _ => return None,
            },
            _ => return None,
        };
        let f = self.function(k)?;
        self.call(k, env, vec![]);
        Some(f.span)
    }

    /// The variables of `d` as a function written in it finds them later: a constant is what it
    /// is for ever, and stands at a path of its own name. For the maker, what is around it, and
    /// where its argument has the object it is given ([`Again::given`]).
    pub(super) fn outside(&self, d: DefId, maker: Option<(&Env, Option<&str>)>) -> Env {
        let around = maker.map(|(a, _)| a);
        let given = maker.and_then(|(_, g)| g);
        let env: Env = Rc::new(RefCell::new(FxHashMap::default()));
        let Some(f) = self.function(d) else {
            return env;
        };
        let first = f.params.get(f.captures.len()).map(|x| x.local);
        for (i, l) in f.body.locals.iter().enumerate() {
            let id = LocalId(i as u32);
            let captured = f.captures.iter().find(|c| c.inner == id);
            let kind = match (captured, around) {
                (Some(c), Some(a)) => a.borrow().get(&c.outer).map(|v| v.kind.clone()),
                _ => None,
            };
            let kind = kind.unwrap_or_else(|| {
                if self.facts.is_assigned(self.p, d, id) {
                    Kind::Assigned(l.name.clone())
                } else if around.is_some() && Some(id) == first {
                    match given {
                        None => Kind::Given("props".to_string()),
                        Some(field) => Kind::Handed(field.to_string()),
                    }
                } else {
                    self.kind_at(l.ty, l.name.clone())
                }
            });
            env.borrow_mut().insert(id, Val::of(kind));
        }
        // `({ props, signal }) => …`, `const p = props`: the same by a name of its own.
        if around.is_some() && first.is_some() {
            let mut parts = Parts(vec![]);
            visit_ref::block(&f.body.block, &mut parts);
            for (new, from, field) in parts.0 {
                let mut vars = env.borrow_mut();
                let is = |l: &LocalId| vars.get(l).map(|v| v.kind.clone());
                let kind = match (is(&from), field.map(|(t, i)| self.field_of(t, i).0)) {
                    (Some(k @ (Kind::Given(_) | Kind::Handed(_))), None) => k,
                    (Some(Kind::Handed(g)), Some(name)) if g == name => {
                        Kind::Given("props".to_string())
                    }
                    _ => continue,
                };
                if !matches!(is(&new), Some(Kind::Assigned(_))) {
                    vars.insert(new, Val::of(kind));
                }
            }
        }
        // A function kept in a constant can be followed.
        let mut lets = Lets(vec![]);
        visit_ref::block(&f.body.block, &mut lets);
        for (l, k) in lets.0 {
            let mut vars = env.borrow_mut();
            if !matches!(vars.get(&l).map(|v| &v.kind), Some(Kind::Assigned(_))) {
                vars.insert(l, Val::of(Kind::Fn(k, Some(env.clone()))));
            }
        }
        env
    }

    /// What a `t` from outside at `path` is.
    pub(super) fn kind_at(&self, t: TyId, path: String) -> Kind {
        match self.p.types.kind(t) {
            TyKind::Option(x, _) => self.kind_at(*x, path),
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Simd(_) => Kind::Plain,
            _ => Kind::At(path),
        }
    }
}

/// The one value a function returns, if it is one.
fn returned(f: &FnDef) -> Option<&Expr> {
    if let Some(e) = &f.body.block.value {
        return Some(e);
    }
    match &f.body.block.stmts.last()?.kind {
        S::Return(Some(e)) => Some(e),
        S::Expr(e) => Some(e),
        _ => None,
    }
}

/// Variables that are another's value, or a field of it: the new one, the other, the field.
struct Parts(Vec<(LocalId, LocalId, Option<Part>)>);

/// A field of a type.
type Part = (TyId, u32);

impl Visit for Parts {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::LetPat { pat, init } => {
                if let (E::Local(l, _), PatKind::Adt { fields }) = (&same(init).kind, &pat.kind) {
                    for (i, sub) in fields {
                        if let PatKind::Binding(new, _) = sub.kind {
                            self.0.push((new, *l, Some((pat.ty, *i))));
                        }
                    }
                }
            }
            S::Let {
                local,
                init: Some(init),
            } => match &same(init).kind {
                E::Local(l, _) => self.0.push((*local, *l, None)),
                E::Field { base, index, .. } => {
                    if let E::Local(l, _) = same(base).kind {
                        self.0.push((*local, l, Some((base.ty, *index))));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// `e` without what only makes another reference to the same object.
fn same(e: &Expr) -> &Expr {
    match &bare(e).kind {
        E::Call {
            callee: Callee::Intrinsic(I::Share),
            args,
        } => same(&args[0]),
        _ => bare(e),
    }
}

struct Lets(Vec<(LocalId, DefId)>);

impl Visit for Lets {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            if let E::Closure(k) = bare(e).kind {
                self.0.push((*local, k));
            }
        }
    }
}
