// A handler type that allows an async handler, `() => void | Promise<void>` (Velt reads
// `T | void` as `T | undefined`), takes one that gives nothing: an arrow whose expression body
// gives nothing (`() => c.set(1)`), a `() => void` value, and one taking fewer parameters, in an
// optional field and as a parameter, as TypeScript does (#4964, #4965). Each gives `undefined`
// after it runs.
class Counter {
  n = 0;
  set(v) {
    this.n = v;
  }
}


async function fire(p) {
  if (p.onClick !== undefined) {
    const r = p.onClick();
    console.log("onClick gave", r === undefined ? "undefined" : "a promise");
    await r;
  }
  if (p.onKey !== undefined) {
    await p.onKey(7);
  }
}

function takeU(h) {
  h();
}

function wait(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function main() {
  const c = new Counter();
  await fire({ onClick: () => c.set(c.n + 1) });
  await fire({ onClick: async () => {
    await wait(1);
    c.set(c.n + 10);
  } });
  const add = () => {
    c.set(c.n + 100);
  };
  await fire({ onClick: add });
  const key = (x) => {
    c.set(c.n + x);
  };
  await fire({ onKey: key });
  await fire({ onKey: add });
  await fire({ onKey: (x) => c.set(c.n + x * 1000) });
  const mk = () => () => c.set(c.n + 1);
  await fire({ onClick: mk() });
  takeU(() => console.log("required parameter, expression body"));
  takeU(add);
  console.log(c.n);
}

main();
