//! Type expressions as the source writes them, for fixes quoted in diagnostics: a resolved type
//! loses the spelling (`number` and `f64` are one type), so a fix that repeats a declaration
//! prints its written types instead.

use velt_syntax::ast::{self, TypeExpr, TypeExprKind as T};

/// `t` as written (`number[]`, `Map<string, T>`, `(x: A) => B`).
pub(crate) fn written(t: &TypeExpr) -> String {
    match &t.kind {
        T::Named { path, args } => {
            let name: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
            let name = name.join(".");
            match args.is_empty() {
                true => name,
                false => format!("{name}<{}>", list(args, ", ")),
            }
        }
        T::Array(e) => match e.kind {
            T::Union(_) | T::Intersection(_) | T::Function { .. } => {
                format!("({})[]", written(e))
            }
            _ => format!("{}[]", written(e)),
        },
        T::Tuple {
            elems: ts,
            readonly,
        } => {
            let kw = if *readonly { "readonly " } else { "" };
            format!("{kw}[{}]", list(ts, ", "))
        }
        T::Function {
            params,
            ret,
            throws,
            rest,
        } => {
            let n = params.len();
            let ps: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let dots = if *rest && i + 1 == n { "..." } else { "" };
                    format!("{dots}p{i}: {}", written(p))
                })
                .collect();
            let th = throws
                .as_ref()
                .map_or(String::new(), |e| format!(" throws {}", written(e)));
            format!("({}) => {}{th}", ps.join(", "), written(ret))
        }
        T::GenericFunction { type_params, ty } => {
            let names: Vec<&str> = type_params.iter().map(|g| g.name.name.as_str()).collect();
            format!("<{}>{}", names.join(", "), written(ty))
        }
        T::Construct { ty, is_abstract } => {
            let kw = if *is_abstract { "abstract new" } else { "new" };
            format!("{kw} {}", written(ty))
        }
        T::TupleRest(ty) => format!("...{}", written(ty)),
        T::TupleOptional(ty) => format!("{}?", written(ty)),
        T::Union(ts) => list(ts, " | "),
        T::Intersection(ts) => ts
            .iter()
            .map(|t| match t.kind {
                T::Union(_) | T::Function { .. } => format!("({})", written(t)),
                _ => written(t),
            })
            .collect::<Vec<_>>()
            .join(" & "),
        T::Indexed { object, key } => format!("{}[{}]", written(object), written(key)),
        T::Literal(l) => literal(l),
        T::Object(fs) => {
            let fs: Vec<String> = fs.iter().map(object_field).collect();
            format!("{{ {} }}", fs.join("; "))
        }
        T::IndexSig {
            fields,
            key,
            value,
            readonly,
        } => {
            let mut fs: Vec<String> = fields.iter().map(object_field).collect();
            let ro = if *readonly { "readonly " } else { "" };
            fs.push(format!(
                "{ro}[{}: {}]: {}",
                key.name.name,
                written(&key.ty),
                written(value)
            ));
            format!("{{ {} }}", fs.join("; "))
        }
        T::Callable { sigs, members } => written(&crate::call_sigs::lower(sigs, members, t.span)),
        T::Query(path) => {
            let path: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
            format!("typeof {}", path.join("."))
        }
        T::Conditional(c) => format!(
            "{} extends {} ? {} : {}",
            written(&c.check),
            written(&c.extends),
            written(&c.then),
            written(&c.else_)
        ),
        T::Infer(n) => format!("infer {}", n.name),
        T::Mapped(m) => {
            let ro = match m.readonly {
                ast::MappedModifier::Keep => "",
                ast::MappedModifier::Add => "readonly ",
                ast::MappedModifier::Remove => "-readonly ",
            };
            let opt = match m.optional {
                ast::MappedModifier::Keep => "",
                ast::MappedModifier::Add => "?",
                ast::MappedModifier::Remove => "-?",
            };
            let name = m
                .name
                .as_ref()
                .map_or(String::new(), |n| format!(" as {}", written(n)));
            format!(
                "{{ {ro}[{} in {}{name}]{opt}: {} }}",
                m.param.name,
                written(&m.source),
                written(&m.value)
            )
        }
        T::TemplateLiteral { quasis, types } => {
            let mut out = String::from("`");
            for (i, q) in quasis.iter().enumerate() {
                out.push_str(q);
                if let Some(t) = types.get(i) {
                    out.push_str(&format!("${{{}}}", written(t)));
                }
            }
            out.push('`');
            out
        }
        T::KeyOf(t) => match t.kind {
            T::Union(_) | T::Intersection(_) | T::Function { .. } => {
                format!("keyof ({})", written(t))
            }
            _ => format!("keyof {}", written(t)),
        },
        T::Weak(t) => match t.kind {
            T::Union(_) | T::Intersection(_) | T::Function { .. } => {
                format!("weak ({})", written(t))
            }
            _ => format!("weak {}", written(t)),
        },
        T::Null => "null".into(),
        T::Undefined => "undefined".into(),
        T::Void => "void".into(),
        T::Predicate { param, ty, asserts } => {
            let asserts = if *asserts { "asserts " } else { "" };
            match ty {
                Some(t) => format!("{asserts}{} is {}", param.name, written(t)),
                None => format!("{asserts}{}", param.name),
            }
        }
    }
}

/// A parameter's type as written: `T` for `x?: T` (parsed as `T | null`).
pub(crate) fn written_param(p: &ast::Param) -> String {
    match p.optional {
        true => without_added_undefined(&p.ty),
        false => written(&p.ty),
    }
}

/// The written type of an optional parameter or field (`name?: T`): without the zero-width
/// `| undefined` the parser adds (`velt_syntax` `or_undefined`).
fn without_added_undefined(t: &TypeExpr) -> String {
    match &t.kind {
        T::Union(ts)
            if ts
                .last()
                .is_some_and(|l| matches!(l.kind, T::Undefined) && l.span.lo == l.span.hi) =>
        {
            list(&ts[..ts.len() - 1], " | ")
        }
        _ => written(t),
    }
}

fn list(ts: &[TypeExpr], sep: &str) -> String {
    let parts: Vec<String> = ts.iter().map(written).collect();
    parts.join(sep)
}

fn object_field(f: &ast::ObjectTypeField) -> String {
    let readonly = if f.readonly { "readonly " } else { "" };
    let (q, ty) = match f.optional {
        true => ("?", without_added_undefined(&f.ty)),
        false => ("", written(&f.ty)),
    };
    format!("{readonly}{}{q}: {ty}", f.name.name)
}

fn literal(l: &ast::SignedLit) -> String {
    let sign = if l.negative { "-" } else { "" };
    match &l.lit {
        ast::Lit::Int { value, suffix } => {
            format!("{sign}{value}{}", suffix.as_deref().unwrap_or(""))
        }
        ast::Lit::Float { value, suffix } => {
            format!("{sign}{value}{}", suffix.as_deref().unwrap_or(""))
        }
        ast::Lit::Str(s) => format!("{s:?}"),
        ast::Lit::Bool(b) => b.to_string(),
        ast::Lit::Null => "null".into(),
        ast::Lit::Undefined => "undefined".into(),
    }
}
