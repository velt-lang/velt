//! Build the final `hir::Def`s for type definitions, constants and externs (function bodies are
//! already built by the body pass), and assemble the `hir::Program`.

use rustc_hash::FxHashMap;

use crate::collect::{self_type, DISPOSE};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    self, AdtDef, AdtKind, CConst, Def, DefId, EnumDef, ExternFnDef, FieldDef, GlobalDef,
    InterfaceDef, InterfaceMethodDef, VariantDef,
};
use crate::hooks;

/// In the app's stage of a build by units: std's definitions of the modules the program doesn't
/// load (`lazy_std::exists`) are absent from the program (`hir::Def::Absent`), as a build with
/// std loaded on demand has none of them; marked without reading them (reading one of std's
/// unit decodes it). Gives which are, by index.
/// TRIAL: is definition `i` on the list of `VELT_X_LEFT` (a file with one bit for each)?
pub(crate) fn left(i: usize) -> bool {
    static L: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let l = L.get_or_init(|| {
        std::env::var_os("VELT_X_LEFT").map_or(vec![], |f| std::fs::read(f).expect("the list"))
    });
    l.get(i / 8).is_some_and(|b| b >> (i % 8) & 1 == 1)
}

/// TRIAL: which definitions may be put on the list: `i kind` for each, to the file `VELT_X_ALL`.
fn say_all(cx: &mut Ctx, n: usize) {
    let Some(f) = std::env::var_os("VELT_X_ALL") else { return };
    let mut t = String::new();
    for i in 0..n {
        let Some((kind, _)) = cx.unit_sums.places.get(i) else { break };
        let walked = crate::body::lazy_std::walks(cx, DefId(i as u32));
        let (name, how) = match &cx.info[i] {
            DefInfo::Fn(f) => (f.name.clone(), "fn"),
            DefInfo::Global(g) => (g.qual_name.clone(), "global"),
            DefInfo::Adt(a) => (a.qual_name.clone(), match a.kind { AdtKind::Class => "class", AdtKind::Struct => "struct", _ => "object" }),
            DefInfo::Enum(e) => (e.qual_name.clone(), "enum"),
            DefInfo::Iface(f) => (f.qual_name.clone(), "iface"),
        };
        let loaded = crate::body::lazy_std::exists(cx, DefId(i as u32));
        t.push_str(&format!("{i} {kind} {} {how} {} {name}\n", u8::from(walked), u8::from(loaded)));
    }
    std::fs::write(f, t).expect("the list");
}

fn mark_absent(cx: &mut Ctx) -> Vec<bool> {
    if cx.units_stage != crate::units::Stage::App {
        return vec![];
    }
    let base = (cx.unit_base as usize).min(cx.defs.len());
    let absent = crate::body::lazy_std::not_there(cx, base);
    // Functions and constants only: the program's tables name types of every module (an
    // implementation's type, which lowering's scans of `Program::impls` read), and an object type of
    // one lends its name to the same shape in the program. So types stay, but in a check nothing
    // lowers (`CheckOptions::check_only`).
    let types = cx.lazy.check_only;
    let code = |i: usize| {
        use crate::units::kind;
        match cx.unit_sums.places.get(i).map(|p| p.0) {
            Some(kind::FN | kind::GLOBAL) => true,
            Some(kind::ADT | kind::ENUM) => types,
            _ => false,
        }
    };
    let mut absent: Vec<bool> = (absent.iter().enumerate())
        .map(|(i, &a)| a && code(i))
        .collect();
    for (i, a) in absent.iter_mut().enumerate() {
        *a |= left(i);
    }
    let show = std::env::var_os("VELT_UNITS_ABSENT").is_some();
    for (i, _) in absent.iter().enumerate().filter(|(_, a)| **a) {
        if show {
            // Which definition a "not definition N" of lowering's is.
            match &cx.info[i] {
                DefInfo::Fn(f) => eprintln!("velt-units: absent {i} {}", f.name),
                DefInfo::Global(g) => eprintln!("velt-units: absent {i} {}", g.qual_name),
                _ => {}
            }
        }
        cx.defs.mark_absent(i);
    }
    absent
}

