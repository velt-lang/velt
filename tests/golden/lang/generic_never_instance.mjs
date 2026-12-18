// Node twin of generic_never_instance.velt.
function read(x) {
  if (x) {
    return x.m() + x.a;
  }
  return "none";
}
console.log(read(null));

function write(x) {
  if (x) {
    x.a = 5;
    x.a += 1;
    return x.a;
  }
  return 0;
}
console.log(write(null));

function element(t, i) {
  if (t) {
    t[0] = "z";
    return t[0] + String(i);
  }
  return "none";
}
console.log(element(false, 0));
console.log(element(["a", 1], 2));

class Box {
  constructor(v) {
    this.v = v;
  }
  get() {
    return this.v ? this.v.a : -1;
  }
}
console.log(new Box(null).get());
console.log(new Box({ a: 3 }).get());

async function later(key) {
  const k = key();
  if (k === undefined) {
    return "off";
  }
  await Promise.resolve();
  return k[0].k;
}
console.log(await later(() => undefined));

class Base {
  constructor() {
    this.n = 1;
  }
  get() {
    return this.n;
  }
}
function call(x) {
  if (x !== undefined) {
    return x.get() + x.n;
  }
  return -1;
}
console.log(call(undefined));
console.log(call(new Base()));

class Sub extends Base {
  get() {
    return 10;
  }
}
console.log(call(new Sub()));
const asBase = new Sub();
console.log(call(asBase));
