//! Symbols as values and as member names (https://veltlang.com/docs/reference/types/ "Symbols").
//!
//! A `symbol` is a pointer-sized value compared by identity (`TyKind::Symbol`); `Symbol(d)`,
//! `Symbol.for(k)` and the well-known symbols live in std/lang/symbol/index.velt. Velt objects have fixed
//! fields, so a symbol names a member only when the compiler knows which symbol it is: a module
//! constant initialized with `Symbol()`, `Symbol("d")` or `Symbol.for("k")` (TypeScript's
//! `unique symbol`), or a well-known symbol (`[Symbol.iterator]`). Such a member is an ordinary
//! field or method whose name is the symbol's *key name* (`[Symbol(d)]`, the text `console.log`
//! shows for it), so reading it is as fast as reading a named field.
//!
//! A module constant initialized with `Symbol(...)` or `Symbol.for("k")` is a record the compiler
//! emits (`Intrinsic::SymbolStatic`): module constants are evaluated at each use, and every use
//! must be the same symbol, as in JavaScript (and reading it costs no call). The registry's
//! records (`Symbol.for`) are listed in a table std's registry starts with
//! (`Intrinsic::SymbolRegistry`), so `Symbol.for(k)` at run time finds the same record.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind};

/// The first `SymbolStatic` id of the symbols of module constants (std/lang/symbol/index.velt numbers the
/// well-known symbols below it).
const CONSTANT_IDS: u128 = 64;

/// The first `SymbolStatic` id of the registry's symbols (`Symbol.for(key)` constants), one per
/// key (`Intrinsic::SymbolStatic`).
pub const REGISTERED_IDS: u128 = 1 << 40;

/// The symbol a module constant holds, known from its initializer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum KnownSymbol {
    /// `Symbol()` / `Symbol("d")`: the constant's own symbol.
    Own(DefId, Option<String>),
    /// `Symbol.for("k")`: the registry's symbol for `k`, the same in every module.
    Registered(String),
}

/// Key names given out so far: one per symbol, distinct for distinct symbols.
#[derive(Clone, Default)]
pub(crate) struct KeyNames {
    names: FxHashMap<KnownSymbol, String>,
    taken: FxHashMap<String, KnownSymbol>,
    /// How the source first wrote each key name (`[VNODE]` for `[Symbol(sigx:vnode)]`), for
    /// diagnostics.
    spelled: FxHashMap<String, String>,
    /// The `SymbolStatic` ids of the registry's symbols, by key.
    registered: FxHashMap<String, u128>,
    /// The ids given out ([`KeyNames::own_id`], [`KeyNames::registered_id`]): a constant's or a
    /// key's, so two never share one.
    given: FxHashMap<u128, SymbolOwner>,
    /// The name spans of the `get message()` declarations that override `Error`'s
    /// `ERROR_MESSAGE` accessor and have its key ([`Ctx::method_key`], `crate::error_message`).
    error_message_getters: FxHashSet<Span>,
}

/// Whose a `SymbolStatic` id is.
#[derive(Clone, PartialEq, Eq)]
enum SymbolOwner {
    Constant(DefId),
    Key(String),
}

/// FNV-1a of `text`: a hash that is the same in every build of the compiler and every program.
fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

impl KeyNames {
    /// The module constant whose own symbol has the key name `key`.
    pub(crate) fn constant(&self, key: &str) -> Option<DefId> {
        match self.taken.get(key)? {
            KnownSymbol::Own(d, _) => Some(*d),
            KnownSymbol::Registered(_) => None,
        }
    }

    /// Gives the getter named at `span` `Error`'s `ERROR_MESSAGE` key (`crate::error_message`).
    pub(crate) fn mark_error_message_getter(&mut self, span: Span) {
        self.error_message_getters.insert(span);
    }

    /// Does the program declare a getter [`Self::mark_error_message_getter`] marked?
    pub(crate) fn has_error_message_getters(&self) -> bool {
        !self.error_message_getters.is_empty()
    }

    /// Is `k` the name of such a getter?
    pub(crate) fn is_error_message_getter(&self, k: &ast::Ident) -> bool {
        !self.error_message_getters.is_empty() && self.error_message_getters.contains(&k.span)
    }

