//! Types as diagnostics write them: `Ctx::display` and `Ctx::display_in`.

use std::rc::Rc;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, TyId, TyKind};
use crate::recursive_aliases::member_of;
use crate::types::{display_key, int_name};

/// The most types [`Ctx::display_short`] writes out. Object types made for conversions and
/// instantiations get a name each, so a large one costs its text many times over (#7066).
const LONG: u32 = 40;

/// The arguments of an object type being written out, and those they are written with.
struct Bound<'a> {
    args: &'a [TyId],
    outer: Option<&'a Bound<'a>>,
}

impl Ctx<'_> {
    /// Human-readable type for diagnostics.
    pub fn display(&self, t: TyId) -> String {
        self.display_in(t, &self.display_params)
    }

    /// [`Self::display`], or `…` and a digest of what is left out ([`Self::canon_digest`]) for a type
    /// whose text has more parts than anyone reads ([`LONG`]): object types that each mention the one
    /// before twice double it at every step (#5969). For the names of definitions, which no diagnostic
    /// needs in full, but by which types are told apart: an interface's hash and lowering's symbols
    /// have only the name of an object type (#7285).
    ///
    /// Remembered for a type that says all itself: the same one is in many definitions, and
    /// substitution makes thousands of them.
    pub(crate) fn display_short(&self, t: TyId) -> Rc<str> {
        let written = || {
            let mut left = LONG;
            self.count_shown(t, None, &mut left);
            match left {
                0 => format!("…{:016x}", self.canon_digest(t)).into(),
                _ => self.display(t).into(),
            }
        };
        if self.ty.mentions_param(t) {
            return written();
        }
        // An alias declared since may name a part of it.
        let aliases = self.alias_names.len();
        let mut kept = self.short_texts.borrow_mut();
        if kept.0 != aliases {
            *kept = (aliases, Default::default());
        }
        (kept.1.entry(t).or_insert_with(written)).clone()
    }

    /// Takes one from `left` for each type writing `t` out takes, down to 0; `bound`: the
    /// arguments its type parameters stand for, each written out where one is mentioned.
    fn count_shown(&self, t: TyId, bound: Option<&Bound>, left: &mut u32) {
        if *left == 0 {
            return;
        }
        *left -= 1;
        if self.alias_names.contains_key(&t) {
            return;
        }
        let k = self.ty.kind(t);
        if let (TyKind::Param(i), Some(b)) = (k, bound) {
            if let Some(&arg) = b.args.get(*i as usize) {
                self.count_shown(arg, b.outer, left);
            }
            return;
        }
        let fields: Vec<TyId> = match k {
            TyKind::Adt(d, _) => match &self.info[d.0 as usize] {
                DefInfo::Adt(a) if a.kind == AdtKind::Anon => {
                    a.fields.iter().map(|f| f.ty).collect()
                }
                DefInfo::Enum(e) if e.is_union => (e.variants.iter())
                    .filter_map(|v| v.payload.first().copied())
                    .collect(),
                _ => vec![],
            },
            _ => vec![],
        };
        match (k, fields.is_empty()) {
            (TyKind::Adt(_, args), false) => {
                let inner = Bound { args, outer: bound };
                for f in fields {
                    self.count_shown(f, Some(&inner), left);
                }
            }
            _ => {
                for x in crate::types::children(k) {
                    self.count_shown(x, bound, left);
                }
            }
        }
    }

    /// Is `t` an error-set variable, or a union of them (what two sites' variables join to)?
    /// Shown as written: nothing (`throws::vars`).
    pub(crate) fn only_err_vars(&self, t: TyId) -> bool {
        if self.is_err_var(t) {
            return true;
        }
        let Some((d, args)) = self.union_def(t) else {
            return false;
        };
        let Some(e) = self.enum_info(d) else {
            return false;
        };
        args.is_empty()
            && e.variants
                .iter()
                .all(|v| v.payload.first().is_some_and(|p| self.is_err_var(*p)))
    }

    /// `e[]`, with parentheses around an element type that needs them (`(A | B)[]`).
    fn array_text(&self, e: TyId, names: &[String]) -> String {
        match self.ty.kind(e) {
            TyKind::Option(..) => format!("({})[]", self.display_in(e, names)),
            _ if self.written_as_fn(e) => format!("({})[]", self.display_in(e, names)),
            _ if self.union_def(e).is_some() || self.ty.is_readonly_array(e) => {
                format!("({})[]", self.display_in(e, names))
            }
            _ => format!("{}[]", self.display_in(e, names)),
        }
    }

    /// Is `t` written with an arrow: a function type, generic ones included? What follows one would be
    /// read as part of its result, so it goes into parentheses (`(<T>(T) => T)[]`).
    fn written_as_fn(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_))
            || self.is_generic_fn(t)
    }

    /// Display `t` with `Param(i)` named `names[i]`.
    pub(crate) fn display_in(&self, t: TyId, names: &[String]) -> String {
        // The most types written in one: what is left of a larger one is `…`. Aliases without a name
        // of their own (`L<T>`) that mention each other several times double their text at each step
        // (#5605).
        const MOST_SHOWN: u32 = 2_000;
        let shown = self.types_shown.get();
        if shown >= MOST_SHOWN {
            return "…".into();
        }
        self.types_shown.set(shown + 1);
        let text = self.display_part(t, names);
        if shown == 0 {
            self.types_shown.set(0);
        }
        text
    }

    fn display_part(&self, t: TyId, names: &[String]) -> String {
        let list = |s: &Self, ts: &[TyId]| {
            ts.iter()
                .map(|t| s.display_in(*t, names))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let with_args = |s: &Self, name: &str, args: &[TyId]| {
            let name = crate::namespaces::written(name);
            if args.is_empty() {
                name.into_owned()
            } else {
                format!("{name}<{}>", list(s, args))
            }
        };
        if let Some(n) = self.alias_names.get(&t) {
            return crate::namespaces::written(n).into_owned();
        }
        if let Some((fixed, rest)) = self.ty.array_rest_of(t) {
            let rest = self.array_text(*rest, names);
            return format!("readonly [{}, ...{rest}]", list(self, fixed));
        }
        // A read-only array is its array's kind (#3061): shown as written, `readonly T[]`.
        if let (true, TyKind::Array(e)) = (self.ty.is_readonly_array(t), self.ty.kind(t)) {
            return format!("readonly {}", self.array_text(*e, names));
        }
        match self.ty.kind(t) {
            TyKind::Int(i) => int_name(*i).to_string(),
            TyKind::Float(f) => crate::generated::spell::float_name(*f).into(),
            TyKind::Bool => "boolean".into(),
            TyKind::Str => "string".into(),
            TyKind::Symbol => "symbol".into(),
            TyKind::Ptr(p) if matches!(self.ty.kind(*p), TyKind::FnPtr { .. }) => {
                format!("CFunction<{}>", self.display_in(*p, names))
            }
            // velt/ffi's `CStr` and `CallbackContext`, as the user writes them.
            TyKind::Ptr(_) if self.is_c_str(t) => "CStr".into(),
            TyKind::Ptr(_) if self.is_callback_context(t) => "CallbackContext".into(),
            TyKind::Ptr(p) => format!("Ptr<{}>", self.display_in(*p, names)),
            TyKind::Simd(s) => s.name().into(),
            TyKind::Unit => "void".into(),
            TyKind::Never => "never".into(),
            TyKind::Error => "_".into(),
            TyKind::Literal(v) => crate::literals::display_lit(v),
            TyKind::Array(e) => self.array_text(*e, names),
            TyKind::Map(k, v) => format!(
                "Map<{}, {}>",
                self.display_in(*k, names),
                self.display_in(*v, names)
            ),
            TyKind::Tuple(ts) => format!("[{}]", list(self, ts)),
            // `undefined` alone is an option of `never` (`Types::undefined`).
            TyKind::Option(t, n) if *t == self.ty.never => n.suffix()[3..].to_string(),
            // `(() => T) | undefined`, not the function type `() => T | undefined`.
            TyKind::Option(t, n) if self.written_as_fn(*t) => {
                format!("({}){}", self.display_in(*t, names), n.suffix())
            }
            TyKind::Option(t, n) => format!("{}{}", self.display_in(*t, names), n.suffix()),
            TyKind::Result(a, b) => with_args(self, "Result", &[*a, *b]),
            // A variable is shown as written: nothing (`throws::vars`).
            TyKind::Promise(t, e) if self.no_errors(*e) || self.only_err_vars(*e) => {
                with_args(self, "Promise", &[*t])
            }
            TyKind::Promise(t, e) => with_args(self, "Promise", &[*t, *e]),
            TyKind::Shared(t) => with_args(self, "shared", &[*t]),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => {
                let mut ps: Vec<String> =
                    params.iter().map(|p| self.display_in(*p, names)).collect();
                if let (true, Some(last)) = (*rest, ps.last_mut()) {
                    last.insert_str(0, "...");
                }
                // A function type written without `throws`, as written (`throws::fn_types`).
                let promise_var =
                    matches!(self.ty.kind(*ret), TyKind::Promise(_, e) if self.only_err_vars(*e));
                if self.ty.inferred_fns.contains(&t) || self.only_err_vars(*throws) || promise_var {
                    // A promise's written error type stays (`() => Promise<T, E>` has a call
                    // site whose variable is its `throws`).
                    let ret = match self.ty.kind(*ret) {
                        TyKind::Promise(v, _)
                            if promise_var || self.ty.inferred_fns.contains(&t) =>
                        {
                            format!("Promise<{}>", self.display_in(*v, names))
                        }
                        _ => self.display_in(*ret, names),
                    };
                    return format!("({}) => {ret}", ps.join(", "));
                }
                let th = if self.no_errors(*throws) {
                    String::new()
                } else {
                    format!(" throws {}", self.display_in(*throws, names))
                };
                format!(
                    "({}) => {}{th}",
                    ps.join(", "),
                    self.display_in(*ret, names)
                )
            }
            TyKind::Adt(d, args) => match &self.info[d.0 as usize] {
                DefInfo::Adt(_) if self.ctor_sig_own(t).is_some() => self.display_ctor(t, names),
                // One moved out of a recursive alias (`recursive_aliases::members`), in the fields
                // of another: the alias's name. Written out, each would write out all the others.
                DefInfo::Adt(a) if self.in_recursive_member() && member_of(&a.name).is_some() => {
                    member_of(&a.name).unwrap_or_default().into()
                }
                DefInfo::Adt(a) if a.kind == AdtKind::Anon || member_of(&a.name).is_some() => {
                    // Field types are written over the anon def's own parameters, which
                    // `args` binds to the parameters in scope.
                    let bound: Vec<String> =
                        args.iter().map(|t| self.display_in(*t, names)).collect();
                    // An overloaded function's signatures (`crate::typeof_generic`): their
                    // intersection, as TypeScript reads several call signatures.
                    if let Some(n) = crate::typeof_generic::set_len(a) {
                        let parts: Vec<String> = (a.fields[..n].iter())
                            .map(|f| format!("({})", self.display_in(f.ty, &bound)))
                            .collect();
                        return parts.join(" & ");
                    }
                    let member = member_of(&a.name).is_some();
                    if member {
                        self.literal_display.borrow_mut().push(*d);
                    }
                    let fs: Vec<String> = a
                        .fields
                        .iter()
                        .enumerate()
                        .map(|(i, f)| {
                            // A function with properties shows its call signature (#921).
                            if f.name == crate::callables::CALL_FIELD {
                                if self.is_overload_set(f.ty) {
                                    return self.display_in(f.ty, &bound);
                                }
                                if let TyKind::FnPtr { params, ret, .. } = self.ty.kind(f.ty) {
                                    let ps: Vec<String> = params
                                        .iter()
                                        .map(|p| self.display_in(*p, &bound))
                                        .collect();
                                    let ret = self.display_in(*ret, &bound);
                                    return format!("({}): {ret}", ps.join(", "));
                                }
                            }
                            let name = self
                                .key_spelling(&f.name)
                                .unwrap_or_else(|| display_key(&f.name));
                            // A field a cast added, held out of line (`object_widen`): as the
                            // optional field the cast's extension declares.
                            if let Some(v) = self.cell_value_ty(*d, i) {
                                let p = self.ty.opt_payload(v).unwrap_or(v);
                                format!("{name}?: {}", self.display_in(p, &bound))
                            } else if f.optional {
                                format!("{name}?: {}", self.display_in(f.declared, &bound))
                            } else {
                                format!("{name}: {}", self.display_in(f.ty, &bound))
                            }
                        })
                        .collect();
                    if member {
                        self.literal_display.borrow_mut().pop();
                    }
                    format!("{{ {} }}", fs.join("; "))
                }
                // A brand over type parameters (`symbol & { __t?: T }`) with their names here.
                DefInfo::Adt(_) if self.brands.contains_key(d) => {
                    match self.brand_keys.iter().find(|(_, b)| *b == d) {
                        Some(((base, tag), _)) => format!(
                            "{} & {}",
                            self.display_in(*base, names),
                            self.display_in(*tag, names)
                        ),
                        None => with_args(self, self.adt(*d).map_or("", |a| &a.name), args),
                    }
                }
                DefInfo::Adt(a) => with_args(
                    self,
                    &a.name,
                    self.shown_args(*d, self.ty.table.written_args(*d, args)),
                ),
                DefInfo::Enum(e) if e.is_union => self.display_union(*d, args, names),
                DefInfo::Enum(e) => with_args(self, &e.name, args),
                _ => "unknown".into(),
            },
            TyKind::Dyn(..) if self.display_generic_fn(t, names).is_some() => {
                self.display_generic_fn(t, names).unwrap_or_default()
            }
            TyKind::Dyn(d, args) if self.literal_ifaces.contains(d) => {
                self.display_literal_iface(*d, args, names)
            }
            TyKind::Dyn(d, args) if self.synth_display(*d, args, names).is_some() => {
                self.synth_display(*d, args, names).unwrap_or_default()
            }
            TyKind::Dyn(d, args) => match self.iface(*d) {
                Some(i) => with_args(self, &i.name, self.ty.table.written_args(*d, args)),
                None => "unknown".into(),
            },
            TyKind::Op(o, args) => self.display_op(*o, args, names),
            TyKind::Closure(d) => match self.try_fn(*d) {
                Some(f) => {
                    let ps: Vec<String> = f
                        .params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, self.display_in(p.ty, names)))
                        .collect();
                    format!("({}) => {}", ps.join(", "), self.display_in(f.ret, names))
                }
                None => "unknown".into(),
            },
            TyKind::Param(n) => names
                .get(*n as usize)
                .map(|s| crate::defs::shown_param(s).to_string())
                .unwrap_or_else(|| format!("T{n}")),
        }
    }
}

