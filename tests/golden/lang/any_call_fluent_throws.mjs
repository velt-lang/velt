// The Node twin of tests/golden/lang/any_call_fluent_throws.velt; its .out is what Node 22 prints.
function boom(x) {
  if (x > 1) {
    throw new Error(`boom ${x}`);
  }
  return x;
}

class A {
  v = 0;
  setX(x) {
    this.v = boom(x);
    return this;
  }
  async later(x) {
    this.v = boom(x);
    return this;
  }
}

class B extends A {
  setX(x) {
    this.v = boom(x + 1);
    return this;
  }
}

async function main() {
  const a = new A();
  console.log(a.setX(1).v, a.setX(0).setX(1).v);
  try {
    a.setX(1).setX(2);
    console.log("not reached");
  } catch (e) {
    console.log("caught", e.message, a.v);
  }
  try {
    a.setX(3);
  } catch (e) {
    console.log("caught", e.message);
  }
  const b = new B();
  try {
    b.setX(0).setX(1);
  } catch (e) {
    console.log("caught B", e.message, b.v);
  }
  try {
    await a.later(7);
  } catch (e) {
    console.log("caught async", e.message);
  }
  const s = new B();
  try {
    s.setX(1);
  } catch (e) {
    console.log("caught iface", e.message);
  }
  const base = new B();
  try {
    base.setX(1).setX(0);
  } catch (e) {
    console.log("caught virtual", e.message);
  }
  a.setX(8);
}

main();
