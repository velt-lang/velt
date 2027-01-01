//! The JSX runtime of a module (docs/internals/contracts/jsx.md "Required exports"): its factory
//! functions and `JSX` types, looked up once per module (`Ctx::jsx`). A runtime that
//! lacks a required export is reported once, at the first JSX of the module; its JSX is then
//! skipped.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::write::Writer;
use crate::body::FnCx;
use crate::collect::export_of;
use crate::ctx::{Ctx, Item};
use crate::hir::{AdtKind, DefId, ExprKind as H, Lit, LitValue, TyId, TyKind};
use crate::resolve::TyEnv;

/// The SSR precompile exports (docs/internals/contracts/jsx.md "SSR precompile"); a runtime has all
/// of them or the precompile lowering is not used.
#[derive(Clone, Copy)]
pub(crate) struct Precompile {
    pub template: DefId,
    pub escape: DefId,
    /// `jsxEscapeString(s)` (optional): `jsxEscape` of a `string`, without the `Text` union.
    pub escape_string: Option<DefId>,
    pub attr: DefId,
    /// `jsxTemplateString(html)` (optional): a template without slots, one string and no arrays.
    pub template_string: Option<DefId>,
    /// `jsxList(items)` (optional): the markup of a list of rows (`list_fold`).
    pub list: Option<DefId>,
    /// `JSX.Text`: what `jsxEscape` writes into the template string.
    pub text: TyId,
    /// What a slot is passed as: `JSX.Element` for the provider contract, the element type of
    /// `jsxTemplate`'s `slots` parameter for an automatic runtime.
    pub slot: TyId,
    /// An automatic runtime's precompile (docs/internals/contracts/jsx.md "SSR precompile of an
    /// automatic runtime"): components are `jsx()` slots, a child that is not text is a slot as it
    /// is (the runtime normalizes it), and every attribute goes through `jsxAttr`.
    pub automatic: bool,
    /// `jsxSoleChild(v)` (automatic runtimes): an element's only child that is not text.
    pub sole_child: Option<DefId>,
}

/// What generated code calls and what JSX values are checked against.
pub(crate) struct Provider {
    /// The import source, for messages (`std/jsx`, `_ui`).
    pub source: String,
    pub jsx: DefId,
    pub fragment: DefId,
    pub component: DefId,
    pub async_component: Option<DefId>,
    pub precompile: Option<Precompile>,
    /// What it writes its JSX with (`write.rs`), when it asks for that.
    pub writer: Option<Writer>,
    /// The tags whose children are no markup (`write_raw.rs`), where it names some.
    pub raw_children: Option<super::write_raw::RawChildren>,
    /// `jsxTextSeparator` (precompile only): markup written between adjacent text parts.
    pub text_separator: Option<String>,
    /// `jsxSoleEmpty` (precompile only): what a `null` or boolean sole child of an element
    /// renders as, instead of `jsxEscape`'s result.
    pub sole_empty: Option<String>,
    /// `jsxVoidElements`: the tags whose children are an error (they have no end tag), and that
    /// templates write without one; `None` without the export (templates use HTML's list).
    pub void_elements: Option<Vec<String>>,
    /// `jsxRuntimeAttributes` (automatic runtimes): attributes whose element is not precompiled
    /// (it needs the runtime's `jsx`); a name ending in `:` is a prefix.
    pub runtime_attrs: Vec<String>,
    /// `JSX.IntrinsicAttributes`: attributes every component element accepts besides its props
    /// (sigx's `client:load`), passed to `jsxComponentAttributes`.
    pub component_attrs: Option<ComponentAttrs>,
    /// `JSX.Element`: the type of every JSX expression.
    pub element: TyId,
    /// `JSX.Child`: what each child is converted to.
    pub child: TyId,
    /// `JSX.AttrValue`: what each intrinsic attribute value is converted to.
    pub attr_value: TyId,
    /// `JSX.IntrinsicElements`: one field per tag.
    pub intrinsics: TyId,
    /// The props field receiving component children (`JSX.ElementChildrenAttribute`).
    pub children_field: String,
    /// A TypeScript automatic runtime (`jsx(type, props, key)`, no `jsxComponent`): every
    /// element is one `jsx` call (`super::automatic`). `fragment` and `component` are then
    /// `jsx` too, and never called.
    pub automatic: Option<super::automatic::Automatic>,
}