/// Returns the deferred std definitions nothing reached (`hir::Program::unchecked`), whose stubs
/// it builds first (`body::lazy_std`).
pub(crate) fn build_defs(cx: &mut Ctx) -> rustc_hash::FxHashSet<DefId> {
    debug_assert!(
        cx.literal_hosts.classes.is_empty(),
        "ICE: a class's object was left without its static members"
    );
    let absent = mark_absent(cx);
    say_all(cx, absent.len());
    let mut unchecked = crate::body::lazy_std::stub_unreached(cx);
    // By units, the std functions the program doesn't reach, as lazy std leaves them.
    unchecked.extend(crate::body::lazy_std::units_stubs(cx));
    let mut memo: FxHashMap<DefId, Vec<Option<hir::Expr>>> = FxHashMap::default();
    cx.assigned_objects = crate::assigned_fields::assigned_objects(cx);
    // An object literal's slot method returning a promise that never rejects, in a group whose
    // promises may: async, so its promise has the group's layout.
    for (d, ret) in std::mem::take(&mut cx.promise_forwarders) {
        if cx.fn_info(d).throws.is_some() {
            let span = cx.fn_info(d).span;
            let never = cx.ty.never;
            crate::collect::forwarders::await_forwarded(cx, d, ret, never, span);
        }
    }
    let std_defs = match cx.units_stage {
        crate::units::Stage::App => cx.unit_base as usize,
        _ => 0,
    };
    for i in 0..cx.info.len() {
        if absent.get(i).copied().unwrap_or(false) {
            continue;
        }
        let d = DefId(i as u32);
        // std's unit's definitions were finished by std's own check (`units::finish_std`
        // finishes its functions as below), and reading one decodes it; those it left to build
        // are built here, and so are the bodies the app's check checked again (`units::glue`),
        // whose errors are the program's.
        let finished = i < std_defs && cx.defs.holds(i) && !cx.unit_glue.contains(&d);
        if finished {
            continue;
        }
        if cx.defs[i].is_some() {
            finish_fn(cx, i);
            continue;
        }
        if let Some(a) = (i < std_defs).then(|| type_not_loaded(cx, i)).flatten() {
            cx.defs[i] = Some(a);
            continue;
        }
        let def = match &cx.info[i] {
            DefInfo::Fn(_) | DefInfo::Global(_) => fixed_def(cx, i),
            DefInfo::Adt(_) => {
                let mut a = adt_def(cx, d, &mut memo);
                let made = crate::body::lazy_std::exists(cx, d)
                    && !crate::body::lazy_std::never_made(cx, d);
                if a.kind == hir::AdtKind::Class && !made {
                    without_values(&mut a);
                }
                Some(Def::Adt(a))
            }
            DefInfo::Enum(_) => Some(Def::Enum(enum_def(cx, d))),
            DefInfo::Iface(_) => Some(Def::Interface(iface_def(cx, d))),
        };
        cx.defs[i] = def;
    }
    crate::collect::host_sig::same_imports(cx);
    unchecked
}

