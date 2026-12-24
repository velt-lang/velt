//! Names the parser gives to constructs it writes as ordinary syntax (re-exported by `ast`).

/// `import.meta`: the parser reads it as this name, and adds a module constant of that name (not
/// one a program can write), `new __ImportMeta("", "", false, "")` ([`IMPORT_META_CLASS`]),
/// whose arguments the driver, which knows the module's file and whether it is the program's
/// root, fills in: the directory, the path, whether it is the root, and the `file:` URL.
pub const IMPORT_META: &str = "import.meta";

/// The fields of `import.meta`, in Node's order: the module's directory, its path, whether it is
/// the program's entry module, the function that resolves a specifier against it, and its
/// `file:` URL (Node's `import.meta.dirname`, `filename`, `main`, `resolve` and `url`).
pub const IMPORT_META_FIELDS: [&str; 5] = ["dirname", "filename", "main", "resolve", "url"];

/// The local name of the class `import.meta` is an instance of: the parser imports
/// `ImportMeta` from [`IMPORT_META_MODULE`] under it into a module that mentions `import.meta`.
pub const IMPORT_META_CLASS: &str = "__ImportMeta";

/// The std module that exports the class of `import.meta`.
pub const IMPORT_META_MODULE: &str = velt_common::std_specifier!(lang_import_meta);

/// The local name of the class a `using` declaration's cleanup throws when the block it leaves
/// threw too: the parser imports `SuppressedError` from [`SUPPRESSED_ERROR_MODULE`] under it
/// into a module outside std that has a `using` or `await using` declaration.
pub const SUPPRESSED_ERROR_CLASS: &str = "__SuppressedError";

/// The std module that exports `SuppressedError`.
pub const SUPPRESSED_ERROR_MODULE: &str = velt_common::std_specifier!(lang_suppressed_error);

/// The local name of the function an async C function's call goes through (`declare c("lib")
/// async function`, #2187 step 6): the parser imports `nativeCall` from [`NATIVE_CALL_MODULE`]
/// under it into a module that declares one, and sema writes the function as a call of it.
pub const NATIVE_CALL_FN: &str = "__nativeCall";

/// The local name of `nativeThreads` (#2187 step 6b), imported with [`NATIVE_CALL_FN`] from
/// [`NATIVE_CALL_MODULE`]: the most threads the library's pool runs as the manifests set it, which
/// sema passes to `nativeCall`.
pub const NATIVE_THREADS_FN: &str = "__nativeThreads";

/// The std module that exports `nativeCall`.
pub const NATIVE_CALL_MODULE: &str = velt_common::std_specifier!(ffi_native_call);

/// The local name of the function a call of an async C function with a `Completion<R>` goes
/// through (#2187 step 6): the parser imports `nativeComplete` from [`NATIVE_COMPLETE_MODULE`]
/// under it into a module that declares one, and sema writes the function as a call of it.
pub const NATIVE_COMPLETE_FN: &str = "__nativeComplete";

/// The local name of the type such a function returns (`CompletionPromise<R>`, a promise that
/// rejects with an `IoError`), imported with [`NATIVE_COMPLETE_FN`].
pub const COMPLETION_PROMISE: &str = "__CompletionPromise";

/// The std module that exports `nativeComplete` and `CompletionPromise`.
pub const NATIVE_COMPLETE_MODULE: &str = velt_common::std_specifier!(ffi_native_complete);

/// How an async C function holds an argument for the call (#2187 step 6): what C keeps is moved
/// into the call. A parameter whose type is written `ty` (`Lease<T>`, `ffi.Lease<T>`) is bound
/// first to `hold(p)`, the function `name` of `module` imported as `local`, and the closure that
/// runs on the library's pool passes the held value's `field`, then gives what C returned through
/// the held value's method `release` (`held.release(r)`, returning `r`), which lets go of it
/// before the pool wakes the task (velt_sema `collect/c_async.rs`).
pub struct CallHold {
    pub ty: &'static str,
    pub local: &'static str,
    pub name: &'static str,
    pub module: &'static str,
    pub field: &'static str,
    pub release: &'static str,
}