/// `JSX.IntrinsicAttributes` with fields besides `key` (docs/internals/contracts/jsx.md
/// "Attributes of every component").
pub(crate) struct ComponentAttrs {
    /// The exported type (an object type).
    pub ty: TyId,
    /// `jsxComponentAttributes(C, props, key, name, names, values)`.
    pub call: DefId,
}

/// The children field when the runtime has no `ElementChildrenAttribute`.
const DEFAULT_CHILDREN: &str = "children";

/// The runtime module path suffix the loader appends to the import source.
const RUNTIME_SUFFIX: &str = "/jsx-runtime";

/// The runtime of each JSX module (`Ctx::jsx`).
#[derive(Clone, Default)]
pub(crate) struct Runtimes {
    /// Resolved on first use (`None` after its errors).
    pub(crate) providers: FxHashMap<usize, Option<Rc<Provider>>>,
    /// The first error behind each `None`: a trial's rollback can take it away, and then the `None`
    /// no longer stands (`FnCx::jsx_provider`).
    pub(crate) refusals: FxHashMap<usize, (String, Span)>,
    /// The runtime of each module that asks for its JSX to be written, `None` for one that doesn't
    /// (`collect::jsx_written::asks`).
    pub(crate) asks: std::cell::RefCell<FxHashMap<usize, Option<usize>>>,
}

impl FnCx<'_, '_> {
    /// The current module's JSX runtime (`None` once the reason was reported at `at`). A refusal
    /// is one error, however many elements the module has, for as long as that error stands: a
    /// first check inside a trial loses it to the rollback, and the next check reports it again.
    pub(super) fn jsx_provider(&mut self, at: Span) -> Option<Rc<Provider>> {
        if let Some(p) = self.cx.jsx.providers.get(&self.module) {
            if p.is_some() || self.jsx_refusal_stands() {
                return p.clone();
            }
        }
        let reported = self.cx.diags.len();
        let p = load(self.cx, self.module, at)
            .filter(|p| self.component_attrs_fit(p, at))
            .map(Rc::new);
        self.cx.jsx.refusals.remove(&self.module);
        if let (None, Some(d)) = (&p, self.cx.diags.get(reported)) {
            if let Some(label) = d.labels.first() {
                let reason = (d.message.clone(), label.span);
                self.cx.jsx.refusals.insert(self.module, reason);
            }
        }
        self.cx.jsx.providers.insert(self.module, p.clone());
        p
    }

    /// Is the error behind this module's cached `None` still among the diagnostics?
    fn jsx_refusal_stands(&self) -> bool {
        let Some((message, span)) = self.cx.jsx.refusals.get(&self.module) else {
            return true;
        };
        self.cx
            .all_diags()
            .any(|d| d.message == *message && d.labels.first().is_some_and(|l| l.span == *span))
    }

