//! The parser's lists hold no room beyond their length: a parsed module stays alive through the
//! whole check, and a list grown one push at a time has room for 4 or twice its length, which
//! was about 14% of `velt check`'s peak memory on a 10,000-line program (#5249).

mod common;

use common::*;

const SRC: &str = "\
function f(a: i64) {
  g(a);
  switch (a) {
    case 1:
      g(2);
  }
}
";

fn function(m: &Module) -> &FnDecl {
    match &m.items[0].kind {
        ItemKind::Function(f) => f,
        k => panic!("expected function, got {k:?}"),
    }
}

#[test]
fn a_parsed_modules_lists_have_no_room_beyond_their_length() {
    let m = parse_ok(SRC);
    assert_eq!(m.items.capacity(), m.items.len(), "the module's items");
    let f = function(&m);
    assert_eq!(f.sig.params.capacity(), 1, "the parameters");
    let stmts = &f.body.stmts;
    assert_eq!(stmts.capacity(), 2, "the block's statements");
    let StmtKind::Expr(call) = &stmts[0].kind else {
        panic!("expected a call statement, got {:?}", stmts[0].kind)
    };
    let ExprKind::Call { args, .. } = &call.kind else {
        panic!("expected a call, got {:?}", call.kind)
    };
    assert_eq!(args.capacity(), 1, "the call's arguments");
    let StmtKind::Switch { cases, .. } = &stmts[1].kind else {
        panic!("expected a switch, got {:?}", stmts[1].kind)
    };
    assert_eq!(cases[0].body.capacity(), 1, "the case's statements");
}
