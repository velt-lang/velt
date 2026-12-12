// The Node twin of tests/golden/lang/proxy_set_falsish_caught.velt (the same program without
// its types).
class Box {
  n = 1;
}

function refusing() {
  return new Proxy({ n: 1 }, {
    set(t, k, v, r) {
      return false;
    },
  });
}

function show(label, e) {
  console.log(label, e instanceof TypeError, `${e}`);
}

function plainWrite() {
  const p= refusing();
  try {
    p.n = 2;
  } catch (e) {
    show("plain", e);
  }
}

function keyWrite() {
  const p= refusing();
  const k= "dyn";
  try {
    p[k] = 1;
  } catch (e) {
    show("key", e);
  }
}

function typedWrite() {
  const p = new Proxy({ n: 1 }, {
    set(t, k, v, r) {
      return false;
    },
  });
  try {
    p.n = 2;
  } catch (e) {
    show("typed", e);
  }
  console.log("typed n", p.n);
}

function classWrite() {
  const p = new Proxy(new Box(), {
    set(t, k, v, r) {
      return false;
    },
  });
  try {
    p.n += 5;
  } catch (e) {
    show("class", e);
  }
  console.log("class n", p.n);
}

function literalKeyWrite() {
  const p = refusing();
  try {
    p["a b"] += 1;
  } catch (e) {
    show("literal key", e);
  }
}

function compound() {
  const p= refusing();
  try {
    p.n += 1;
  } catch (e) {
    show("compound", e);
  }
  try {
    p.n++;
  } catch (e) {
    show("increment", e);
  }
}

async function asyncWrite() {
  const p= refusing();
  try {
    await Promise.resolve(1);
    p.n = 2;
  } catch (e) {
    show("async", e);
  }
}

function finallyWrite() {
  const p= refusing();
  try {
    try {
      console.log("finally: body");
    } finally {
      p.n = 3;
    }
  } catch (e) {
    show("finally", e);
  }
}

function loop() {
  const p= refusing();
  let caught = 0;
  for (let i = 0; i < 1000; i++) {
    try {
      p.n = i;
    } catch (e) {
      if (e instanceof TypeError) {
        caught++;
      }
    }
  }
  console.log("loop caught", caught);
}

function accepted() {
  const p = new Proxy({ n: 1 }, {
    set(t, k, v, r) {
      t[k] = v;
      return true;
    },
  });
  try {
    p.n = 9;
  } catch (e) {
    show("accepted", e);
  }
  console.log("accepted n", p.n);
}

async function main() {
  plainWrite();
  keyWrite();
  literalKeyWrite();
  typedWrite();
  classWrite();
  compound();
  await asyncWrite();
  finallyWrite();
  loop();
  accepted();
  console.log("end");
}
main();