    /// `jsxComponentAttributes` takes what the compiler passes (`key`, `name`, `names`,
    /// `values`), and every field of `JSX.IntrinsicAttributes` converts to `JSX.AttrValue`:
    /// checked once when the provider is loaded, so a mismatch is one error, not one per element.
    fn component_attrs_fit(&mut self, p: &Provider, at: Span) -> bool {
        let Some(attrs) = &p.component_attrs else {
            return true;
        };
        let source = &p.source;
        let mut ok = true;
        let params: Vec<TyId> = self
            .cx
            .try_fn(attrs.call)
            .map(|f| f.params.iter().map(|q| q.ty).collect())
            .unwrap_or_default();
        let str_ = self.cx.ty.str_;
        let passed = [
            ("key", self.cx.ty.option(str_)),
            ("name", str_),
            ("names", self.cx.ty.array(str_)),
            ("values", self.cx.ty.array(p.attr_value)),
        ];
        for ((what, arg), param) in passed.into_iter().zip(params.iter().skip(2)) {
            if !self.fits(arg, *param) {
                let (a, t) = (self.cx.display(arg), self.cx.display(*param));
                self.cx.err(
                    format!("`jsxComponentAttributes` of the JSX provider '{source}' must take `{what}` as `{a}`, not `{t}`"),
                    at,
                );
                ok = false;
            }
        }
        let Some((d, fields)) = self.object_fields(attrs.ty) else {
            return ok;
        };
        let optional: Vec<bool> = self
            .cx
            .adt(d)
            .map(|a| a.fields.iter().map(|f| f.optional).collect())
            .unwrap_or_default();
        for (i, (name, ty)) in fields.into_iter().enumerate() {
            if name == "key" {
                continue;
            }
            // An optional field's value is passed as is (`undefined` when absent, which a
            // `JSX.AttrValue` with only `null` gets as `null`, `attrs::attr_converted`); the
            // message names the type as written.
            let shown = match optional.get(i).copied().unwrap_or(false) {
                true => self.cx.ty.core(ty).unwrap_or(ty),
                false => ty,
            };
            let ty = match self.undefined_only(ty) && self.null_only(p.attr_value) {
                true => {
                    let core = self.cx.ty.core(ty).unwrap_or(ty);
                    self.cx.ty.option_of(core, crate::hir::Nothing::Null)
                }
                false => ty,
            };
            if !self.fits(ty, p.attr_value) {
                let (t, v) = (self.cx.display(shown), self.cx.display(p.attr_value));
                self.cx.err(
                    format!("`JSX.IntrinsicAttributes` field {name:?} of the JSX provider '{source}' has type `{t}`, which does not convert to `JSX.AttrValue` (`{v}`)"),
                    at,
                );
                ok = false;
            }
        }
        ok
    }

    /// Does a value of type `from` convert to `to`?
    pub(super) fn fits(&mut self, from: TyId, to: TyId) -> bool {
        let probe = self.mk(H::Lit(Lit::Unit), from, Span::DUMMY);
        self.would_convert(probe, to)
    }
}

/// How a runtime's JSX compiles.
enum Lowering {
    /// Calls of its `jsx` and `jsxs` (`super::automatic`).
    Automatic,
    /// Velt's provider contract: `jsxComponent` and name and value lists.
    Contract,
}

/// What runtime module `t`'s exports choose; the one place that decides. Only `jsxComponent` marks
/// the provider contract: an automatic runtime that also exports `jsxTemplate`, `jsxEscape`,
/// `jsxAttr` and `jsxSoleChild` (sigx) stays automatic, with its host elements precompiled
/// (`super::automatic_template`); `jsxDEV` changes nothing.
fn lowering_of(cx: &mut Ctx, t: usize) -> Lowering {
    if export_of(cx, t, "jsxComponent").is_none() && super::automatic::exports_automatic(cx, t) {
        return Lowering::Automatic;
    }
    Lowering::Contract
}

