// The Node twin of tests/golden/lang/async_override_default_throws.velt; its .out is what Node 22
// prints.
class Base {
  async m(x = 1) {
    return x;
  }
  async n(x = 2, y = "b") {
    return y + x;
  }
}
class Sub extends Base {
  async m(x = 7) {
    if (x > 8) {
      throw new Error("sub " + x);
    }
    return x + 100;
  }
  async n(x = 3, y = "s") {
    if (x < 0) {
      throw new Error("neg");
    }
    return y + x;
  }
}
class SBase {
  q(x = 1) {
    return x;
  }
}
class SSub extends SBase {
  q(x = 7) {
    if (x > 8) {
      throw new Error("ssub " + x);
    }
    return x + 100;
  }
}
async function main() {
  const b = new Sub();
  console.log(await b.m(), await b.m(2));
  const c = b;
  console.log(await c.m(), await c.n(), await c.n(5));
  try {
    await c.m(9);
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    await c.n(-1);
  } catch (e) {
    console.log("caught", (e).message);
  }
  const a = new Sub();
  console.log(await a.m(4), await a.n(1, "z"));
  const base = new Base();
  console.log(await base.m(), await base.n());
  const sb = new SSub();
  console.log(sb.q(), sb.q(2));
  try {
    sb.q(9);
  } catch (e) {
    console.log("caught", (e).message);
  }
}
main();
