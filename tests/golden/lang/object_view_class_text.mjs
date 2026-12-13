// Node twin of object_view_class_text.velt.
class B {
  x = 1;
}
class S extends B {
  toString() {
    return "S" + this.x;
  }
}
class N {
  n = 5;
}
class NV extends N {
  valueOf() {
    return this.n * 10;
  }
}
class Tag {
  y = 1;
  get [Symbol.toStringTag]() {
    return "Tag";
  }
}
class E2 extends Error {
  code = 1;
}

function main() {
  const a = new S();
  const v = a;
  v.x = 2;
  console.log(`${v}`, String(v), v + "", a.x);
  const ns = [new NV()];
  const w = ns[0];
  console.log(w + "", `${w}`);
  const t = new Tag();
  t.y = 3;
  console.log(`${t}`, String(t));
  const e = new E2("boom");
  e.code = 7;
  console.log(e.code, e.message, `${e}`);
  const plain = { x: 9 };
  const pv = plain;
  console.log(`${pv}`, pv + "", String(pv));
}

main();