impl Ctx<'_> {
    /// Is a type moved out of a recursive alias being shown?
    pub(crate) fn in_recursive_member(&self) -> bool {
        let shown = self.literal_display.borrow();
        (shown.iter()).any(|&d| self.adt(d).is_some_and(|a| member_of(&a.name).is_some()))
    }

    /// The interface of an object literal with no expected type (`body/expr/literal_iface.rs`)
    /// as TypeScript shows the literal's type, its members in written order:
    /// `{ n: number; get d(): number; m(k: number): number }`. A result not known yet (while
    /// the literal's methods are checked) shows as `any`, as in TypeScript.
    fn display_literal_iface(
        &self,
        d: crate::hir::DefId,
        args: &[TyId],
        names: &[String],
    ) -> String {
        let Some(i) = self.iface(d) else {
            return "unknown".into();
        };
        if self.literal_display.borrow().contains(&d) {
            return "this".into();
        }
        self.literal_display.borrow_mut().push(d);
        // The interface is over the generic parameters in scope where the literal is written.
        let own: Vec<String> = args.iter().map(|a| self.display_in(*a, names)).collect();
        let ty = |t: TyId| match self.ty.has_error(t) {
            true => "any".to_string(),
            false => self.display_in(t, &own),
        };
        let key = |n: &str| self.key_spelling(n).unwrap_or_else(|| display_key(n));
        let mut parts: Vec<(u32, String)> = vec![];
        for f in &i.fields {
            parts.push((f.span.lo, format!("{}: {}", key(&f.name), ty(f.ty))));
        }
        for m in &i.methods {
            let last = m.params.len().saturating_sub(1);
            let params: Vec<String> = m
                .params
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    // The setter `Object.defineProperty` adds (`crate::defined_accessors`).
                    let name = match p.name == crate::defined_accessors::ADDED_SETTER_PARAM {
                        true => "v",
                        false => &p.name,
                    };
                    let dots = if m.rest && k == last { "..." } else { "" };
                    format!("{dots}{name}: {}", ty(p.ty))
                })
                .collect();
            let s = match (m.is_getter, m.name.strip_prefix("set ")) {
                (true, _) => format!("get {}(): {}", key(&m.name), ty(m.ret)),
                (_, Some(n)) => format!("set {}({})", key(n), params.join(", ")),
                _ => format!("{}({}): {}", key(&m.name), params.join(", "), ty(m.ret)),
            };
            parts.push((m.span.lo, s));
        }
        self.literal_display.borrow_mut().pop();
        parts.sort_by_key(|(lo, _)| *lo);
        let parts: Vec<String> = parts.into_iter().map(|(_, s)| s).collect();
        format!("{{ {} }}", parts.join("; "))
    }
}
