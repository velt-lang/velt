// The Node twin of tests/golden/std/json_replacer_undefined_member.velt.
class Box {
  a = undefined;
  b = 1;
}

class Maybe {
  a;
  b = 2;
  c;
}

class RecHolder {
  constructor(d) {
    this.data = d;
  }
}

function marked(k, v) {
  return v === undefined ? `U:${k}` : v;
}

function markedThis(k, v) {
  return v === undefined ? `U:${k}` : v;
}

function show(label, value) {
  console.log(`${label}: ${JSON.stringify(value, marked)} | ${JSON.stringify(value, markedThis)}`);
}

function typed() {
  const box = new Box();
  console.log(`class typed: ${JSON.stringify(box, marked)} | ${JSON.stringify(box, markedThis)}`);
  const opt = { b: 4 };
  console.log(`absent typed: ${JSON.stringify(opt, marked)} | ${JSON.stringify(opt, markedThis)}`);
  const both = { a: undefined, b: 5 };
  console.log(`not optional typed: ${JSON.stringify(both, marked)} | ${JSON.stringify(both, markedThis)}`);
}

function main() {
  show("class field", new Box());
  const later = new Box();
  later.a = 3;
  later.a = undefined;
  show("class field set later", later);
  show("optional fields absent", new Maybe());
  const n = new Maybe();
  n.c = null;
  show("optional field null", n);
  const absent = { b: 2 };
  show("interface absent", absent);
  const present = { a: 1, b: 3 };
  show("interface present", present);
  const both = { a: undefined, b: 3 };
  show("not optional", both);
  const r = { a: undefined, b: 1, c: 2 };
  delete r["c"];
  show("record", r);
  const arr = [1, undefined, 3];
  show("array", arr);
  const nested = { inner: new Box(), list: [new Maybe()] };
  show("nested", nested);
  const opts = { list: [absent, present] };
  show("nested object type", opts);
  typed();

  const rec = { a: 1, b: 2, c: 3 };
  const h = new RecHolder(rec);
  const top = { rec: rec };
  console.log(JSON.stringify(top, (k, v) => {
    if (k === "a") {
      delete h.data["b"];
    }
    return v === undefined ? `gone:${k}` : v;
  }));
  console.log(JSON.stringify(new Box(), (k, v) => v));
}

main();
