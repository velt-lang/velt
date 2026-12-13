// The Node twin of tests/golden/lang/proxy_std_type_errors_caught.velt (the same program
// without its types).
const KEY = Symbol("k");

function show(label, e) {
  console.log(label, e instanceof TypeError, `${e}`);
}

function deleteFalsish() {
  const p= new Proxy({ n: 1 }, {
    deleteProperty(t, k) {
      return false;
    },
  });
  try {
    delete p.n;
  } catch (e) {
    show("delete", e);
  }
  const k= "n";
  try {
    delete p[k];
  } catch (e) {
    show("delete key", e);
  }
  try {
    delete p[KEY];
  } catch (e) {
    show("delete symbol", e);
  }
}

function symbolSet() {
  const p= new Proxy({}, {
    set(t, k, v, r) {
      return false;
    },
  });
  try {
    p[KEY] = 1;
  } catch (e) {
    show("symbol set", e);
  }
}

function reflectNonObject() {
  const t= 1;
  try {
    Reflect.ownKeys(t);
  } catch (e) {
    show("ownKeys", e);
  }
  try {
    Reflect.getOwnPropertyDescriptor(t, "x");
  } catch (e) {
    show("getOwnPropertyDescriptor", e);
  }
  const n= null;
  try {
    Reflect.deleteProperty(n, "x");
  } catch (e) {
    show("deleteProperty", e);
  }
  try {
    Reflect.defineProperty(n, "x", { value: 1 });
  } catch (e) {
    show("defineProperty", e);
  }
}

function descriptorBoth() {
  const p= new Proxy({}, {});
  const d= { get: () => 1, value: 2 };
  try {
    Reflect.defineProperty(p, "x", d);
  } catch (e) {
    show("descriptor", e);
  }
}

function newProxy() {
  const t= 1;
  const h= {};
  try {
    new Proxy(t, h);
  } catch (e) {
    show("new Proxy target", e);
  }
  const o= {};
  const nh= null;
  try {
    new Proxy(o, nh);
  } catch (e) {
    show("new Proxy handler", e);
  }
}

function main() {
  deleteFalsish();
  symbolSet();
  reflectNonObject();
  descriptorBoth();
  newProxy();
  console.log("end");
}
main();