    /// The `SymbolStatic` id of the symbol module constant `d` (qualified `name`) holds: from the
    /// name, so it is the same in every program (#2943; it used to follow `d`'s number, which
    /// depends on load order). Ids are only told apart, never ordered (velt_vir `record_key`).
    fn own_id(&mut self, d: DefId, name: &str) -> u128 {
        let span = (REGISTERED_IDS - CONSTANT_IDS) as u64;
        let first = CONSTANT_IDS + (stable_hash(name) % span) as u128;
        self.give(
            first,
            SymbolOwner::Constant(d),
            CONSTANT_IDS,
            REGISTERED_IDS,
        )
    }

    /// The `SymbolStatic` id of the registry's symbol for `key` (`Symbol.for(key)`), from the key.
    fn registered_id(&mut self, key: &str) -> u128 {
        if let Some(&id) = self.registered.get(key) {
            return id;
        }
        let first = REGISTERED_IDS + stable_hash(key) as u128;
        let id = self.give(
            first,
            SymbolOwner::Key(key.to_string()),
            REGISTERED_IDS,
            u128::MAX,
        );
        self.registered.insert(key.to_string(), id);
        id
    }

    /// `first`, or the next free id after it in `lo..hi` when another owner has it: a collision
    /// of the hashes, which then makes the later one's id depend on the program, but no two
    /// symbols the same record.
    fn give(&mut self, first: u128, owner: SymbolOwner, lo: u128, hi: u128) -> u128 {
        let mut id = first;
        loop {
            match self.given.get(&id) {
                Some(o) if *o == owner => return id,
                Some(_) => id = if id + 1 >= hi { lo } else { id + 1 },
                None => {
                    self.given.insert(id, owner);
                    return id;
                }
            }
        }
    }
}

/// A string literal argument (`"d"`, or a template without substitutions).
fn literal_text(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(s.clone()),
        ast::ExprKind::Template { quasis, exprs } if exprs.is_empty() => quasis.first().cloned(),
        _ => None,
    }
}