fn load(cx: &mut Ctx, m: usize, at: Span) -> Option<Provider> {
    let Some(path) = cx.modules[m].jsx_runtime.clone() else {
        cx.error(
            Diagnostic::error("no JSX runtime was loaded for this module", at)
                .with_note("the compiler driver loads `<jsxImportSource>/jsx-runtime` for modules that contain JSX"),
        );
        return None;
    };
    // A runtime that failed to load was reported by the loader.
    let t = cx.modules.iter().position(|x| x.path == path)?;
    let source = path
        .strip_suffix(RUNTIME_SUFFIX)
        .unwrap_or(&path)
        .to_string();
    let mut missing = vec![];
    let mut func = |cx: &Ctx, name: &'static str| {
        let d = function(cx, t, name);
        if d.is_none() {
            missing.push(name);
        }
        d
    };
    match lowering_of(cx, t) {
        Lowering::Automatic => return super::automatic::load(cx, m, t, source, at),
        Lowering::Contract => {
            if export_of(cx, t, "jsxComponent").is_none()
                && super::automatic::report_not_callable(cx, t, &source, at)
            {
                return None;
            }
        }
    }
    let (jsx, fragment, component) = (
        func(cx, "jsx"),
        func(cx, "Fragment"),
        func(cx, "jsxComponent"),
    );
    let mut ty = |cx: &mut Ctx, name: &'static str| {
        let t = type_export(cx, t, name, at);
        if t.is_none() {
            missing.push(name);
        }
        t
    };
    let element = ty(cx, "Element");
    let child = ty(cx, "Child");
    let attr_value = ty(cx, "AttrValue");
    let intrinsics = ty(cx, "IntrinsicElements");
    if !missing.is_empty() {
        report_missing(cx, &source, &missing, at);
        return None;
    }
    let children_field = children_field(cx, t, &source, at)?;
    let precompile = element.and_then(|e| precompile(cx, t, at, e));
    let (text_separator, sole_empty) = match precompile {
        Some(_) => (
            string_const(cx, t, &source, at, "jsxTextSeparator", "<!--t-->", FOLDED)?,
            string_const(cx, t, &source, at, "jsxSoleEmpty", "", FOLDED)?,
        ),
        None => (None, None),
    };
    let void_elements = string_const(
        cx,
        t,
        &source,
        at,
        "jsxVoidElements",
        "br hr img",
        "the compiler reads the tags at compile time",
    )?
    .map(|list| list.split_whitespace().map(str::to_string).collect());
    let component_attrs = component_attrs(cx, t, &source, at)?;
    let writer = super::write::writer(cx, t, &source, at)?;
    let raw_children = super::write_raw::raw_children(cx, t, &source, at, writer.as_ref())?;
    Some(Provider {
        raw_children,
        component_attrs,
        async_component: function(cx, t, "jsxAsyncComponent"),
        precompile,
        writer,
        text_separator,
        sole_empty,
        void_elements,
        runtime_attrs: vec![],
        source,
        jsx: jsx?,
        fragment: fragment?,
        component: component?,
        element: element?,
        child: child?,
        attr_value: attr_value?,
        intrinsics: intrinsics?,
        children_field,
        automatic: None,
    })
}

/// `IntrinsicAttributes` and `jsxComponentAttributes`: `Some(None)` without the type (or with only
/// `key`), `None` once a malformed export was reported.
fn component_attrs(
    cx: &mut Ctx,
    t: usize,
    source: &str,
    at: Span,
) -> Option<Option<ComponentAttrs>> {
    if export_of(cx, t, "IntrinsicAttributes").is_none() {
        return Some(None);
    }
    let ty = type_export(cx, t, "IntrinsicAttributes", at)?;
    let fields = match cx.ty.kind(ty).clone() {
        TyKind::Adt(d, _) => cx
            .adt(d)
            .filter(|a| matches!(a.kind, AdtKind::Anon | AdtKind::Struct))
            .map(|a| a.fields.iter().map(|f| f.name.clone()).collect::<Vec<_>>()),
        _ => None,
    };
    let Some(fields) = fields else {
        cx.error(Diagnostic::error(
            format!(
                "`JSX.IntrinsicAttributes` of the JSX provider '{source}' must be an object type"
            ),
            at,
        ));
        return None;
    };
    if fields.iter().all(|f| f == "key") {
        return Some(None);
    }
    let Some(call) = function(cx, t, "jsxComponentAttributes") else {
        cx.error(
            Diagnostic::error(
                format!("the JSX provider '{source}' declares `IntrinsicAttributes` but has no `jsxComponentAttributes`"),
                at,
            )
            .with_note("a component element with such an attribute (`<Card client:load />`) is passed to `jsxComponentAttributes(component, props, key, name, names, values)` (docs/internals/contracts/jsx.md)"),
        );
        return None;
    };
    let arity = cx.try_fn(call).map_or(0, |f| f.params.len());
    if arity != 6 {
        cx.error(Diagnostic::error(
            format!("`jsxComponentAttributes` of the JSX provider '{source}' must take 6 parameters (component, props, key, name, names, values), not {arity}"),
            at,
        ));
        return None;
    }
    Some(Some(ComponentAttrs { ty, call }))
}

