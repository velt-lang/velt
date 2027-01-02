//! Nominal type declarations: `struct`/`class` (members in source order: fields, constructor and
//! methods are separate lists in the AST), `interface`, `extend` and `enum`.

use crate::source::has_modifier;
use velt_syntax::ast::key_pattern;
use velt_syntax::ast::{
    CallSig, CtorVisibility, EnumDecl, ExtendDecl, Field, FnDecl, InterfaceDecl, InterfaceMethod,
    Method, TypeDecl, TypeExpr, Variant,
};

use super::Printer;
use crate::doc::{cat, hardline, indent, join, nil, text, Doc};

/// A member of a declaration body, borrowed from whichever AST list holds it.
enum Member<'d> {
    Field(&'d Field),
    Constructor(&'d FnDecl, CtorVisibility),
    Method(&'d Method),
    InterfaceMethod(&'d InterfaceMethod),
    CallSig(&'d CallSig),
}

impl Member<'_> {
    fn range(&self) -> (u32, u32) {
        match self {
            Member::Field(f) => (f.span.lo, f.span.hi),
            Member::Constructor(c, _) => (c.sig.span.lo, c.body.span.hi),
            Member::Method(m) => {
                let first = m.decl.overloads.first().unwrap_or(&m.decl.sig);
                (first.span.lo, m.decl.body.span.hi)
            }
            Member::InterfaceMethod(m) => {
                let hi = m.body.as_ref().map_or(m.sig.span.hi, |b| b.span.hi);
                (m.sig.span.lo, hi)
            }
            Member::CallSig(s) => (s.span.lo, s.span.hi),
        }
    }
}

impl<'a> Printer<'a> {
    pub(super) fn type_decl(&mut self, keyword: &str, decl: &TypeDecl) -> Doc {
        // Fields declared by constructor parameter properties are printed as the parameters.
        let sig = decl.constructor.as_ref().map(|c| c.sig.span);
        let own = |f: &&Field| sig.is_none_or(|s| f.span.lo < s.lo || f.span.hi > s.hi);
        let mut members: Vec<Member> = decl.fields.iter().filter(own).map(Member::Field).collect();
        let visibility = decl.ctor_visibility;
        members.extend(
            decl.constructor
                .iter()
                .map(|c| Member::Constructor(c, visibility)),
        );
        // An abstract property's setter is printed with its getter, as the property.
        let property_setter = |m: &&Method| m.is_setter && self.abstract_property(m);
        let methods = decl.methods.iter().filter(|m| !property_setter(m));
        members.extend(methods.map(Member::Method));
        self.readonly_properties = (decl.methods.iter())
            .filter(|m| m.is_getter && self.abstract_property(m))
            .filter(|g| {
                !decl
                    .methods
                    .iter()
                    // The two share the name; a decorator moves only the getter's start.
                    .any(|s| s.is_setter && s.decl.sig.name.span == g.decl.sig.name.span)
            })
            .map(|g| g.decl.sig.name.span.lo)
            .collect();
        // `export default class {` (#1916): no name.
        let keyword = match decl.name.name.is_empty() {
            true => keyword.trim_end(),
            false => keyword,
        };
        let mut head = cat![
            keyword,
            decl.name.name.clone(),
            self.generic_params(&decl.generics)
        ];
        if let Some(base) = &decl.extends {
            head = cat![head, " extends ", self.ty_no_union(base)];
        }
        head = cat![head, self.type_list(" implements ", &decl.implements)];
        cat![head, " ", self.members(members, decl.name.span.hi)]
    }

    pub(super) fn interface(&mut self, decl: &InterfaceDecl) -> Doc {
        let mut members: Vec<Member> = decl.fields.iter().map(Member::Field).collect();
        members.extend(decl.methods.iter().map(Member::InterfaceMethod));
        members.extend(decl.call_sigs.iter().map(Member::CallSig));
        // `type T = { get v(): number }`: the parser reads an alias of an object type with
        // accessors as the interface it spells out; it is printed as written.
        let before = self.code.get(..decl.name.span.lo as usize).unwrap_or("");
        if before.trim_end().ends_with("type") {
            let head = cat![
                "type ",
                decl.name.name.clone(),
                self.generic_params(&decl.generics),
                " = "
            ];
            return cat![head, self.members(members, decl.name.span.hi), ";"];
        }
        let head = cat![
            "interface ",
            decl.name.name.clone(),
            self.generic_params(&decl.generics),
            self.type_list(" extends ", &decl.extends)
        ];
        cat![head, " ", self.members(members, decl.name.span.hi)]
    }

    pub(super) fn extend(&mut self, decl: &ExtendDecl) -> Doc {
        let members = decl.methods.iter().map(Member::Method).collect();
        let head = cat![
            "extend",
            self.generic_params(&decl.generics),
            " ",
            self.ty_no_union(&decl.target),
            self.type_list(" implements ", &decl.implements)
        ];
        let after = decl.implements.last().unwrap_or(&decl.target).span.hi;
        cat![head, " ", self.members(members, after)]
    }

    pub(super) fn enum_decl(&mut self, decl: &EnumDecl) -> Doc {
        // `const enum N`: a plain enum to the parser.
        let before = self.code.get(..decl.name.span.lo as usize).unwrap_or("");
        let before = before.trim_end().strip_suffix("enum").unwrap_or("");
        let keyword = match before.trim_end().ends_with("const") {
            true => "const enum ",
            false => "enum ",
        };
        let head = cat![keyword, decl.name.name.clone()];
        let after = decl
            .variants
            .last()
            .map_or(decl.name.span.hi, |v| v.span.hi);
        let end = self.body_end(after);
        let body = self.lines(
            &decl.variants,
            end,
            |v| (v.span.lo, v.span.hi),
            |_, _| false,
            |p, v| p.variant(v),
        );
        cat![head, " ", braced(body)]
    }

    fn variant(&mut self, v: &Variant) -> Doc {
        let mut doc = text(v.name.name.clone());
        if let Some(d) = &v.discriminant {
            doc = cat![doc, " = ", self.expr(d)];
        }
        cat![doc, ","]
    }

    /// ` extends A, B` / ` implements A, B`, or nothing.
    fn type_list(&mut self, keyword: &str, tys: &[TypeExpr]) -> Doc {
        if tys.is_empty() {
            return nil();
        }
        let docs = tys.iter().map(|t| self.ty_no_union(t)).collect();
        cat![keyword, join(&text(", "), docs)]
    }

    /// `{ member; ... }` with members in source order; `head_end` is where the header ends.
    fn members(&mut self, mut members: Vec<Member>, head_end: u32) -> Doc {
        members.sort_by_key(|m| m.range().0);
        let end = self.body_end(members.last().map_or(head_end, |m| m.range().1));
        let body = self.lines(
            &members,
            end,
            Member::range,
            |_, _| false,
            |p, m| p.member(m),
        );
        braced(body)
    }

    /// End of a declaration body: the closing `}` after the last member (or after the header
    /// when empty), found in the source so comments before it stay inside.
    fn body_end(&self, after: u32) -> u32 {
        let from = after as usize;
        let rest = self.src.get(from..).unwrap_or("");
        match closing_brace(rest) {
            Some(i) => (from + i) as u32,
            None => self.src.len() as u32,
        }
    }

    fn member(&mut self, member: &Member) -> Doc {
        let decorators = match member {
            Member::Field(f) => self.decorators(&f.decorators),
            // Those of a method with overloads go after the signatures, on the implementation.
            Member::Method(m) if m.decl.overloads.is_empty() || m.is_abstract => {
                self.decorators(&m.decl.sig.decorators)
            }
            _ => nil(),
        };
        cat![decorators, self.undecorated_member(member)]
    }

    fn undecorated_member(&mut self, member: &Member) -> Doc {
        match member {
            Member::Field(f) => self.field(f),
            Member::Constructor(c, visibility) => {
                // Without the `this.x = x` stores the parser adds for parameter properties
                // (they sit before the body).
                let mut c = (*c).clone();
                let body_lo = c.body.span.lo;
                c.body.stmts.retain(|s| s.span.lo >= body_lo);
                let mods = match visibility {
                    CtorVisibility::Public => "",
                    CtorVisibility::Protected => "protected ",
                    CtorVisibility::Private => "private ",
                };
                cat![mods, self.fn_decl(&c, "")]
            }
            Member::Method(m) => {
                let mut mods = String::new();
                // A `#m` is private by its name; `private #m` is not valid.
                if m.is_private && !m.decl.sig.name.is_private_name() {
                    mods.push_str("private ");
                }
                if m.is_protected {
                    mods.push_str("protected ");
                }
                if m.is_static {
                    mods.push_str("static ");
                }
                // TypeScript's order: `abstract override` (TS1029).
                if m.is_abstract {
                    mods.push_str("abstract ");
                }
                if m.is_override {
                    mods.push_str("override ");
                }
                // Before `get` / `set`, which must come right before the name.
                if m.decl.sig.is_unsafe {
                    mods.push_str("unsafe ");
                }
                if m.is_getter && self.abstract_property(m) {
                    return self.abstract_property_decl(m, mods);
                }
                if m.is_getter {
                    mods.push_str("get ");
                }
                if m.is_setter {
                    mods.push_str("set ");
                }
                if m.is_abstract {
                    // The body is the parser's placeholder: print the signature alone.
                    let sig = self.fn_sig(&m.decl.sig, "", m.decl.sig.span.hi);
                    return cat![mods, sig, ";"];
                }
                let decorators: &[_] = match m.decl.overloads.is_empty() {
                    true => &[],
                    false => &m.decl.sig.decorators,
                };
                self.fn_decl_mods(&m.decl, "", &mods, false, decorators)
            }
            Member::CallSig(s) => cat![self.call_sig(s), ";"],
            Member::InterfaceMethod(m) => {
                let mut mods = String::new();
                if m.is_getter {
                    mods.push_str("get ");
                }
                if m.is_setter {
                    mods.push_str("set ");
                }
                let asyncness = if m.sig.is_async { "async " } else { "" };
                match &m.body {
                    Some(body) => {
                        let sig = self.fn_sig(&m.sig, "", body.span.lo);
                        cat![mods, asyncness, sig, " ", self.block(body)]
                    }
                    None => {
                        let sig = self.fn_sig(&m.sig, "", m.sig.span.hi);
                        cat![mods, asyncness, sig, ";"]
                    }
                }
            }
        }
    }

    fn field(&mut self, f: &Field) -> Doc {
        if let Some(body) = static_block(f) {
            return cat!["static ", self.block(body)];
        }
        let private = if f.is_private && !f.name.is_private_name() {
            "private "
        } else if f.is_protected {
            "protected "
        } else {
            ""
        };
        let is_static = if f.is_static { "static " } else { "" };
        // `declare x: T` (a field TypeScript emits no initializer for; the AST does not keep it).
        let declare = if has_modifier(self.code, f.span.lo, f.name.span.lo, "declare") {
            "declare "
        } else {
            ""
        };
        // Not in the AST either.
        let is_override = if has_modifier(self.code, f.span.lo, f.name.span.lo, "override") {
            "override "
        } else {
            ""
        };
        let readonly = if f.readonly { "readonly " } else { "" };
        if key_pattern(&f.name.name).is_some() {
            let ty = self.ty(&f.ty);
            return cat![readonly, text(f.name.name.clone()), ": ", ty, ";"];
        }
        if f.optional && f.default.is_none() {
            if let Some(sig) = self.method_sig_type(&f.name, true, &f.ty) {
                return cat![private, is_static, readonly, sig, ";"];
            }
        }
        // `x!: T` is not in the AST.
        let after = &self.src[f.name.span.hi as usize..];
        let optional = match f.optional {
            true => "?",
            false if after.trim_start().starts_with('!') => "!",
            false => "",
        };
        // `count = 0;`, `m = new Map([])`: the parser took the type from the initializer (its
        // span is in there), so none is written.
        let inferred = (f.default.as_ref()).is_some_and(|d| d.span.lo <= f.ty.span.lo);
        let ty = if inferred {
            nil()
        } else {
            cat![": ", self.ty(&f.ty)]
        };
        let lhs = cat![
            private,
            is_static,
            declare,
            is_override,
            readonly,
            self.prop_key(&f.name),
            optional,
            ty
        ];
        match &f.default {
            Some(d) => cat![self.assignment(lhs, " =", d), ";"],
            None => cat![lhs, ";"],
        }
    }
}

/// `{}` or `{` + indented body + `}`.
pub(super) fn braced(body: Doc) -> Doc {
    if body.is_nil() {
        return text("{}");
    }
    cat!["{", indent(cat![hardline(), body]), hardline(), "}"]
}

/// Offset of the first `}` in `s` outside comments.
fn closing_brace(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'}' => return Some(i),
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = s[i..].find('\n').map_or(bytes.len(), |n| i + n);
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = s[i + 2..].find("*/").map_or(bytes.len(), |n| i + n + 4);
            }
            _ => i += 1,
        }
    }
    None
}

