// A comparator may throw: the error leaves the sort, and the array is as it was, as in Node (#7066).
// Short arrays and long ones, elements with and without references, at the first, a middle and the
// last comparison.
class Item {
  k: number;
  name: string;
  constructor(k: number, name: string) {
    this.k = k;
    this.name = name;
  }
}

let calls = 0;
let stop = -1;

function tick(): void {
  calls++;
  if (calls === stop) {
    throw new Error(`at ${calls}`);
  }
}

function check<T>(make: () => T[], show: (x: T) => string, sort: (xs: T[]) => void): string {
  calls = 0;
  stop = -1;
  const sorted = make();
  sort(sorted);
  const total = calls;
  const before = make().map(show).join();
  let same = 0;
  const places = [1, Math.floor(total / 2), total];
  for (const at of places) {
    const xs = make();
    calls = 0;
    stop = at;
    try {
      sort(xs);
    } catch (e) {
      same += e.message === `at ${at}` && xs.map(show).join() === before ? 1 : 0;
    }
  }
  return `${same} ${show(sorted[0])}`;
}

for (const n of [3, 13, 14, 20, 21, 100, 1000]) {
  const ids: number[] = [];
  for (let i = 0; i < n; i++) {
    ids.push((i * 7919 + 5) % 1009);
  }
  const texts = check(
    () => ids.map((i) => `s${i}`),
    (x) => x,
    (xs) => {
      xs.sort((a, b) => {
        tick();
        return a < b ? -1 : a > b ? 1 : 0;
      });
    },
  );
  // Captures nothing: sorted in place where it is short.
  const numbers = check(
    () => ids.slice(),
    (x) => String(x),
    (xs) => {
      xs.sort((a, b) => {
        tick();
        return a - b;
      });
    },
  );
  const items = check(
    () => ids.map((i) => new Item(i, `n${i}`)),
    (x) => x.name,
    (xs) => {
      xs.sort((a, b) => {
        tick();
        return b.k - a.k;
      });
    },
  );
  const f = new Float64Array(ids);
  try {
    f.sort((a, b) => {
      throw new Error("floats");
    });
  } catch (e) {
    console.log(n, texts, numbers, items, e.message, f.join() === ids.join());
  }
}

// However the comparator is given.
function thrower(a: string, b: string): number {
  throw new Error("named");
}

class Orders {
  by(a: string, b: string): number {
    throw new Error("method");
  }
}

const inner = (a: string, b: string): number => {
  throw new Error("const");
};

function outside(xs: string[], cmp?: (a: string, b: string) => number): string[] {
  return xs.sort(cmp);
}

function made(k: number): (a: string, b: string) => number {
  return (a, b) => {
    if (k > 0) {
      throw new Error("made");
    }
    return 0;
  };
}

function go(what: string, sort: (xs: string[]) => void): void {
  const xs = ["b" + String(what.length), "c", "a"];
  try {
    sort(xs);
    console.log(what, "sorted", xs);
  } catch (e) {
    console.log(what, e.message, xs);
  }
}

const orders = new Orders();
go("const", (xs) => {
  xs.sort(inner);
});
go("named", (xs) => {
  xs.sort(thrower);
});
go("method", (xs) => {
  xs.sort((a, b) => orders.by(a, b));
});
go("param", (xs) => {
  outside(xs, thrower);
});
go("no param", (xs) => {
  outside(xs);
});
go("made", (xs) => {
  xs.sort(made(1));
});
go("either", (xs) => {
  xs.sort(xs.length > 2 ? thrower : inner);
});
go("copy", (xs) => {
  xs.toSorted(thrower);
});
const anys: any[] = ["b", "a"];
try {
  anys.sort((a, b) => thrower(a, b));
} catch (e) {
  console.log(e.message, anys);
}
