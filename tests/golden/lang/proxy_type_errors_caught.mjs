// The Node twin of tests/golden/lang/proxy_type_errors_caught.velt; its .out is what Node 22 prints.
"use strict";
class Point {
  x = 1;
}

const KEY = Symbol("k");

function show(label, f) {
  try {
    f();
    console.log(label, "no error");
  } catch (e) {
    console.log(label, "caught", e instanceof TypeError, `${e}`);
  }
}

function main() {
  show("plain set falsish", () => {
    const p = new Proxy({ n: 1 }, { set(t, k, v, r) { return false; } });
    p.n = 2;
  });
  show("typed set falsish", () => {
    const p = new Proxy({ n: 1 }, { set(t, k, v, r) { return false; } });
    p.n = 2;
  });
  show("class proxy set falsish", () => {
    const p = new Proxy(new Point(), { set(t, k, v, r) { return false; } });
    p.x = 2;
  });
  show("symbol set falsish", () => {
    const p = new Proxy({}, { set(t, k, v, r) { return false; } });
    p[KEY] = 1;
  });
  show("Reflect.set falsish", () => {
    const p = new Proxy({ n: 1 }, { set(t, k, v, r) { return false; } });
    console.log(Reflect.set(p, "n", 3));
  });
  show("delete falsish", () => {
    const p = new Proxy({ n: 1 }, { deleteProperty(t, k) { return false; } });
    delete p.n;
  });
  show("ownKeys duplicate", () => {
    const p = new Proxy({}, { ownKeys() { return ["a", "a"]; } });
    console.log(Reflect.ownKeys(p));
  });
  show("ownKeys non-object", () => {
    const p = new Proxy({}, { ownKeys() { return 5; } });
    console.log(Reflect.ownKeys(p));
  });
  show("ownKeys bad name", () => {
    const p = new Proxy({}, { ownKeys() { return [1]; } });
    console.log(Reflect.ownKeys(p));
  });
  show("ownKeys missing length", () => {
    const p = new Proxy([1], { ownKeys() { return ["0"]; } });
    console.log(Reflect.ownKeys(p));
  });
  show("Reflect.getOwnPropertyDescriptor non-object", () => {
    Reflect.getOwnPropertyDescriptor(1, "x");
  });
  show("Reflect.ownKeys non-object", () => {
    Reflect.ownKeys(null);
  });
  show("new Proxy non-object", () => {
    new Proxy(1, {});
  });
  show("new Proxy non-object handler", () => {
    new Proxy({}, null);
  });
  show("descriptor both", () => {
    const p = new Proxy({}, {});
    Reflect.defineProperty(p, "x", { get: () => 1, value: 2 });
  });
  console.log("end");
}
main();
