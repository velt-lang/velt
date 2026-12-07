// A value typed as a class without `valueOf()` that holds a generic subclass whose `valueOf()`
// returns its type parameter: `a + ""` calls it, and writes its result when that is a primitive
// for the instantiation (`KS<number>`, `KS<boolean>`, `KS<string>`); for an object result
// (`KS<A>`, `KS<number[]>`) JS goes on to `toString()`. No other class here declares a
// `valueOf()` returning a primitive (#4494).
class A {
  n = 1;
}

class B extends A {
  toString()         {
    return "B!";
  }
}

class KS    extends B {
  t   ;
  constructor(t   ) {
    super();
    this.t = t;
  }
  valueOf()    {
    return this.t;
  }
}

function f(a   )         {
  return a + "";
}

console.log(f(new KS        (1)), f(new KS   (new A())), f(new KS          ([1, 2])), f(new KS         (false)));
const x    = new KS        (2);
console.log("2" + x + 1);
console.log(f(new KS        ("s")), `${x}`, String(x), [x].join());

function g(a          )         {
  return "<" + a;
}
console.log(g(new KS        (5)), g(null), g(new B()));

let acc = "";
const xs      = [new KS        (3), new A(), new KS        ("t"), new B()];
for (const v of xs) {
  acc += v;
  acc += ";";
}
console.log(acc);