/// The body of a `static { … }` block, which the parser gives the form of a static field named
/// `<static block N>` whose initializer calls an arrow with the block as its body.
fn static_block(f: &Field) -> Option<&velt_syntax::ast::Block> {
    use velt_syntax::ast::{ArrowBody, ExprKind};
    if !f.is_static || !f.name.name.starts_with("<static block ") {
        return None;
    }
    let ExprKind::Call { callee, .. } = &f.default.as_ref()?.kind else {
        return None;
    };
    let ExprKind::Paren(arrow) = &callee.kind else {
        return None;
    };
    match &arrow.kind {
        ExprKind::Arrow {
            body: ArrowBody::Block(b),
            ..
        } => Some(b),
        _ => None,
    }
}

impl Printer<'_> {
    /// Was abstract accessor `m` written as an abstract property (`abstract count: number;`),
    /// which the parser reads as an abstract getter and setter? A `:` or `?` follows its name.
    fn abstract_property(&self, m: &Method) -> bool {
        let after = self
            .code
            .get(m.decl.sig.name.span.hi as usize..)
            .unwrap_or("");
        m.is_abstract && (m.is_getter || m.is_setter) && after.trim_start().starts_with([':', '?'])
    }

    /// `abstract [override] [readonly] name[?]: T;` from the getter `m` of an abstract property.
    fn abstract_property_decl(&mut self, m: &Method, mut mods: String) -> Doc {
        if self.readonly_properties.contains(&m.decl.sig.name.span.lo) {
            mods.push_str("readonly ");
        }
        let name = &m.decl.sig.name;
        let end = self.keep_until(name.span.lo, name.span.lo + 1);
        let after = self.code.get(name.span.hi as usize..).unwrap_or("");
        let optional = after.trim_start().starts_with('?');
        let Some(ty) = &m.decl.sig.ret else {
            return cat![end, mods, name.name.clone(), ";"];
        };
        let ty = match optional {
            true => written_optional(ty),
            false => ty.clone(),
        };
        let mark = if optional { "?" } else { "" };
        cat![end, mods, name.name.clone(), mark, ": ", self.ty(&ty), ";"]
    }
}

/// The type written in `name?: T`, without the `undefined` the parser adds (an empty span).
fn written_optional(ty: &TypeExpr) -> TypeExpr {
    let velt_syntax::ast::TypeExprKind::Union(ms) = &ty.kind else {
        return ty.clone();
    };
    let written: Vec<TypeExpr> = (ms.iter())
        .filter(|m| {
            !(matches!(m.kind, velt_syntax::ast::TypeExprKind::Undefined) && m.span.lo == m.span.hi)
        })
        .cloned()
        .collect();
    match written.len() {
        1 => written.into_iter().next().expect("ICE: one member"),
        _ => TypeExpr {
            kind: velt_syntax::ast::TypeExprKind::Union(written),
            span: ty.span,
        },
    }
}
