use velt_common::FileId;

use super::{walk_expr, walk_module, walk_pattern, Visit};
use crate::ast;

/// Records what each callback saw, as source text.
#[derive(Default)]
struct Seen {
    src: String,
    items: usize,
    functions: Vec<String>,
    vars: usize,
    exprs: Vec<String>,
    types: Vec<String>,
}

impl<'a> Visit<'a> for Seen {
    fn item(&mut self, _item: &'a ast::Item) {
        self.items += 1;
    }
    fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
        self.functions.push(sig.name.name.clone());
    }
    fn var_decl(&mut self, _v: &'a ast::VarDecl) {
        self.vars += 1;
    }
    fn expr(&mut self, e: &'a ast::Expr) {
        self.exprs.push(self.text(e.span));
    }
    fn ty(&mut self, t: &'a ast::TypeExpr) {
        self.types.push(self.text(t.span));
    }
}

impl Seen {
    fn text(&self, span: velt_common::Span) -> String {
        self.src[span.lo as usize..span.hi as usize].to_string()
    }
}

fn walk(src: &str) -> Seen {
    let (module, diags) = crate::parse_file(FileId(0), src);
    assert!(diags.is_empty(), "{diags:?}");
    let mut seen = Seen {
        src: src.to_string(),
        ..Seen::default()
    };
    walk_module(&module, &mut seen);
    seen
}

#[test]
fn visits_items_functions_and_declarations_in_source_order() {
    let seen = walk(
        "class C { x: i32 = 1; m(): void { function inner() {} } }\n\
         const k = 2;\n\
         function main() { let y = k + 1; }\n",
    );
    assert_eq!(seen.items, 4, "class, nested function, const, main");
    assert_eq!(seen.functions, ["m", "inner", "main"]);
    assert_eq!(seen.vars, 2);
    assert_eq!(seen.exprs, ["1", "2", "k + 1", "k", "1"]);
}

#[test]
fn visits_every_written_type_nested_ones_included() {
    let seen = walk(
        "type A = Map<string, u8[]>;\n\
         interface I { f(x: i16): void; }\n\
         function g<T extends I>(p: T): i64 throws Error {\n\
           const f = (a: f32): f64 => a as f64;\n\
           return new Array<bool>(0).length;\n\
         }\n",
    );
    for want in [
        "Map<string, u8[]>",
        "string",
        "u8[]",
        "u8",
        "i16",
        "I",
        "T",
        "i64",
        "Error",
        "f32",
        "f64",
        "Array<bool>",
        "bool",
    ] {
        assert!(
            seen.types.iter().any(|t| t == want),
            "{want} in {:?}",
            seen.types
        );
    }
}

#[test]
fn visits_jsx_and_arrow_bodies() {
    let seen = walk("function v(n: i64) { return <p a={n}>{[1].map((x) => x + 1)}</p>; }\n");
    assert!(seen.exprs.iter().any(|e| e == "x + 1"), "{:?}", seen.exprs);
    assert!(seen.exprs.iter().any(|e| e == "n"));
}

/// Finds defaults `walk_module` skips, walking them with the public helpers.
#[derive(Default)]
struct Defaults(Seen);

impl<'a> Visit<'a> for Defaults {
    fn expr(&mut self, e: &'a ast::Expr) {
        self.0.expr(e);
        if let ast::ExprKind::Arrow { params, .. } = &e.kind {
            for d in params.iter().filter_map(|p| p.default.as_ref()) {
                walk_expr(d, self);
            }
        }
    }
    fn var_decl(&mut self, d: &'a ast::VarDecl) {
        walk_pattern(&d.pattern, self);
    }
}

#[test]
fn defaults_walk_with_the_public_helpers() {
    let src = "function f() { const { a = 1, b: [c = 2] } = g(); const h = (x: i64 = 3) => x; }\n\
               function g() { return { a: null, b: [] }; }\n";
    let (module, diags) = crate::parse_file(FileId(0), src);
    assert!(diags.is_empty(), "{diags:?}");
    let mut d = Defaults(Seen {
        src: src.to_string(),
        ..Seen::default()
    });
    walk_module(&module, &mut d);
    for want in ["1", "2", "3"] {
        assert!(
            d.0.exprs.iter().any(|e| e == want),
            "{want} in {:?}",
            d.0.exprs
        );
    }
}

#[test]
fn decorators_are_visited() {
    struct Names(Vec<String>);
    impl<'a> Visit<'a> for Names {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Ident(id) = &e.kind {
                self.0.push(id.name.clone());
            }
        }
    }
    let src = "@a function f(@b(c) x: i64) {}
               @d class C { @e f: i64 = 1; @g m(@h y: i64) {} constructor(@i z: i64) {} }
               @j enum E { A }
               @k declare function ext(@l p: i64): void;";
    let (module, _) = crate::parse_file(velt_common::FileId(0), src);
    let mut names = Names(vec![]);
    walk_module(&module, &mut names);
    let mut names = names.0;
    names.sort();
    let want: Vec<&str> = "a b c d e g h i j k l".split(' ').collect();
    assert_eq!(names, want);
}

#[test]
fn visits_the_defaults_of_type_parameters_and_the_type_arguments_of_elements() {
    let seen = walk(
        "type Pair<T, U = First> = [T, U];\n\
         function f<V = Second>(): void {}\n\
         const e = <List<Third>><Row<Fourth> /></List>;\n",
    );
    for name in ["First", "Second", "Third", "Fourth"] {
        let times = seen.types.iter().filter(|t| *t == name).count();
        assert_eq!(times, 1, "{name} in {:?}", seen.types);
    }
}