/// Give function definition `i` (a body's) the error type its calls take: what the function
/// throws, but none for a synchronous forwarder in a promise group, and a generator's declared
/// result carries it as `E`. std's unit's functions are finished by std's own check
/// (`units::finish_std`), whose groups hold std's methods alone.
pub(crate) fn finish_fn(cx: &mut Ctx, i: usize) {
    let d = DefId(i as u32);
    let mut throws = cx.try_fn(d).and_then(|f| f.throws);
    // A synchronous forwarder to an async method: its group's errors reject the promise
    // it returns, they are not thrown by the call (throws/groups.rs `Group::promise`).
    if cx.try_fn(d).is_some_and(|f| !f.is_async) && cx.throw_groups().in_promise_group(d) {
        crate::collect::forwarders::widen_forwarded(cx, d, throws);
        throws = None;
    } else if crate::collect::forwarders::forwards_promise(cx, d) {
        throws = None;
    }
    let gen_ret = match &cx.defs[i] {
        Some(Def::Fn(f)) if f.is_generator => Some(f.ret),
        _ => None,
    };
    let gen_ret = gen_ret.map(|r| {
        let e = throws.unwrap_or(cx.ty.never);
        cx.with_generator_error(r, e)
    });
    if let Some(Def::Fn(f)) = &mut cx.defs[i] {
        f.throws = throws;
        if let Some(r) = gen_ret {
            f.ret = r;
        }
    }
}

/// Class `a`, one of std's modules the program doesn't load (`mark_absent`) or one nothing makes
/// (`lazy_std::never_made`), stays a type for the tables that name it, but no value is of it: no subclass of another class, whose objects'
/// dispatch would otherwise call its methods, which are absent.
fn without_values(a: &mut AdtDef) {
    a.absent = true;
    a.base = None;
    a.inherited_inits.clear();
    a.accessors.clear();
    a.vtable.clear();
    (a.ctor, a.dispose) = (None, None);
    (a.to_string, a.to_json, a.inspect) = (None, None, None);
}

/// The classes lowering makes values of by itself, also where the program doesn't load their module
/// (velt_vir `class_named`): built with their fields.
const MADE_BY_LOWERING: [&str; 4] = [
    velt_common::std_item!(prelude_iter, "Generator"),
    velt_common::std_item!(prelude_async_generator, "AsyncGenerator"),
    concat!(velt_common::std_module!(lang_proxy), "/array::ArrayMethod"),
    velt_common::std_hook!(array_method),
];

/// What stands for definition `i` of std's unit where that is a class of a module the program doesn't
/// load: [`without_values`], and without its fields, which nothing asks of a type no value has. Its
/// name, by which it is found, is all that is read of its record: the program names a few of the
/// hundreds there are, and to build each from its whole record cost more than those it has.
fn type_not_loaded(cx: &Ctx, i: usize) -> Option<Def> {
    let (kind, _) = cx.unit_sums.places.get(i)?;
    if kind != crate::units::kind::ADT && kind != crate::units::kind::IFACE
        || crate::body::lazy_std::exists(cx, DefId(i as u32))
    {
        return None;
    }
    if kind == crate::units::kind::IFACE {
        let (name, generics) = cx.info.iface_head(i)?;
        return Some(Def::Interface(InterfaceDef {
            name: crate::iface_names::in_program(cx, DefId(i as u32), &name),
            generics: generics as u32,
            fields: vec![],
            methods: vec![],
            span: velt_common::Span::DUMMY,
        }));
    }
    let head = cx.info.adt_head(i)?;
    if head.kind != AdtKind::Class || MADE_BY_LOWERING.contains(&head.qual_name.as_str()) {
        return None;
    }
    Some(Def::Adt(AdtDef {
        name: head.qual_name,
        kind: head.kind,
        generics: head.generics as u32,
        fields: vec![],
        is_copy: false,
        declared_struct: false,
        c_struct: false,
        c_type: false,
        absent: true,
        private_fields: false,
        opaque: false,
        base: None,
        inherited_inits: vec![],
        ctor: None,
        dispose: None,
        to_string: None,
        to_json: None,
        inspect: None,
        accessors: vec![],
        vtable: vec![],
        span: velt_common::Span::DUMMY,
    }))
}

