// The Node twin of tests/golden/lang/any_set_setter_throws.velt; its .out is what Node 22 prints.
function boom(x) {
  if (x > 1) {
    throw new Error(`boom ${x}`);
  }
  return x;
}

class A {
  v = 0;
  plain = 1;
  set w(x) {
    this.v = boom(x);
  }
  get w() {
    return this.v;
  }
}

class B extends A {
  set w(x) {
    this.v = boom(x * 10);
  }
  get w() {
    return this.v;
  }
}

function assign(o, x) {
  o.w = x;
}

function main() {
  const a = new A();
  a.w = 1;
  a.plain = 5;
  console.log(a.w, a.v, a.plain);
  try {
    a.w = 6;
    console.log("not reached");
  } catch (e) {
    console.log("caught", e.message, a.v);
  }
  try {
    assign(a, 7);
  } catch (e) {
    console.log("caught in caller", e.message);
  }
  const b = new B();
  try {
    b.w = 1;
  } catch (e) {
    console.log("caught B", e.message);
  }
  try {
    a.w += 3;
  } catch (e) {
    console.log("caught compound", e.message, a.v);
  }
  const lit = {
    n: 0,
    set w(x) {
      throw new Error(`literal ${x}`);
    },
  };
  try {
    lit.w = 2;
  } catch (e) {
    console.log("caught literal", e.message);
  }
  const k = "w";
  try {
    a[k] = 9;
  } catch (e) {
    console.log("caught any key", e.message);
  }
  [1, 2].forEach((x) => {
    try {
      a.w = x * 4;
    } catch (e) {
      console.log("caught in closure", e.message);
    }
  });
  const target = new A();
  const pa = new Proxy(target, {});
  try {
    pa.w = 3;
  } catch (e) {
    console.log("caught through a proxy", e.message);
  }
  const pr = new Proxy(target, {
    set(t, k, v, r) {
      return Reflect.set(t, k, v);
    },
  });
  try {
    pr.w = 4;
  } catch (e) {
    console.log("caught through a trap's Reflect.set", e.message);
  }
  try {
    Reflect.set(a, "w", 5);
  } catch (e) {
    console.log("caught from Reflect.set", e.message);
  }
  console.log(Reflect.set(a, "w", 1), a.v);
  a.w = 8;
}

main();
