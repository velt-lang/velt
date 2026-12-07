// A value typed as a class without `valueOf()` that holds a subclass with one: `a + ""`,
// `"" + a` and `+=` call the subclass's first (the hint "default"), while `${a}`, `String(a)`
// and `join` call `toString()` first, as Node does (#4494). Also `| null`, optional
// parameters, fields, call results, generic classes, an override of the subclass's
// `valueOf()`, a subclass of `Error` and generic subclasses (each instantiation's own).
class A {
  n = 1;
}

class V extends A {
  valueOf()         {
    return 42;
  }
  toString()         {
    return "V!";
  }
}

class V2 extends A {
  valueOf()         {
    return 7;
  }
}

class V3 extends V2 {
  toString()         {
    return "V3";
  }
}

class V4 extends V {
           valueOf()         {
    return 4;
  }
}

class T extends A {
  toString()         {
    return "T";
  }
}

class E extends Error {
  valueOf()         {
    return 5;
  }
}

function f(a   ) {
  console.log(`${a}`, String(a), a + "", "" + a, [a].join());
}

function g   (x   )         {
  return "" + x;
}

function h(a          )         {
  return "<" + a;
}

f(new V());
f(new V2());
f(new V3());
f(new V4());
f(new T());
f(new A());
console.log(g   (new V()), g   (new V2()), g   (new T()));
console.log(h(new V()), h(null), h(new T()));
let s = "x";
const a    = new V2();
s += a;
console.log(s);
const e        = new E("m");
console.log("" + e, `${e}`);

function u(a    )         {
  return a + "|";
}

console.log(u(new V()), u(), u(new A()));

class Box {
  a    = new V2();
}

const b = new Box();
console.log(b.a + "!", "" + b.a);

function mk()    {
  return new V();
}

console.log(mk() + "", [new V(), new A(), new V2()].map((x   ) => x + "").join(" "));

class G    {
  v   ;
  constructor(v   ) {
    this.v = v;
  }
}

class GV    extends G    {
  valueOf()         {
    return 9;
  }
}

const gg            = new GV        ("s");
console.log(gg + "", `${gg}`);

// Generic subclasses of a class that is not generic: each instantiation's own `valueOf()`,
// through a generic chain, an override in a generic subclass, a generic base, an array of the
// base class and after an `await`.
class K    extends A {
  t   ;
  constructor(t   ) {
    super();
    this.t = t;
  }
  valueOf()         {
    return 9;
  }
  toString()         {
    return "K!";
  }
}
class K2    extends A {
  t   ;
  constructor(t   ) {
    super();
    this.t = t;
  }
  valueOf()         {
    return 3;
  }
}
class M    extends A {
  m   ;
  constructor(m   ) {
    super();
    this.m = m;
  }
}
class KM    extends M    {
  constructor(m   ) {
    super(m);
  }
  valueOf()         {
    return "km";
  }
}
class KO    extends K    {
  constructor(t   ) {
    super(t);
  }
           valueOf()         {
    return 10;
  }
}
class GB    {
  g   ;
  constructor(g   ) {
    this.g = g;
  }
}
class GBV    extends GB    {
  constructor(g   ) {
    super(g);
  }
  valueOf()          {
    return true;
  }
}
class GBW    extends GB    {
  constructor(g   ) {
    super(g);
  }
  toString()         {
    return "GW";
  }
}
f(new K        (1));
f(new K2        ("s"));
f(new KM        (2));
f(new KO         (true));
const ks      = [new K        (1), new K2        ("s"), new A()];
console.log(ks.map((x   ) => x + "").join(" "));
console.log(h(new K2        (5)), h(null));
function gb(b            )         {
  return b + "|" + `${b}`;
}
console.log(gb(new GBV        ("x")), gb(new GBW        ("y")), gb(new GB        ("z")));
async function later(a   )                  {
  await Promise.resolve(0);
  return a + "!";
}
later(new K        (1)).then((s        ) => console.log(s));
