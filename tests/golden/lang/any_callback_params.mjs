// A function passed through `any` to a function or method that takes a function of another type
// (`() => number` for a `() => unknown`), as TypeScript and Node take it: a method, an object's
// function, a function held as `any`. What it throws reaches the caller's `catch`.
class P {
  a(f) {
    return f();
  }
  b(f) {
    return f(3);
  }
  async c(f) {
    return await f();
  }
  d(f) {
    return f ? f() : "none";
  }
  e(f, g = () => "dg") {
    return (f ? f() : -1) + g();
  }
  f(o) {
    return [o.cb(), o.n].join();
  }
  static s(f) {
    return f();
  }
}
const p = new P();
console.log(p.a(() => 42), p.b((x) => "v" + x), p.b(() => "none"), p.d(() => "d"), p.d());
console.log(p.e(null), p.e(() => 1), p.e(() => 2, () => "g"), p.f({ cb: () => 7, n: 8 }));
const o = {
  a(f) {
    return f();
  },
  g: (f) => f(4),
};
console.log(o.a(() => 42), o.g((x) => "n" + x));
function run(f) {
  return f();
}
const g = run;
const h = run;
console.log(g(() => 42), (h)(() => "h"));
const fs = [run, (f) => f("x", "y")];
console.log(fs[0](() => [1].length), fs[1]((a) => a === "x"));
let n = 0;
const bump = () => {
  n++;
};
p.a(bump);
g(bump);
console.log(n);
try {
  p.a(() => {
    throw new Error("cb");
  });
} catch (e) {
  console.log((e).message);
}
async function first() {
  console.log(await p.c(async () => 42), await p.c(() => Promise.resolve("r")));
}
async function two(
  f,
  g,
  h,
) {
  let out = "";
  try {
    await f();
  } catch (e) {
    out += (e).message;
  }
  try {
    out += g();
  } catch (e) {
    out += (e).message;
  }
  try {
    if (h) {
      out += h(1);
    }
  } catch (e) {
    out += (e).message;
  }
  return out;
}
const both = two;
const pair = {
  two: (f, g) => {
    try {
      return f() + g();
    } catch (e) {
      return "c " + (e).message;
    }
  },
};
async function second() {
  console.log(
    await both(
      async () => {
        throw new Error("a");
      },
      () => {
        throw new Error("b");
      },
      () => {
        throw new Error("c");
      },
    ),
  );
  console.log(
    await both(
      () => {
        throw new Error("s");
      },
      () => "g",
    ),
  );
  console.log(
    pair.two(() => "x", () => 1),
    pair.two(
      () => {
        throw new Error("t");
      },
      () => 1,
    ),
    pair.two(
      () => "x",
      () => {
        throw new Error("u");
      },
    ),
  );
}
first().then(second);
