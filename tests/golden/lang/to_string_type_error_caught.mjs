// Node twin of to_string_type_error_caught.velt.

function show(what, e) {
  console.log(what, e instanceof TypeError, e.message);
}

function textOf(v) {
  try {
    return `${v}`;
  } catch (e) {
    show("generic template", e);
    return "?";
  }
}

function makeBad() {
  return {
    toString() {
      return {};
    },
    valueOf() {
      return {};
    },
  };
}

function sync() {
  const k = Symbol("k");
  try {
    const sym = k;
    console.log("x".concat(sym));
  } catch (e) {
    show("concat", e);
  }
  try {
    const bad = makeBad();
    console.log("y" + bad);
  } catch (e) {
    show("plus", e);
  }
  try {
    let s = "z";
    const sym = k;
    s += sym;
    console.log(s);
  } catch (e) {
    show("plus assign", e);
  }
  try {
    const sym = k;
    console.log(`${sym}`);
  } catch (e) {
    show("template symbol", e);
  }
  try {
    const bad = makeBad();
    console.log(`${bad}`);
  } catch (e) {
    show("template object", e);
  }
  try {
    const bad = makeBad();
    console.log(String(bad));
  } catch (e) {
    show("String()", e);
  }
  try {
    const xs = [1, k];
    console.log(xs.join("-"));
  } catch (e) {
    show("join", e);
  }
  try {
    const bad = makeBad();
    console.log(bad < 1);
  } catch (e) {
    show("less than", e);
  }
  try {
    const bad = makeBad();
    console.log(bad == 1);
  } catch (e) {
    show("loose equality", e);
  }
  try {
    const bad = makeBad();
    console.log(+bad);
  } catch (e) {
    show("unary plus", e);
  }
  try {
    const bad = makeBad();
    console.log(Number(bad));
  } catch (e) {
    show("Number()", e);
  }
  try {
    console.log(textOf(k));
  } finally {
    console.log("finally ran");
  }
  console.log("after the tries");
}

async function later() {
  await Promise.resolve();
  const sym = Symbol("a");
  try {
    console.log("async " + sym);
  } catch (e) {
    show("async", e);
  }
}

sync();
await later();
console.log("done");
