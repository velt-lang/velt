// Node twin of object_assign_key_order.velt: the types go, `main` is a block.

class Logged {
  log = [];
  _a = 0;
  _b = 0;
  get a() {
    return this._a;
  }
  set a(v) {
    this.log.push(`a=${v}`);
    this._a = v;
  }
  get b() {
    return this._b;
  }
  set b(v) {
    this.log.push(`b=${v}`);
    this._b = v;
  }
}

function keys(r) {
  return Object.keys(r).join(",");
}

{
  const parsed = JSON.parse('{"c":3,"a":1,"b":2}');
  console.log("parsed", Object.keys(parsed).join(","));

  const r1 = Object.assign({}, parsed);
  console.log("assign record", keys(r1));

  const r2 = { z: 0 };
  Object.assign(r2, parsed);
  console.log("assign into existing", keys(r2));

  const second = JSON.parse('{"b":20,"c":30,"a":10}');
  const r3 = Object.assign({}, parsed, second);
  console.log("two sources", keys(r3), r3["a"], r3["b"], r3["c"]);

  const lit = { b: 2, c: 3, a: 1 };
  const r4 = Object.assign({}, lit);
  console.log("literal", keys(r4));

  const r5 = { ...parsed };
  console.log("spread", Object.keys(r5).join(","));

  const r6 = { first: 0, ...parsed, last: 9 };
  console.log("spread between", Object.keys(r6).join(","));

  const o = {};
  Object.assign(o, parsed);
  console.log("optional target", Object.keys(o).join(","));

  const n = JSON.parse('{"x":0,"2":2,"1":1}');
  const r7 = Object.assign({}, n);
  console.log("index keys", keys(r7));

  const ab = JSON.parse('{"b":2,"a":1}');
  const l = new Logged();
  Object.assign(l, ab);
  console.log("setters", l.log.join(" "));

  const r8 = Object.assign({}, { b: 1 }, parsed, { a: 5 });
  console.log("overlap", keys(r8), r8["a"]);

  const f = { q: 1, p: 2 };
  const r9 = Object.assign({}, f);
  console.log("literal order", keys(r9));
}