/// Exported function `name` of module `t`.
pub(super) fn function(cx: &Ctx, t: usize, name: &str) -> Option<DefId> {
    match export_of(cx, t, name)? {
        Item::Def(d) if cx.try_fn(d).is_some() => Some(d),
        _ => None,
    }
}

/// The type exported as `name` by module `t` (a type alias, class, struct, interface or enum).
pub(super) fn type_export(cx: &mut Ctx, t: usize, name: &str, at: Span) -> Option<TyId> {
    let item = export_of(cx, t, name)?;
    if let Item::Def(d) = item {
        if cx.try_fn(d).is_some() || cx.global(d).is_some() {
            return None;
        }
    }
    let written = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: name.to_string(),
                span: at,
            }],
            args: vec![],
        },
        span: at,
    };
    Some(cx.item_type(item, name, &[], &written, &TyEnv::new(t, &[])))
}

fn precompile(cx: &mut Ctx, t: usize, at: Span, element: TyId) -> Option<Precompile> {
    Some(Precompile {
        template: function(cx, t, "jsxTemplate")?,
        escape: function(cx, t, "jsxEscape")?,
        escape_string: function(cx, t, "jsxEscapeString"),
        attr: function(cx, t, "jsxAttr")?,
        template_string: function(cx, t, "jsxTemplateString"),
        list: function(cx, t, "jsxList"),
        text: type_export(cx, t, "Text", at)?,
        slot: element,
        automatic: false,
        sole_child: None,
    })
}

/// The precompile exports of automatic runtime module `t` (docs/internals/contracts/jsx.md "SSR
/// precompile of an automatic runtime"): `jsxTemplate(strings, slots)`, `jsxEscape(text)`,
/// `jsxAttr(name, value)` and `jsxSoleChild(child)`, all four or none. The text type is
/// `jsxEscape`'s parameter and the slot type the element type of `jsxTemplate`'s `slots`: such a
/// runtime's own `Text` export may be a value (sigx's is a symbol). `Err(())` once a shape the
/// compiler cannot call was reported.
pub(super) fn precompile_automatic(
    cx: &mut Ctx,
    t: usize,
    source: &str,
    at: Span,
) -> Result<Option<Precompile>, ()> {
    let (Some(template), Some(escape), Some(attr), Some(sole_child)) = (
        function(cx, t, "jsxTemplate"),
        function(cx, t, "jsxEscape"),
        function(cx, t, "jsxAttr"),
        function(cx, t, "jsxSoleChild"),
    ) else {
        return Ok(None);
    };
    let slot = match cx.fn_info(template).params.as_slice() {
        [_, slots] => cx.ty.array_elem(slots.ty),
        _ => None,
    };
    let text = match cx.fn_info(escape).params.as_slice() {
        [text] => Some(text.ty),
        _ => None,
    };
    let (Some(slot), Some(text)) = (slot, text) else {
        cx.error(
            Diagnostic::error(
                format!("the precompile exports of the JSX provider '{source}' have the wrong shape"),
                at,
            )
            .with_note("they are called as `jsxTemplate(strings: string[], slots: T[])` and `jsxEscape(text)` (docs/internals/contracts/jsx.md \"SSR precompile of an automatic runtime\")"),
        );
        return Err(());
    };
    Ok(Some(Precompile {
        template,
        escape,
        escape_string: function(cx, t, "jsxEscapeString"),
        attr,
        template_string: function(cx, t, "jsxTemplateString"),
        list: None,
        text,
        slot,
        automatic: true,
        sole_child: Some(sole_child),
    }))
}