impl Ctx<'_> {
    /// Does the identifier `name` in `module` name the global `Symbol`
    /// (std/lang/symbol/index.velt), not a binding of the module's own? A std module may import
    /// it (`import { Symbol } from "velt/lang/symbol"`): its symbol keys are then known in
    /// programs that never name `Symbol` themselves. `globalThis.Symbol` where a local `Symbol`
    /// is visible (`global_this::GLOBAL_READ`) is the global whatever the module declares.
    pub(crate) fn names_global_symbol(&self, module: usize, name: &str) -> bool {
        if name != "Symbol" {
            return crate::global_this::global_spelling(name) == "Symbol"
                && self.prelude.contains_key("Symbol");
        }
        match self.scopes[module].items.get("Symbol") {
            None => self.prelude.contains_key("Symbol"),
            Some(it) => {
                self.scopes[module].is_std
                    && self.std_def(velt_common::std_item!(lang_symbol, "Symbol")) == Some(*it)
            }
        }
    }

    /// The symbol module constant `d` holds when its initializer is a call of the global
    /// `Symbol` with constant arguments: `Symbol()`, `Symbol("d")` or `Symbol.for("k")`.
    pub(crate) fn known_symbol(&self, d: DefId) -> Option<KnownSymbol> {
        self.known_symbol_depth(d, 0)
    }

    fn known_symbol_depth(&self, d: DefId, depth: u32) -> Option<KnownSymbol> {
        let g = self.global(d)?;
        let init = g.src.init?;
        // `const ALIAS = KEY`: the same symbol.
        if let ast::ExprKind::Ident(x) = &init.kind {
            return match self.lookup_item(g.module, &x.name) {
                Some(Item::Def(e)) if depth < 16 => self.known_symbol_depth(e, depth + 1),
                _ => None,
            };
        }
        let ast::ExprKind::Call { callee, args, .. } = &init.kind else {
            return None;
        };
        match (&callee.kind, args.as_slice()) {
            (ast::ExprKind::Ident(f), []) if self.names_global_symbol(g.module, &f.name) => {
                Some(KnownSymbol::Own(d, None))
            }
            (ast::ExprKind::Ident(f), [a]) if self.names_global_symbol(g.module, &f.name) => {
                Some(KnownSymbol::Own(d, Some(self.description(g.module, a)?)))
            }
            (ast::ExprKind::Member { object, prop, .. }, [a]) if prop.name == "for" => {
                match &object.kind {
                    ast::ExprKind::Ident(s) if self.names_global_symbol(g.module, &s.name) => {
                        Some(KnownSymbol::Registered(literal_text(a)?))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The text of a symbol's description `e` in `module`: a string literal, or a module
    /// constant holding one (`Symbol(name)`).
    fn description(&self, module: usize, e: &ast::Expr) -> Option<String> {
        if let ast::ExprKind::Ident(x) = &e.kind {
            let Some(Item::Def(c)) = self.lookup_item(module, &x.name) else {
                return None;
            };
            let g = self.global(c).filter(|g| !g.mutable)?;
            return literal_text(g.src.init?);
        }
        literal_text(e)
    }

    /// The initializer of module constant `d` when it is `Symbol()`, `Symbol("d")` or
    /// `Symbol.for("k")` and its annotation (if any) is `symbol`: the record the compiler emits
    /// for it, so each use of the constant is the same symbol without a call.
    pub(crate) fn symbol_init(&mut self, d: DefId, ann: Option<TyId>) -> Option<hir::Expr> {
        let (id, desc) = match self.known_symbol(d)? {
            KnownSymbol::Own(_, desc) => {
                let name = self.global(d)?.qual_name.clone();
                let id = self.symbol_keys.own_id(d, &name);
                (id, desc)
            }
            KnownSymbol::Registered(key) => (self.symbol_keys.registered_id(&key), Some(key)),
        };
        // Interned only for a symbol constant: a program without symbols keeps its type ids.
        let sym = self.ty.intern(TyKind::Symbol);
        if ann.is_some_and(|t| t != sym) {
            return None;
        }
        let span = self.global(d)?.src.init?.span;
        let lit = |l: hir::Lit, ty| hir::Expr {
            kind: H::Lit(l),
            ty,
            span,
        };
        let args = vec![
            lit(hir::Lit::Int(velt_common::U128::new(id)), self.ty.i64),
            lit(
                hir::Lit::Str(desc.clone().unwrap_or_default()),
                self.ty.str_,
            ),
            lit(hir::Lit::Bool(desc.is_some()), self.ty.bool_),
        ];
        Some(hir::Expr {
            kind: H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::SymbolStatic),
                args,
            },
            ty: sym,
            span,
        })
    }

    /// The member name key `k` written in `module` stands for: for a computed key `[NAME]`
    /// ([`is_computed_key`]), the key name of the symbol constant `NAME` holds, or the text of a
    /// string constant; an error is reported (and `k`'s name returned) otherwise. Other names,
    /// including the well-known symbol keys (`[Symbol.iterator]`) and quoted keys (`"[x]"`), are
    /// returned unchanged.
    pub(crate) fn member_key(&mut self, module: usize, k: &ast::Ident) -> String {
        match self.resolve_key(module, k) {
            Ok(n) => {
                self.note_spelling(&n, &k.name);
                n
            }
            Err(inner) => self.bad_key(&k.name, &inner, k.span),
        }
    }

    /// The method-table key (`defs::member_key`) of a method or accessor named `k` in `module`:
    /// a computed key `[KEY]` is resolved as [`Self::member_key`] resolves a field's, so
    /// `o[KEY]`, `o[KEY]()` and `KEY in o` find it. A key that names nothing keeps its name
    /// (reported where the member is declared, [`Self::check_method_key`]).
    pub(crate) fn method_key(&self, module: usize, k: &ast::Ident, is_setter: bool) -> String {
        // `get message()` of a class extending `Error`: the override of its std-only accessor.
        if !is_setter && self.symbol_keys.is_error_message_getter(k) {
            return crate::error_message::KEY.to_string();
        }
        let name = self
            .resolve_key(module, k)
            .unwrap_or_else(|_| k.name.clone());
        crate::defs::member_key(&name, is_setter)
    }

    /// Reports a method or accessor named by a computed key `[KEY]` that names nothing (see
    /// [`Self::member_key`]).
    pub(crate) fn check_method_key(&mut self, module: usize, k: &ast::Ident) {
        self.member_key(module, k);
    }

    /// Gives every symbol constant of the program its key name, in declaration order, before
    /// any member is collected, so [`Self::resolve_key`] needs no `&mut`.
    /// std's first: the keys of std's methods the compiler calls (std/lang/hooks/keys.velt) get
    /// their descriptions' first names, which velt_common's `std_key!` spells.
    pub(crate) fn name_symbol_keys(&mut self) {
        // The app's stage of a check by units: std's keys were named in std's unit, which keeps
        // them (reading each of std's definitions again would decode it).
        let start = match self.units_stage == crate::units::Stage::App {
            true => self.unit_base as usize,
            false => 0,
        };
        for std in [true, false] {
            for i in start..self.info.len() {
                let d = DefId(i as u32);
                let Some(g) = self.global(d) else {
                    continue;
                };
                if self.modules[g.module].is_std != std {
                    continue;
                }
                if let Some(sym) = self.known_symbol(d) {
                    self.key_name(sym);
                }
            }
        }
    }

    /// [`Self::member_key`] without reporting: `Err(NAME)` for a `[NAME]` that names nothing.
    pub(crate) fn resolve_key(&self, module: usize, k: &ast::Ident) -> Result<String, String> {
        let name = k.name.as_str();
        // `[Symbol.for("key")]` written in place (the parser's name for it): the registered
        // symbol's name, as a constant holding it has, or the one `key_name` would give it: the
        // first that no other symbol has (std's private keys are named first, so a program's
        // `Symbol.for("mapAt")` is never std's `Symbol("mapAt")`).
        if let Some(key) = registered_key(name) {
            let sym = KnownSymbol::Registered(key.clone());
            if let Some(n) = self.symbol_keys.names.get(&sym) {
                return Ok(n.clone());
            }
            let mut n = 1;
            let mut name = crate::property_order::symbol_key_name(&key, n);
            while (self.symbol_keys.taken.get(&name)).is_some_and(|s| *s != sym) {
                n += 1;
                name = crate::property_order::symbol_key_name(&key, n);
            }
            return Ok(name);
        }
        let inner = match name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
            Some(inner) if is_computed_key(k) => inner,
            _ => return Ok(name.to_string()),
        };
        // A key resolves where it is written: a member an asserted literal adds to a type of
        // another module (`defined_props.rs`) keeps the literal's span.
        let module = match self.modules.get(module) {
            Some(m) if m.file != k.span.file && k.span != Span::DUMMY => (self.modules.iter())
                .position(|m| m.file == k.span.file)
                .unwrap_or(module),
            _ => module,
        };
        if let Some(key) = self.enum_key(module, inner) {
            return Ok(key);
        }
        let d = match self.lookup_item(module, inner) {
            Some(Item::Def(d)) if matches!(self.info[d.0 as usize], DefInfo::Global(_)) => d,
            _ => return Err(inner.to_string()),
        };
        if let Some(sym) = self.known_symbol(d) {
            // Every symbol constant has its name ([`Self::name_symbol_keys`]).
            return match self.symbol_keys.names.get(&sym) {
                Some(key) => Ok(key.clone()),
                None => Err(inner.to_string()),
            };
        }
        // A module `let` may hold another string by the time the key is read: never a fixed
        // member.
        match self
            .global(d)
            .filter(|g| !g.mutable)
            .and_then(|g| g.src.init)
            .and_then(literal_text)
        {
            Some(text) if !crate::reserved_key(&text) => Ok(text),
            _ => Err(inner.to_string()),
        }
    }

    pub(crate) fn bad_key(&mut self, name: &str, inner: &str, span: Span) -> String {
        self.error(
            Diagnostic::error(
                format!("`{name}` is not a member name the compiler knows: `{inner}` must be a module constant holding a symbol or a string, or an enum member"),
                span,
            )
            .with_note("Velt objects have fixed fields: a computed key names a well-known symbol (`[Symbol.iterator]`), a module constant initialized with `Symbol(\"...\")` (or a string constant as the description), `Symbol.for(\"...\")` or a string literal, or an enum member (`[Flags.SKIP]`)")
            .with_note("for keys only known at run time, use a `Map` or a `Record<string, V>`"),
        );
        name.to_string()
    }

    /// The key name of `sym`: `"\u{FFFF}Symbol(d)"` (`"\u{FFFF}Symbol()"` without a
    /// description), with ` #2`, ` #3`, … after it when another symbol with that description has
    /// the name already (`property_order::symbol_key_name`; no written key starts with U+FFFF).
    pub(crate) fn key_name(&mut self, sym: KnownSymbol) -> String {
        if let Some(n) = self.symbol_keys.names.get(&sym) {
            return n.clone();
        }
        let desc = match &sym {
            KnownSymbol::Own(_, d) => d.clone().unwrap_or_default(),
            KnownSymbol::Registered(k) => k.clone(),
        };
        let mut n = 1;
        let mut name = crate::property_order::symbol_key_name(&desc, n);
        while self.symbol_keys.taken.contains_key(&name) {
            n += 1;
            name = crate::property_order::symbol_key_name(&desc, n);
        }
        self.symbol_keys.taken.insert(name.clone(), sym.clone());
        self.symbol_keys.names.insert(sym, name.clone());
        name
    }
}

impl Ctx<'_> {
    /// Records that the source wrote key name `key` as `spelling` (`[KEY]`), if it is the first.
    pub(crate) fn note_spelling(&mut self, key: &str, spelling: &str) {
        if key != spelling {
            let spelled = &mut self.symbol_keys.spelled;
            spelled
                .entry(key.to_string())
                .or_insert_with(|| spelling.to_string());
        }
    }

    /// Member name `name` as the source writes it: `[VNODE]` for the key name of the symbol
    /// constant `VNODE` holds (`[Symbol(d)]` if no key wrote it), `[Symbol.iterator]` for a
    /// well-known symbol; `None` for a name that is not a symbol key.
    pub(crate) fn key_spelling(&self, name: &str) -> Option<String> {
        if let Some(s) = self.symbol_keys.spelled.get(name) {
            return Some(s.clone());
        }
        if name.starts_with("[Symbol.") {
            return Some(name.to_string());
        }
        self.symbol_keys
            .taken
            .contains_key(name)
            .then(|| crate::property_order::symbol_key(name))
            .flatten()
    }

    /// Member name `name` for a diagnostic: [`Self::key_spelling`] for a symbol key, else the
    /// name itself.
    pub(crate) fn shown_name(&self, name: &str) -> String {
        self.key_spelling(name).unwrap_or_else(|| name.to_string())
    }
}

