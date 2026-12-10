// The Node twin of tests/golden/lang/proxy_array_method_errors_caught.velt; its .out is what Node 22
// prints.
class Boom extends Error {}

const target = [1, 2, 3];
const p = new Proxy(target, {
  get(t, k, r) {
    if (k === "splice") {
      throw new Boom("get splice");
    }
    return Reflect.get(t, k, r);
  },
  set(t, k, v, r) {
    if (v === 99) {
      throw new Boom("set " + String(k));
    }
    if (v === 98) {
      return false;
    }
    return Reflect.set(t, k, v, r);
  },
  deleteProperty(t, k) {
    if (t.length > 4) {
      return false;
    }
    return Reflect.deleteProperty(t, k);
  },
});

function show(e) {
  if (e instanceof Boom) {
    return "Boom " + e.message;
  }
  return `${e}`;
}

try {
  p.push(99);
} catch (e) {
  console.log("push", show(e));
}
console.log(p.push(4), target.join(","));
try {
  p.unshift(98);
} catch (e) {
  console.log("unshift", show(e));
}
console.log(target.join(","));
try {
  p.splice(0, 1);
} catch (e) {
  console.log("splice", show(e));
}
try {
  p.map(5);
} catch (e) {
  console.log("map", show(e));
}
try {
  p.forEach("f");
} catch (e) {
  console.log("forEach", show(e));
}
try {
  p.sort(7);
} catch (e) {
  console.log("sort", show(e));
}
try {
  p.forEach((x) => {
    if (x === 2) {
      throw new Boom("callback " + x);
    }
  });
} catch (e) {
  console.log("callback", show(e));
}
try {
  p.sort((a, b) => {
    throw new RangeError("comparator");
  });
} catch (e) {
  console.log("comparator", show(e));
}
console.log(p.map((x) => x * 10).join(","), p.find((x) => x > 2));

// `pop` writes `length` after deleting the last element: refused once the array is long.
p.push(5);
try {
  p.pop();
} catch (e) {
  console.log("pop", show(e));
}
console.log(target.join(","));

// Out of the functions between the call and the `catch`.
function inner(q, v) {
  return q.push(v);
}
function outer(q, v) {
  return inner(q, v) + 1;
}
try {
  outer(p, 99);
} catch (e) {
  console.log("outer", show(e));
}

// With `finally`, in a loop.
let ran = 0;
for (const v of [6, 99]) {
  try {
    p.push(v);
    console.log("pushed", v);
  } catch (e) {
    console.log("loop", show(e));
  } finally {
    ran++;
  }
}
console.log("finally ran", ran);

// A proxy without traps around one with them: the inner trap's error.
const wrapped = new Proxy(p, {});
try {
  wrapped.push(99);
} catch (e) {
  console.log("wrapped", show(e));
}

// An async function's promise is rejected with it.
async function later(q) {
  await null;
  return q.push(99);
}
later(p).then(
  () => console.log("not reached"),
  (e) => console.log("rejected", show(e)),
);