/// Why [`string_const`] needs a constant, for the precompile exports.
const FOLDED: &str = "the compiler folds it into the template strings";

/// The value of the optional string constant export `name` (`jsxTextSeparator`, `jsxSoleEmpty`,
/// `jsxVoidElements`; `example` and `why` for the message): `Some(None)` without one, `None` once
/// an export that is not a string constant was reported.
pub(super) fn string_const(
    cx: &mut Ctx,
    t: usize,
    source: &str,
    at: Span,
    name: &str,
    example: &str,
    why: &str,
) -> Option<Option<String>> {
    let Some(item) = export_of(cx, t, name) else {
        return Some(None);
    };
    let mut value = None;
    if let Item::Def(mut d) = item {
        // `export const jsxTextSeparator = OTHER;` reads `OTHER` (a bounded chain).
        for _ in 0..16 {
            if cx.global(d).is_none() {
                break;
            }
            crate::body::driver::ensure_global(cx, d);
            let Some(g) = cx.global(d) else { break };
            match g.init.as_ref().map(|i| &i.kind) {
                Some(H::Lit(Lit::Str(s))) => value = Some(s.clone()),
                Some(H::Global(next)) => {
                    d = *next;
                    continue;
                }
                _ => {
                    if let TyKind::Literal(LitValue::Str(s)) = cx.ty.kind(g.ty) {
                        value = Some(s.clone());
                    }
                }
            }
            break;
        }
    }
    if value.is_none() {
        cx.error(
            Diagnostic::error(
                format!("`{name}` of the JSX provider '{source}' must be a string constant"),
                at,
            )
            .with_note(format!(
                "write it as `export const {name} = \"{example}\";`: {why} (docs/internals/contracts/jsx.md)"
            )),
        );
        return None;
    }
    Some(value)
}

/// The one field name of `ElementChildrenAttribute`, or `children` without one.
fn children_field(cx: &mut Ctx, t: usize, source: &str, at: Span) -> Option<String> {
    let Some(ty) = type_export(cx, t, "ElementChildrenAttribute", at) else {
        return Some(DEFAULT_CHILDREN.to_string());
    };
    children_field_of(cx, ty, source, at)
}

/// The one field name of the `ElementChildrenAttribute` type `ty`.
pub(super) fn children_field_of(cx: &mut Ctx, ty: TyId, source: &str, at: Span) -> Option<String> {
    if let TyKind::Adt(d, _) = cx.ty.kind(ty) {
        if let Some([f]) = cx.adt(*d).map(|a| a.fields.as_slice()) {
            return Some(f.name.clone());
        }
    }
    cx.error(
        Diagnostic::error(
            format!("`JSX.ElementChildrenAttribute` of the JSX provider '{source}' must be an object type with one field"),
            at,
        )
        .with_note("its field names the props field that receives component children, e.g. `{ children: {} }`"),
    );
    None
}

fn report_missing(cx: &mut Ctx, source: &str, missing: &[&str], at: Span) {
    let list: Vec<String> = missing.iter().map(|n| format!("`{n}`")).collect();
    cx.error(
        Diagnostic::error(
            format!(
                "the JSX provider '{source}' does not export {}",
                list.join(", ")
            ),
            at,
        )
        .with_note(format!(
            "`{source}{RUNTIME_SUFFIX}` must export the types `Element`, `Child`, `AttrValue` and `IntrinsicElements` and the functions `jsx`, `Fragment` and `jsxComponent` (docs/internals/contracts/jsx.md); a runtime with `jsx(type, props, key)` and `jsxs` instead is TypeScript's automatic one"
        )),
    );
}