/// The definition of declared function or constant `i` that has no body (`None` for one without
/// a value), which depends on its record alone: std's unit keeps it built (`units::finish_std`),
/// so a check by units doesn't decode the record.
pub(crate) fn fixed_def(cx: &Ctx, i: usize) -> Option<Def> {
    match &cx.info[i] {
        DefInfo::Fn(f) => Some(Def::ExternFn(ExternFnDef {
            // A decorator's is qualified, as a function's: the name lowering finds the
            // decorators the compiler acts on by (hir_encodings.md "Decorators").
            name: match crate::decorators::decl_of(f) {
                Some(_) => format!("{}::{}", cx.modules[f.module].path, f.name),
                None => f.name.clone(),
            },
            symbol: f.name.clone(),
            params: f.params.iter().map(|p| p.ty).collect(),
            ret: f.ret,
            is_async: f.is_async,
            host: f.host.clone(),
            c: f.c.clone(),
            is_decorator: crate::decorators::decl_of(f).is_some(),
            span: f.span,
        })),
        DefInfo::Global(g) => g.init.clone().map(|init| {
            Def::Global(GlobalDef {
                name: g.qual_name.clone(),
                ty: g.ty,
                init,
                span: g.span,
                is_slot: false,
                c_const: g.c_const.map(|ty| CConst { ty, value: None }),
                c_global: g.c_global.clone(),
                weak: g.weak,
            })
        }),
        _ => None,
    }
}

/// The `hir::InterfaceDef` of interface `d` (fields become getter slots after the methods, and
/// setter slots after those when the program writes through `d`, `crate::iface_writes`).
fn iface_def(cx: &mut Ctx, d: DefId) -> InterfaceDef {
    let Slots {
        promise,
        methods: throws,
        setters,
        accessors,
    } = slots(cx, d);
    let hidden = cx.hidden_keys();
    // A method written as a property: one setter per method, after the field setters, which
    // are placeholders (`<unset f>`, never called) while no field is written
    // (`iface_method_writes`).
    let method_setters = cx.methods_written(d);
    let placeholders = method_setters && setters.is_empty();
    let nf = cx.iface(d).map_or(0, |i| i.fields.len());
    let (getter_throws, setter_throws) = accessors.split_at(nf);
    let i = cx.iface(d).expect("ICE: interface info");
    InterfaceDef {
        name: crate::iface_names::in_program(cx, d, &i.qual_name),
        generics: i.generics.len() as u32,
        fields: i
            .fields
            .iter()
            .map(|f| FieldDef {
                name: f.name.clone(),
                ty: f.ty,
                default: None,
                optional: f.optional,
                private: false,
                presence: false,
                hidden: hidden.contains(&f.name),
                cell: false,
                weak: false,
                declared_only: false,
            })
            .collect(),
        methods: i
            .methods
            .iter()
            .zip(promise)
            .zip(throws)
            .map(|((m, promise), throws)| InterfaceMethodDef {
                name: m.name.clone(),
                default: m.default,
                promise,
                throws,
            })
            .chain(
                i.fields
                    .iter()
                    .zip(getter_throws)
                    .map(|(f, t)| InterfaceMethodDef {
                        name: format!("<{}>", f.name),
                        default: None,
                        promise: false,
                        throws: *t,
                    }),
            )
            .chain(
                setters
                    .iter()
                    .zip(setter_throws)
                    .map(|(&k, t)| InterfaceMethodDef {
                        name: format!("<set {}>", i.fields[k].name),
                        default: None,
                        promise: false,
                        throws: *t,
                    }),
            )
            .chain(
                (i.fields.iter().filter(|_| placeholders)).map(|f| InterfaceMethodDef {
                    name: format!("<unset {}>", f.name),
                    default: None,
                    promise: false,
                    throws: None,
                }),
            )
            .chain(
                (i.methods.iter().filter(|_| method_setters)).map(|m| InterfaceMethodDef {
                    name: format!("<set {}()>", m.name),
                    default: None,
                    promise: false,
                    throws: None,
                }),
            )
            .collect(),
        span: i.span,
    }
}