/// Is `k` a computed key `[NAME]` the parser built (not a quoted key `"[NAME]"`)? Its span is
/// `NAME` alone, two bytes shorter than its name; a quoted key's spans the quotes too.
/// The key of a member name `[Symbol.for("key")]` (the parser's name for a registered symbol
/// written in place).
fn registered_key(name: &str) -> Option<String> {
    let quoted = name.strip_prefix("[Symbol.for(")?.strip_suffix(")]")?;
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

pub(crate) fn is_computed_key(k: &ast::Ident) -> bool {
    k.name.starts_with('[')
        && !k.name.starts_with("[Symbol.")
        && (k.span.hi - k.span.lo) as usize + 2 == k.name.len()
}

/// Whether a value has a member, as `KEY in o` tests it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    /// Always (a required field, a method or an accessor; a class's optional field, which
    /// TypeScript-compiled classes define).
    Yes,
    /// Never.
    No,
    /// While its optional field is present (`[KEY]?: T` in an object type or interface): not
    /// null, or for `[KEY]?: T | null` in an object type its presence flag (`true`).
    Optional(bool),
    /// While a `Record<string, V>` has the entry (a string key; tested at run time).
    Entry,
}

impl Ctx<'_> {
    /// Whether a (non-null) value of a type the program declares, `t`, has a member named
    /// `name`: a field, a method or an accessor of its object type, class (or a base class) or
    /// interface (or a parent). `None` for other types (built-in and std ones).
    pub(crate) fn declared_presence(&self, t: TyId, name: &str) -> Option<Presence> {
        self.presence_depth(t, name, 0)
    }

    fn presence_depth(&self, t: TyId, name: &str, depth: u32) -> Option<Presence> {
        if depth > 32 {
            return Some(Presence::No);
        }
        match self.ty.kind(t) {
            TyKind::Adt(d, _) => {
                let a = self.adt(*d)?;
                if a.kind != AdtKind::Anon && self.scopes[a.module].is_std {
                    return None;
                }
                if let Some(f) = a
                    .fields
                    .iter()
                    .find(|f| f.name == name && !is_private(name))
                {
                    return Some(
                        match f.optional && (a.kind != AdtKind::Class || f.declared_only) {
                            true => {
                                Presence::Optional(crate::anon::has_presence(&self.ty, a.kind, f))
                            }
                            false => Presence::Yes,
                        },
                    );
                }
                if has_instance_method(&a.methods, name) {
                    return Some(Presence::Yes);
                }
                match a.base {
                    Some(b) => self.presence_depth(b, name, depth + 1),
                    None => Some(Presence::No),
                }
            }
            TyKind::Dyn(d, _) => {
                let i = self.iface(*d)?;
                if self.scopes[i.module].is_std {
                    return None;
                }
                self.iface_presence(*d, name, depth)
            }
            _ => None,
        }
    }

    /// [`Self::declared_presence`] on interface `d`, std's too: for a std interface whose values
    /// only the program makes (`body::expr::in_std_types`).
    pub(crate) fn iface_declared_presence(&self, d: DefId, name: &str) -> Option<Presence> {
        self.iface_presence(d, name, 0)
    }

    fn iface_presence(&self, d: DefId, name: &str, depth: u32) -> Option<Presence> {
        let i = self.iface(d)?;
        if depth > 32 {
            return Some(Presence::No);
        }
        if is_private(name) {
            return Some(Presence::No);
        }
        if let Some(f) = i.fields.iter().find(|f| f.name == name) {
            return Some(match f.optional {
                true => Presence::Optional(false),
                false => Presence::Yes,
            });
        }
        if i.methods
            .iter()
            .any(|m| crate::defs::key_member_name(&m.name) == name)
        {
            return Some(Presence::Yes);
        }
        for p in &i.parents {
            match self.iface_presence(p.iface, name, depth + 1) {
                Some(Presence::No) | None => {}
                found => return found,
            }
        }
        Some(Presence::No)
    }
}