/// The arguments async C functions hold, one row per written parameter type.
pub const CALL_HOLDS: &[CallHold] = &[
    CallHold {
        ty: "Lease",
        local: "__holdLease",
        name: "holdLease",
        module: velt_common::std_specifier!(ffi_held_lease),
        field: "lease",
        release: "done",
    },
    CallHold {
        ty: "ReadonlyLease",
        local: "__holdReadonlyLease",
        name: "holdReadonlyLease",
        module: velt_common::std_specifier!(ffi_held_lease),
        field: "readonlyLease",
        release: "done",
    },
];

/// The row of [`CALL_HOLDS`] of a parameter written with type `t`, by the type's name (sema
/// checks the type the name means: a look-alike fails to type-check against the hold).
pub fn call_hold(t: &crate::ast::TypeExpr) -> Option<&'static CallHold> {
    match &t.kind {
        crate::ast::TypeExprKind::Named { path, .. } => {
            let name = path.last()?.name.as_str();
            CALL_HOLDS.iter().find(|h| h.ty == name)
        }
        _ => None,
    }
}

/// The local name of velt/ffi's `HeldPtr<T>`, the type of a pointer parameter of an async C
/// function's wrapper that takes handles (#4977, velt_sema `collect/c_async.rs`): the parser
/// imports it from [`HELD_PTR_MODULE`] into a module that declares an async C function with a
/// parameter [`held_ptr_param`] finds.
pub const HELD_PTR_CLASS: &str = "__HeldPtr";

/// The std module that exports `HeldPtr`.
pub const HELD_PTR_MODULE: &str = velt_common::std_specifier!(ffi_held_ptr);

/// The pointee of a parameter written `t`, when it is written `Ptr<T>` (`ffi.Ptr<T>`), and
/// whether it is written `Ptr<T> | null`: the parameters an async C function's call may be given
/// a `NativeHandle<T>` for (#4977). By the type's name, as [`call_hold`]: sema checks the type the
/// name means.
pub fn held_ptr_param(t: &crate::ast::TypeExpr) -> Option<(&crate::ast::TypeExpr, bool)> {
    use crate::ast::TypeExprKind as K;
    fn ptr(t: &crate::ast::TypeExpr) -> Option<&crate::ast::TypeExpr> {
        match &t.kind {
            crate::ast::TypeExprKind::Named { path, args }
                if args.len() == 1 && path.last()?.name == "Ptr" =>
            {
                args.first()
            }
            _ => None,
        }
    }
    match &t.kind {
        K::Union(ts) if ts.len() == 2 => match (&ts[0].kind, &ts[1].kind) {
            (_, K::Null) => ptr(&ts[0]).map(|p| (p, true)),
            (K::Null, _) => ptr(&ts[1]).map(|p| (p, true)),
            _ => None,
        },
        _ => ptr(t).map(|p| (p, false)),
    }
}

/// The prelude function an object-literal property with a computed key known only at run time
/// is written as a spread of: `{ [k]: v }` is `{ ...computedKey(k, v) }` (a one-entry
/// `Record<string, V>`). The callee's span is the bracketed key, which tells it from a written
/// call.
pub const COMPUTED_KEY_FN: &str = velt_common::std_hook!(computed_key);

/// The error on a getter or setter in an object literal whose key is known only at run time
/// (`get [key]() { … }`), and its note.
pub const RUN_TIME_ACCESSOR: &str =
    "a getter or setter in an object literal needs a key the compiler knows";
/// The note of [`RUN_TIME_ACCESSOR`].
pub const RUN_TIME_ACCESSOR_NOTE: &str = "it knows a name, a module constant holding a string or a symbol (`[KEY]`) and an enum member; for a key known only at run time, make the object with `new Proxy({} as Record<string, any>, { get, set })`";

/// The prelude function a getter in an object literal is written as a call of: `{ get v() {
/// body } }` is `{ v: objectGet(() => { body }) }`, the getter as an arrow (its span starts
/// at the name, as a method's does). The callee's span is the `get` keyword, which tells it
/// from a written call. Sema reads it where the literal implements an interface.
pub const OBJECT_GET_FN: &str = velt_common::std_hook!(object_get);

