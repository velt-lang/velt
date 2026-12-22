// Node twin of for_in_record_rebind.velt.
let table = { a: 1, b: 2, c: 3 };

function swapTable() {
  table = { z: 26 };
}

class Holder {
  rec = { a: 1, b: 2, c: 3 };

  reset() {
    this.rec = { q: 17 };
  }

  walk() {
    const seen = [];
    for (const k in this.rec) {
      seen.push(k);
      this.reset();
    }
    return seen.join(",");
  }
}

function closureAssigns() {
  let r = { a: 1, b: 2, c: 3 };
  const reset = () => {
    r = { x: 9 };
  };
  const seen = [];
  for (const k in r) {
    seen.push(k);
    reset();
  }
  console.log("closure", seen.join(","), JSON.stringify(r));
}

function closureDeletesThenAssigns() {
  let r = { a: 1, b: 2, c: 3 };
  const reset = () => {
    delete r.c;
    r = { x: 9, c: 3 };
  };
  const seen = [];
  for (const k in r) {
    seen.push(k);
    if (k == "a") reset();
  }
  console.log("delete then assign", seen.join(","), JSON.stringify(r));
}

function through(f) {
  f();
}

function closurePassedOn() {
  let r = { one: "1", two: "2" };
  const seen = [];
  for (const k in r) {
    seen.push(k);
    through(() => {
      r = {};
    });
  }
  console.log("passed on", seen.join(","), JSON.stringify(r));
}

function parameter(r) {
  const reset = () => {
    r = { y: 1 };
  };
  const seen = [];
  for (const k in r) {
    seen.push(k);
    reset();
  }
  console.log("parameter", seen.join(","), JSON.stringify(r));
}

function nested() {
  let r = { a: 1, b: 2 };
  const seen = [];
  const inner = () => {
    for (const k in r) {
      seen.push(k);
      through(() => {
        r = { n: 0 };
      });
    }
  };
  inner();
  console.log("nested", seen.join(","), JSON.stringify(r));
}

function moduleVariable() {
  const seen = [];
  for (const k in table) {
    seen.push(k);
    swapTable();
  }
  console.log("module", seen.join(","), JSON.stringify(table));
}

function propertyAssigned() {
  const h = new Holder();
  const seen = [];
  for (const k in h.rec) {
    seen.push(k);
    h.rec = { p: 16 };
  }
  console.log("property", seen.join(","), JSON.stringify(h.rec));
}

function propertyByMethod() {
  const h = new Holder();
  const seen = [];
  for (const k in h.rec) {
    seen.push(k);
    h.reset();
  }
  console.log("property by method", seen.join(","), JSON.stringify(h.rec));
  console.log("this property", new Holder().walk());
}

function notAssigned() {
  const r = { a: 1, b: 2, c: 3 };
  const seen = [];
  for (const k in r) {
    seen.push(k);
    if (k == "a") delete r.b;
  }
  console.log("not assigned", seen.join(","), JSON.stringify(r));
}

async function awaited() {
  let r = { a: 1, b: 2, c: 3 };
  const reset = async () => {
    r = { w: 23 };
  };
  const seen = [];
  for (const k in r) {
    seen.push(k);
    await reset();
  }
  console.log("awaited", seen.join(","), JSON.stringify(r));
}

closureAssigns();
closureDeletesThenAssigns();
closurePassedOn();
parameter({ a: 1, b: 2, c: 3 });
nested();
moduleVariable();
propertyAssigned();
propertyByMethod();
notAssigned();
awaited();