/// Reports what [`build_defs`] would report of the program's interfaces, making no definition: the
/// slots whose implementations disagree about their errors ([`slot_throws`]). In its order.
pub(crate) fn check_slots(cx: &mut Ctx) {
    // The groups report too, where they are first asked for.
    cx.throw_groups();
    // Of the unit's by its list: reading a definition decodes it.
    let other = |cx: &Ctx, i: usize| {
        let place = (i < cx.unit_base as usize).then(|| cx.unit_sums.places.get(i));
        (place.flatten()).is_some_and(|(kind, _)| kind != crate::units::kind::IFACE)
    };
    for i in 0..cx.info.len() {
        let d = DefId(i as u32);
        let skipped = other(cx, i) || cx.defs.holds(i) || !crate::body::lazy_std::exists(cx, d);
        if !skipped && cx.iface(d).is_some() {
            slots(cx, d);
        }
    }
}

/// How many errors making a program reported in the places a check that makes none looks at too
/// ([`check_slots`]). A debug compiler compares them with all that making it reported
/// (`program::build_checked`).
pub(crate) mod known_reports {
    use crate::ctx::Ctx;

    thread_local! {
        static COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn begin() {
        COUNT.set(0);
    }

    pub(crate) fn count() -> usize {
        COUNT.get()
    }

    /// Runs `f`, one of those places, and counts what it reports.
    pub(crate) fn counted<'m, T>(cx: &mut Ctx<'m>, f: impl FnOnce(&mut Ctx<'m>) -> T) -> T {
        let before = cx.diags.len();
        let out = f(cx);
        COUNT.set(COUNT.get() + cx.diags.len() - before);
        out
    }
}

/// What the slots of an interface throw ([`slots`]).
struct Slots {
    /// Per method: does its dispatch group reject a promise with its errors?
    promise: Vec<bool>,
    methods: Vec<Option<hir::TyId>>,
    setters: Vec<usize>,
    /// The fields' getters, then the setters.
    accessors: Vec<Option<hir::TyId>>,
}

fn slots(cx: &mut Ctx, d: DefId) -> Slots {
    cx.throw_groups();
    known_reports::counted(cx, |cx| slots_of(cx, d))
}

fn slots_of(cx: &mut Ctx, d: DefId) -> Slots {
    let n = cx.iface(d).map_or(0, |i| i.methods.len());
    // The dispatch group's flag, not the method's own return type: one implementation may
    // serve slots of several interfaces, which then share an error convention.
    let promise: Vec<bool> = (0..n as u32)
        .map(|s| {
            let g = cx.throw_groups();
            g.slot_group(d, s).is_some_and(|g2| g.list[g2].promise)
        })
        .collect();
    let methods: Vec<Option<hir::TyId>> = (0..n as u32)
        .zip(&promise)
        .map(|(s, p)| if *p { None } else { slot_throws(cx, d, s) })
        .collect();
    let setters = match cx.iface_written(d) {
        true => cx.setter_fields(d),
        false => vec![],
    };
    // A field's getter and setter slots throw what their implementations' accessors throw, as
    // a method's slot does (`get v() { throw … }`, `set v(x) { throw … }`): a write or read
    // through the interface then takes the error (#4000).
    let nf = cx.iface(d).map_or(0, |i| i.fields.len());
    let accessors = (n..n + nf + setters.len())
        .map(|s| slot_throws(cx, d, s as u32))
        .collect();
    Slots {
        promise,
        methods,
        setters,
        accessors,
    }
}

/// What a call through slot `s` of interface `d` throws, in the interface's terms: its `throws`
/// clause, else the error type its dispatch group inferred (which mentions no type parameters).
fn slot_throws(cx: &mut Ctx, d: DefId, s: u32) -> Option<hir::TyId> {
    if let Some(t) = crate::throws::slot_clause(cx, d, s) {
        return cx.canon_error(t);
    }
    match crate::throws::foreign_bound_slot(cx, d, s) {
        Some(Ok(t)) => return t,
        Some(Err(errors)) => {
            disagreeing_impls(cx, d, s, &errors);
            return None;
        }
        None => {}
    }
    let g = cx.throw_groups();
    let m = g
        .slot_group(d, s)
        .and_then(|g2| g.list[g2].members.first().copied())?;
    cx.fn_info(m).throws.filter(|t| !cx.mentions_params(*t))
}

/// Field defaults of a class incl. inherited ones (base defaults with the base's type args).
fn field_defaults(
    cx: &mut Ctx,
    d: DefId,
    memo: &mut FxHashMap<DefId, Vec<Option<hir::Expr>>>,
) -> Vec<Option<hir::Expr>> {
    if let Some(v) = memo.get(&d) {
        return v.clone();
    }
    let a = cx.adt(d).expect("ICE: adt");
    let (start, base) = (a.own_fields_start, a.base);
    let (anon, fields) = (a.kind == hir::AdtKind::Anon, a.fields[start..].to_vec());
    let mut own: Vec<Option<hir::Expr>> = vec![];
    for f in fields {
        // `q?: any` of an object type (`anon::new_anon_def`), in a program with dynamic values.
        let left_out = anon && f.optional && f.default.is_none() && cx.dynamic(f.ty).is_some();
        own.push(match left_out && cx.any.is_some_and(|a| a.imp.is_some()) {
            true => cx.dynamic_undefined(f.ty, f.span),
            false => f.default,
        });
    }
    let mut out = vec![];
    if let Some((bd, bargs)) = base.and_then(|b| cx.class_of(b)) {
        for mut e in field_defaults(cx, bd, memo).into_iter().take(start) {
            if let Some(e) = &mut e {
                crate::visit::map_expr_types(e, &mut |t| cx.subst(t, &bargs));
            }
            out.push(e);
        }
    }
    out.resize(start, None);
    out.extend(own);
    memo.insert(d, out.clone());
    out
}

/// `AdtDef::inherited_inits` of class `d`: its base classes' (with the base's type args), then
/// its own (`AdtInfo::redefined`).
fn inherited_inits(cx: &mut Ctx, d: DefId) -> (Vec<hir::FieldInit>, u32) {
    let a = cx.adt(d).expect("ICE: adt");
    let (base, own) = (a.base, a.redefined.clone());
    let (mut out, depth) = match base.and_then(|b| cx.class_of(b)) {
        Some((bd, bargs)) => {
            let (mut inits, depth) = inherited_inits(cx, bd);
            for i in &mut inits {
                crate::visit::map_expr_types(&mut i.init, &mut |t| cx.subst(t, &bargs));
            }
            (inits, depth + 1)
        }
        None => (vec![], 0),
    };
    out.extend(own.into_iter().filter_map(|r| {
        Some(hir::FieldInit {
            field: r.field as u32,
            depth,
            at: r.at as u32,
            init: r.init?,
        })
    }));
    (out, depth)
}

fn adt_def(cx: &mut Ctx, d: DefId, memo: &mut FxHashMap<DefId, Vec<Option<hir::Expr>>>) -> AdtDef {
    let defaults = field_defaults(cx, d, memo);
    let inherited_inits = inherited_inits(cx, d).0;
    let hidden = cx.hidden_keys();
    let a = cx.adt(d).expect("ICE: adt");
    let n = a.generics.len();
    let private_fields = a
        .fields
        .iter()
        .any(|f| f.private_to.is_some() && !cx.plain_private(f.private_to, &f.name));
    let opaque = a.fields.iter().any(|f| {
        f.private_to.is_some_and(|o| cx.keeps_handles(o))
            && !cx.plain_private(f.private_to, &f.name)
    });
    let fields = a
        .fields
        .iter()
        .zip(defaults)
        .enumerate()
        .map(|(i, (f, default))| FieldDef {
            name: f.name.clone(),
            ty: f.ty,
            default,
            optional: f.optional,
            private: f.private_to.is_some(),
            presence: crate::anon::has_presence(&cx.ty, a.kind, f),
            hidden: hidden.contains(&f.name),
            cell: cx.cell_field(d, i),
            weak: f.weak,
            declared_only: f.declared_only && a.kind == AdtKind::Class,
        })
        .collect();
    let declared_struct = a.kind == AdtKind::Struct && a.decl.is_some() && !cx.place_struct(d);
    let c_struct = a.c_struct;
    let c_type = a.c_type;
    let (name, kind, base, ctor, vtable, span) = (
        a.qual_name.clone(),
        a.kind,
        a.base,
        a.ctor,
        a.vtable.clone(),
        a.span,
    );
    let st = self_type(cx, d, n);
    let self_args: Vec<hir::TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
    let dispose = match crate::collect::lookup_method(cx, d, &self_args, DISPOSE) {
        Some(f @ crate::collect::Found::Class { .. }) if !f.is_static() => Some(f.def()),
        _ => None,
    };
    let to_string = hooks::final_hook(cx, d, &self_args, hooks::TO_STRING).map(|h| h.0);
    let to_json = hooks::final_hook(cx, d, &self_args, hooks::TO_JSON).map(|h| h.0);
    let inspect = hooks::final_hook(cx, d, &self_args, hooks::INSPECT).map(|h| h.0);
    let accessors = crate::shown_accessors::shown_accessors(cx, d);
    AdtDef {
        name,
        kind,
        generics: n as u32,
        fields,
        is_copy: cx.is_copy(st),
        declared_struct,
        c_struct,
        c_type,
        absent: false,
        private_fields,
        opaque,
        base,
        inherited_inits,
        ctor,
        dispose,
        to_string,
        to_json,
        inspect,
        accessors,
        vtable,
        span,
    }
}

/// The definitions of classes, records and unions made after [`build_defs`] (definitions from
/// `from` on): a check by units walks std's code for the hooks it demands
/// (`body::lazy_std::hooks_demanded`) once the definitions are built, and the types it solves
/// there intern records (a C function's `Out<T>` parameter is a `{ value: T }`), which then had
/// no definition (#4699). The walks after it intern records too (the types a program holds as
/// `any`, with their arguments: #4883), and unions: a held type's alias or intersection reduced
/// at its callers' type arguments (an object view's check, `view_refusal`, after
/// [`build_late_enums`]). Building a definition may intern more: it runs until none is left
/// without one.
pub(crate) fn build_late_adts(cx: &mut Ctx, from: usize) {
    let mut memo: FxHashMap<DefId, Vec<Option<hir::Expr>>> = FxHashMap::default();
    let mut i = from;
    while i < cx.info.len() {
        if cx.defs[i].is_none() {
            let d = DefId(i as u32);
            match cx.info[i] {
                DefInfo::Adt(_) => cx.defs[i] = Some(Def::Adt(adt_def(cx, d, &mut memo))),
                DefInfo::Enum(_) => cx.defs[i] = Some(Def::Enum(enum_def(cx, d))),
                _ => {}
            }
        }
        i += 1;
    }
}

/// The fields of the object types made after `readonly::erase` (from `from` on) as it leaves those of
/// the others: a field of an interface with fields alone is of that object type. Lowering finds a
/// shape by such types (`hir::Program::anon_shapes`).
pub(crate) fn erase_late_adts(cx: &mut Ctx, from: usize) {
    for i in from..cx.info.len() {
        let Some(Def::Adt(a)) = &cx.defs[i] else {
            continue;
        };
        let types: Vec<hir::TyId> = a.fields.iter().map(|f| f.ty).collect();
        let types: Vec<hir::TyId> = types.into_iter().map(|t| cx.erase_type(t)).collect();
        if let Some(Def::Adt(a)) = &mut cx.defs[i] {
            (a.fields.iter_mut().zip(types)).for_each(|(f, t)| f.ty = t);
        }
    }
}

/// The definitions of union enums made after [`build_defs`]: `readonly::erase` solves the types
/// of the program, and a union first written with an unsolved member (a field read narrowed to
/// `number | (() => number)`, whose function type's errors were a variable) is interned there,
/// before it erases the definitions.
pub(crate) fn build_late_enums(cx: &mut Ctx) {
    // `holds`: an entry of std's unit is not decoded to tell.
    for i in 0..cx.info.len() {
        if !cx.defs.holds(i) && matches!(cx.info[i], DefInfo::Enum(_)) {
            let d = DefId(i as u32);
            cx.defs[i] = Some(Def::Enum(enum_def(cx, d)));
        }
    }
}

fn enum_def(cx: &mut Ctx, d: DefId) -> EnumDef {
    let e = cx.enum_info(d).expect("ICE: enum");
    let n = e.generics.len();
    let (name, span) = (e.qual_name.clone(), e.span);
    let e_union = e.is_union;
    let mut variants: Vec<VariantDef> = e
        .variants
        .iter()
        .map(|v| VariantDef {
            name: v.name.clone(),
            payload: v.payload.clone(),
            discriminant: v.discriminant,
            str_value: v.str_value.clone(),
        })
        .collect();
    // A union a view is made of holds it in one more variant (`crate::union_views`).
    if let Some((v, iface)) = cx.union_view_variant(d) {
        variants.push(VariantDef {
            name: crate::union_views::VIEW_VARIANT.to_string(),
            payload: vec![iface],
            discriminant: v as i64,
            str_value: None,
        });
    }
    let st = self_type(cx, d, n);
    EnumDef {
        name,
        generics: n as u32,
        variants,
        is_copy: cx.is_copy(st),
        is_union: e_union,
        span,
    }
}

/// `throws::foreign_bound_slot` found implementations of slot `s` of `d` (no `throws` clause)
/// that throw different errors, each fixed by another interface's clause.
fn disagreeing_impls(cx: &mut Ctx, d: DefId, s: u32, errors: &[(DefId, Option<hir::TyId>)]) {
    let Some(i) = cx.iface(d) else { return };
    let Some(m) = i.methods.get(s as usize) else {
        return;
    };
    let (name, span) = (format!("{}.{}", i.name, m.name), m.span);
    let mut d = velt_common::Diagnostic::error(
        format!("the implementations of `{name}` throw different errors"),
        span,
    );
    for (f, t) in errors {
        let what = match t {
            Some(t) => format!("throws `{}`", cx.display(*t)),
            None => "throws nothing".to_string(),
        };
        let at = cx.fn_info(*f).span;
        d = d.with_label(at, format!("`{}` {what}", cx.fn_info(*f).name));
    }
    cx.error(d.with_note(format!(
        "`{name}` declares no `throws`, and these methods also implement a method whose `throws` \
         clause fixes their error type, so a call through `{name}` has no single error type: \
         make them throw the same type, or give the method its own name"
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::Span;

    /// A union interned after the definitions are built (a held type reduced at its callers'
    /// type arguments in an object view's check) gets its definition from the last pass over
    /// late definitions, as a record does: the program has no definition left unfilled.
    #[test]
    fn a_union_interned_after_the_definitions_are_built_gets_its_definition() {
        let mut cx = Ctx::new(&[], 0);
        let from = cx.info.len();
        let (str_, f64_) = (cx.ty.str_, cx.ty.f64);
        let u = cx.union_of(&[str_, f64_], false, Span::DUMMY);
        let (d, _) = cx.union_def(u).expect("a union type");
        assert!(d.0 as usize >= from && cx.defs[d.0 as usize].is_none());
        build_late_adts(&mut cx, from);
        match &cx.defs[d.0 as usize] {
            Some(Def::Enum(e)) => assert_eq!(e.variants.len(), 2),
            _ => panic!("the late union has no enum definition"),
        }
    }
}