/// [`OBJECT_GET_FN`] for a setter: `{ set v(x) { body } }` is `{ v: objectSet((x) => { body
/// }) }`, the callee's span being the `set` keyword.
pub const OBJECT_SET_FN: &str = velt_common::std_hook!(object_set);

/// The parameter the parser puts in front of the parameters of an object-literal method whose
/// body uses `this` (outside the functions and classes declared in it): `{ m(x) { return
/// this.n + x; } }` is `{ m: (this, x) => { ... } }`. The same goes for getters, setters,
/// generator methods and `function` expressions that are a property's value. No written
/// parameter can have this name (it is a keyword), and the parameter's span is empty, at the
/// start of the method. Sema passes the object the method is called on as this parameter where
/// it knows the literal's type, and reports `this` elsewhere.
pub const METHOD_THIS: &str = "this";

/// Is `name` the [`METHOD_THIS`] parameter the parser added?
pub fn is_method_this(name: &crate::ast::Ident) -> bool {
    name.name == METHOD_THIS && name.span.lo == name.span.hi
}

/// Member name of the computed key `[Symbol.dispose]` (a method declaration
/// `[Symbol.dispose]() {}` or an access `x[Symbol.dispose]`): an `Ident` with this exact
/// name. No plain identifier can collide with it.
pub const SYMBOL_DISPOSE: &str = "[Symbol.dispose]";

/// Member name of the computed key `[Symbol.asyncDispose]` (see [`SYMBOL_DISPOSE`]).
pub const SYMBOL_ASYNC_DISPOSE: &str = "[Symbol.asyncDispose]";

/// Member name of the computed key `[Symbol.iterator]` (see [`SYMBOL_DISPOSE`]).
pub const SYMBOL_ITERATOR: &str = "[Symbol.iterator]";

/// Member name of the computed key `[Symbol.asyncIterator]` (see [`SYMBOL_DISPOSE`]).
pub const SYMBOL_ASYNC_ITERATOR: &str = "[Symbol.asyncIterator]";

/// JavaScript's well-known symbols (`Symbol.<name>`), which name members as `[Symbol.<name>]`.
pub const JS_WELL_KNOWN_SYMBOLS: [&str; 15] = [
    "asyncDispose",
    "asyncIterator",
    "dispose",
    "hasInstance",
    "isConcatSpreadable",
    "iterator",
    "match",
    "matchAll",
    "replace",
    "search",
    "species",
    "split",
    "toPrimitive",
    "toStringTag",
    "unscopables",
];

/// Velt's operator symbols (`[Symbol.add](other)` is the method `a + b` calls; design
/// operators.md), in the order std/lang/symbol numbers them after [`JS_WELL_KNOWN_SYMBOLS`]: the
/// twelve binary operators, the two unary ones, the twelve compound assignments and the two
/// index operations.
pub const OPERATOR_SYMBOLS: [&str; 28] = [
    "add",
    "sub",
    "mul",
    "div",
    "rem",
    "pow",
    "bitAnd",
    "bitOr",
    "bitXor",
    "shl",
    "shr",
    "ushr",
    "neg",
    "bitNot",
    "addAssign",
    "subAssign",
    "mulAssign",
    "divAssign",
    "remAssign",
    "powAssign",
    "bitAndAssign",
    "bitOrAssign",
    "bitXorAssign",
    "shlAssign",
    "shrAssign",
    "ushrAssign",
    "index",
    "setIndex",
];

/// Is `Symbol.<name>` a well-known symbol: JavaScript's or one of Velt's operator symbols?
pub fn is_well_known_symbol(name: &str) -> bool {
    JS_WELL_KNOWN_SYMBOLS.contains(&name) || OPERATOR_SYMBOLS.contains(&name)
}

/// What a decorator that is not compile-time reports, in the parser and in sema.
pub const TC39_NOT_SUPPORTED: &str = "TC39 run-time decorators are not supported yet (#2204)";
