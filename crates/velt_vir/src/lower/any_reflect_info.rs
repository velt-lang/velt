//! The static description `OP_INFO` gives of a type (`"<kind>|<repr>|<name>|<hooks>"`), and the
//! tests of which members reflection lists (`any_reflect.rs`).

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::super::hooks::Hook;
use super::super::FnLower;
use super::Entries;

impl FnLower<'_, '_> {
    /// `"<kind>|<repr>|<name>|<hooks>"` for a value of type `ty`, then `"|own"` for a class
    /// with a text of its own (`%s`, console_format.rs), then `"|state"` (after an empty `own`
    /// field when it has none) for a class that is or extends a std class JSON writes as `{}`
    /// ([`Self::reflect_empty_base`]): its entries leave out what it holds (bytes, elements,
    /// entries), so `deepEqual` doesn't compare it by them.
    pub(super) fn reflect_info(&mut self, ty: TyId) -> String {
        let mut repr = String::new();
        let kind = match self.cx.kind(ty) {
            TyKind::Unit => "undefined",
            TyKind::Option(_, n) if n.has_null() => "null",
            TyKind::Option(..) => "undefined",
            TyKind::Bool => "boolean",
            TyKind::Int(it) => {
                repr = velt_sema::generated::spell::int_name(it).to_string();
                "number"
            }
            TyKind::Float(ft) => {
                repr = velt_sema::generated::spell::float_name(ft).to_string();
                "number"
            }
            TyKind::Str => "string",
            TyKind::Symbol => "symbol",
            TyKind::FnPtr { .. } | TyKind::Closure(_) => "function",
            TyKind::Array(_) => "array",
            TyKind::Tuple(_) => "tuple",
            TyKind::Shared(_) => "shared",
            TyKind::Dyn(..) => "interface",
            TyKind::Adt(..) if self.is_proxy(ty) => "proxy",
            TyKind::Adt(..) if self.fn_props(ty) => "function",
            TyKind::Adt(..) if self.prelude_map(ty).is_some() => {
                // Keys and values listed alternating (`any_reflect_keyed.rs`); not when they
                // can't be boxed, and the map lists no entries.
                if matches!(self.reflect_keyed_entries(ty), Some(Entries::Keyed { .. })) {
                    repr = "keyed".to_string();
                }
                "map"
            }
            TyKind::Adt(..) if self.prelude_record(ty).is_some() => "record",
            TyKind::Adt(..) if self.std_set(ty).is_some() => "set",
            // A program's subclass of a `Set` or `Map`: its members (`any_reflect_keyed.rs`).
            TyKind::Adt(..) if self.keyed_subclass(ty) => {
                let set = self.keyed_std(ty).is_some_and(|(_, set)| set);
                let listed = matches!(self.reflect_keyed_entries(ty), Some(Entries::Keyed { .. }));
                if listed && !set {
                    repr = "keyed".to_string();
                }
                if set {
                    "set"
                } else {
                    "map"
                }
            }
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) => match a.kind {
                    hir::AdtKind::Class => "class",
                    hir::AdtKind::Struct => "struct",
                    hir::AdtKind::Anon => "object",
                },
                hir::Def::Enum(_) => "enum",
                _ => "opaque",
            },
            _ => "opaque",
        };
        let mut hooks: Vec<&str> = vec![];
        let [to_json, to_string, inspect] = velt_sema::HOOK_NAMES;
        // A typed array's own `toJSON` from std is its stand-in for Node's own keys, which its
        // entries are here (`any_reflect_typed.rs`), a subclass's own fields included: JSON of one
        // held as `any` writes them, as Node. A program's subclass that declares a `toJSON` keeps it.
        let typed = matches!(self.cx.kind(ty), TyKind::Adt(d, _) if self.reflect_typed_array(d));
        let std_to_json = typed
            && self.hook(ty, Hook::ToJson).is_some_and(|m| {
                (self.cx.fn_def(m).name).starts_with(velt_common::std_modules::CANONICAL_PREFIX)
            });
        for (h, name) in [
            (Hook::ToJson, to_json),
            (Hook::ToString, to_string),
            (Hook::Inspect, inspect),
        ] {
            if self.hook(ty, h).is_some() && !(std_to_json && matches!(h, Hook::ToJson)) {
                hooks.push(name);
            }
        }
        // An object type (and an object literal with accessors) has no name of its own.
        let mut kind = kind;
        let name = match kind {
            "null" | "undefined" => kind.to_string(),
            _ => match self.cx.type_name(ty) {
                n if kind == "object"
                    || (n.contains(['{', '}']) && matches!(kind, "struct" | "class")) =>
                {
                    kind = "object";
                    "Object".to_string()
                }
                n => n,
            },
        };
        // A `toString` or `[Symbol.toPrimitive]` no JavaScript built-in declares, which `%s` of an
        // `any` writes by `String(x)` (std's `consoleString`): a fifth field, `own`, which
        // velt/reflect's `typeOf` does not read.
        let own = self.own_to_string(ty) || self.own_to_primitive(ty);
        let state = match self.cx.kind(ty) {
            TyKind::Adt(d, _) if kind == "class" => self.reflect_empty_base(d).is_some(),
            _ => false,
        };
        let own = match (own, state) {
            (true, true) => "|own|state",
            (true, false) => "|own",
            (false, true) => "||state",
            (false, false) => "",
        };
        format!("{kind}|{repr}|{name}|{}{own}", hooks.join(","))
    }

    /// Can an entry of type `t` be boxed into an `any` (`any_into`)? Never a `Mutex` or an
    /// `RwLock` (#5218): its value is read only under its lock, and boxing it would copy the
    /// lock (a second lock), which in a program comparing `any`s by identity made the lock a
    /// counted box. sema refuses converting what holds one to `any`, but std's own values (the
    /// TLS layer's `shared(new Mutex(…))` tables) are among the types `any` values hold: what
    /// holds a lock is unlisted.
    pub(super) fn reflect_boxable(&self, t: TyId) -> bool {
        if self.cx.is_lock(t) {
            return false;
        }
        self.cx.is_dynamic(t)
            || self.cx.any_boxable(t)
            || self.union_like(t)
            || self.is_enum(t)
            || matches!(self.cx.kind(t), TyKind::Shared(_) | TyKind::Never)
            || matches!(self.cx.kind(t), TyKind::Option(e, _) if matches!(self.cx.kind(e), TyKind::Never))
            || matches!(self.cx.kind(t), TyKind::Option(e, _) if self.is_enum(e) || matches!(self.cx.kind(e), TyKind::Shared(_)))
    }

    /// Is the member of type `t` (`optional`: declared `?:`) one that holds no value: a `never`
    /// member of an object converted from `any` (#3121), or an optional one (`n?: never`), which
    /// entries leave out as printing does? An option of `never` that isn't optional is the type
    /// `null`, and holds it.
    pub(super) fn reflect_never(&self, t: TyId, optional: bool) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(e, _) => optional && self.cx.is_never(e),
            _ => self.cx.is_never(t),
        }
    }

    /// Is `t` a function, or a function or `undefined`, which entries leave out? One that may be
    /// `null` is an entry, as a union with a function in it is: JavaScript writes the `null`.
    pub(super) fn reflect_function(&self, t: TyId) -> bool {
        let p = match self.cx.kind(t) {
            TyKind::Option(e, Nothing::Undefined) => e,
            _ => t,
        };
        matches!(self.cx.kind(p), TyKind::FnPtr { .. } | TyKind::Closure(_)) || self.fn_props(p)
    }
}