/// Is `name` an ES private name (`#x`)? A string key never names one: `"#x" in o` is false.
fn is_private(name: &str) -> bool {
    name.starts_with(velt_syntax::ast::PRIVATE_NAME_PREFIX)
}

/// Does a method table give instances a member `name`, as `"name" in o` sees it: an instance
/// method, a getter or a setter (key `set name`). Static methods are the class's, and a key
/// never matches the table's internal spellings (`"set x"`) or a `#private` name.
pub(crate) fn has_instance_method(
    methods: &FxHashMap<String, crate::defs::MethodRef>,
    name: &str,
) -> bool {
    !is_private(name)
        && methods.iter().any(|(k, m)| {
            !m.is_static && !k.starts_with("static ") && crate::defs::key_member_name(k) == name
        })
}

/// Does a class or object type with `fields` and `methods` give instances a member `name`
/// (`"name" in o`; [`has_instance_method`]), not counting base classes?
pub(crate) fn has_instance_member(
    fields: &[crate::defs::FieldInfo],
    methods: &FxHashMap<String, crate::defs::MethodRef>,
    name: &str,
) -> bool {
    (!is_private(name) && fields.iter().any(|f| f.name == name))
        || has_instance_method(methods, name)
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    KeyNames {
        names, taken, spelled, registered, given, error_message_getters,
    }
}
crate::units::codec::enums! {
    @fielded KnownSymbol {
        0 => Own(f0, f1),
        1 => Registered(f0),
    }
    @fielded SymbolOwner {
        0 => Constant(f0),
        1 => Key(f0),
    }
}

/// `SymbolOwner` is listed `@fielded`: it ends from zeros, so damaged input ends in it.
#[cfg(test)]
#[test]
fn symbol_owner_ends_on_damaged_input() {
    assert!(crate::units::codec::ends_from_zeros::<SymbolOwner>());
}
