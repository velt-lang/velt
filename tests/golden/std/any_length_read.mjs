// Node twin of any_length_read.velt.
function len(x) {
  return x.length;
}

class Sized {
  constructor(n) {
    this.length = n;
  }
}

class Counted {
  items = [1, 2];
  get length() {
    return this.items.length * 10;
  }
}

function kinds(x) {
  return `${typeof x} ${x instanceof Uint8Array} ${Array.isArray(x)} ${JSON.stringify(x)}`;
}

function children(c) {
  if (Array.isArray(c)) {
    return c.map((e) => (typeof e === "string" ? e.length : 1)).length;
  }
  return 0;
}

function main() {
  const nums = [1, 2, 3];
  const strs = ["a", "bc"];
  const objs = [{ a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }];
  const empty = [];
  const nested = [[1], [2, 3]];
  const mixed = [1, "x", null];
  const anyList = mixed;
  console.log(len(nums), len(strs), len(objs), len(empty), len(nested), len(anyList));
  const rec = nums;
  console.log(Object.keys(rec).length, nums == strs, nums == nums, nums != objs);
  const grow = [];
  const held = grow;
  const seen = [];
  for (let i = 0; i < 3; i++) {
    grow.push(i);
    seen.push(len(held));
  }
  held.pop();
  seen.push(len(held));
  console.log(seen.join(","));

  const n = { tag: "n", kids: [] };
  const raw = [n, n, n];
  const view = raw;
  const viewAny = view;
  console.log(len(viewAny), children(raw), children(["ab", "c", n]));
  const view2 = viewAny;
  console.log(len(view2), view2.length);
  raw.push(n);
  console.log(len(viewAny), view.length);

  console.log(len("héllo"), len(""), len(new Uint8Array(5)), len(new Float64Array([1, 2])));
  console.log(len(Buffer.from("abcd")));
  const trap = new Proxy([1, 2, 3], {
    get(t, k) {
      return k === "length" ? 42 : t[k];
    },
  });
  const plain = new Proxy([1, 2], {});
  console.log(len(trap), len(plain));
  const lit = { length: 7 };
  const getter = {
    get length() {
      return 8;
    },
  };
  console.log(len(lit), len(getter), len(new Sized(9)), len(new Counted()));

  console.log(kinds(nums));
  console.log(kinds(empty));
  console.log(kinds(nested));
  console.log(kinds(viewAny));
  console.log(kinds(new Uint8Array([1, 2])));
  console.log(kinds(lit));
  console.log(kinds(new Sized(2)));
  console.log(kinds("ab"));
}
main();
