// The Node twin of tests/golden/lang/union_export_any_writes.velt; its .out is what Node 22
// prints.

function poke(o, n) {
  o.n = n;
}

function peek(what, o) {
  console.log(what, o.n);
}

function mk() {
  return { kind: "a", n: 1 };
}

export const LIT= { kind: "a", n: 1 };
export const CALL = mk();
export const NOTAG = { s: "x", n: 1 };
export const NULLABLE = { kind: "a", n: 1 };
export const NESTED = { kind: "a", n: 1 };
export const HOLDER = { u: { kind: "a", n: 1 } };

poke(LIT, 2);
peek("lit", LIT);
poke(LIT, 3);
peek("lit", LIT);
poke(CALL, 4);
peek("call", CALL);
poke(NOTAG, 5);
peek("notag", NOTAG);
poke(NULLABLE, 6);
peek("nullable", NULLABLE);
poke(NESTED, 7);
peek("nested", NESTED);
poke(HOLDER.u, 8);
peek("field", HOLDER.u);

function inside() {
  poke(LIT, 9);
  peek("inside", LIT);
}
inside();
console.log((LIT).n, (CALL).n, (HOLDER.u).n);
