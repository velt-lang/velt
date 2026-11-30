// The Node twin of captured_cell_nested_writes.velt.

function attempt(f) {
  console.log(f());
}

function apply(xs, r) {
  let s = 0;
  for (const x of xs) {
    s += r(x);
  }
  return s;
}

function replacer() {
  let once = 0;
  attempt(() =>
    JSON.stringify([1, 2], (k, v) => {
      once = once + 1;
      return v;
    }),
  );
  console.log(`replacer calls ${once}`);
}

function readsAfter() {
  let n = 10;
  attempt(() => {
    const s = apply([1, 2, 3], (v) => {
      n = n + v;
      return v;
    });
    return `${s} ${n}`;
  });
  console.log(`after ${n}`);
}

function flag() {
  let seen = false;
  const outer = () =>
    apply([4], (v) => {
      seen = true;
      return v * 2;
    });
  console.log(`${outer()} ${seen}`);
}

function threeLevels() {
  let total = 0;
  attempt(() => {
    total = total + 100;
    apply([1], (v) => {
      apply([2, 3], (w) => {
        total = total + w;
        return w;
      });
      total = total + v;
      return v;
    });
    return `inside ${total}`;
  });
  console.log(`outside ${total}`);
}

function text() {
  let log = "";
  attempt(() => {
    apply([1, 2], (v) => {
      log = log + `<${v}>`;
      return v;
    });
    return `log ${log}`;
  });
  console.log(`end ${log}`);
}

replacer();
readsAfter();
flag();
threeLevels();
text();
