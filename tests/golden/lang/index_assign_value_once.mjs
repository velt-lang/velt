// The value of `a[i] = v` is `v`, with the array and the index evaluated once, before `v` (#5488).
// The index may be the array's length, or be read from what the write changes, and `v` may put
// another array in the variable's place.
const add = (q) => (q[q.length] = "text");
const q = [];
console.log(add(q), q.length, (q[q.length] = "a") + (q[q.length] = "b"), q);
console.log((q[q.length] = q[q.length] = "same"), q);

const uni = [];
console.log((uni[uni.length] = 4), (uni[uni.length] = "s"), uni);
const opt = [];
console.log((opt[opt.length] = undefined), (opt[opt.length - 1] ??= 3), opt);
const nested = { rows: [[1]] };
console.log((nested.rows[0][nested.rows[0].length] = 2), nested.rows);

// The index is an element the write changes.
const at = [0, 7, 8, 9];
console.log((at[at[0]] = 2), at, (at[at[0]] += 2), at);

// An index with an effect.
let i = 0;
let calls = 0;
const next = () => calls++;
const nums = [10, 20, 30];
const list = () => {
  calls++;
  return nums;
};
console.log((nums[i++] = 5), (nums[i++] += 5), i, nums);
console.log((nums[next()] = 6), (list()[2] = 7), (list()[2] += 1), calls, nums);
i = 0;
console.log((nums[i++] ||= 1), (nums[i++] &&= 0), (nums[1] ||= 3), i, nums);
console.log((nums[i] = i = 0), i, nums);

// Another array put in the variable's place by the value or the index.
let cur = [1, 2];
const old = cur;
const swap = (v) => {
  cur = [8, 9];
  return v;
};
console.log((cur[0] = swap(5)), cur, old);
cur = old;
console.log((cur[0] += swap(5)), cur, old);
cur = old;
console.log((cur[swap(1)] = 4), cur, old);
const box = { list: [1, 2] };
const held = box.list;
const change = () => {
  box.list = [8];
  return 6;
};
console.log((box.list[0] = change()), box.list, held);

// Records.
let rec = { a: 1 };
const first = rec;
const other = () => {
  rec = { z: 1 };
  return 3;
};
const key = () => "k" + calls++;
console.log((rec[key()] = 1), (rec[key()] ??= 2), (rec["a"] += 2), calls, rec);
console.log((rec["b"] = other()), rec, first);

// A getter, or a `valueOf`, in the index or the value that puts another array in the field.
class Grid {
  cells = [1, 2, 3];
  typed = new Float64Array([1, 2, 3]);
  row = 0;
  box = null;
  constructor() {
    this.box = { valueOf: () => this.swap() };
  }
  swap() {
    this.cells = [7, 8, 9];
    this.typed = new Float64Array([7, 8, 9]);
    return 10;
  }
  get next() {
    this.swap();
    return this.row;
  }
  get size() {
    return this.swap() + 1;
  }
  put(kind) {
    this.cells = [1, 2, 3];
    this.typed = new Float64Array([1, 2, 3]);
    const { cells, typed } = this;
    switch (kind) {
      case 0:
        return [(this.cells[this.next] = 5), cells.join(), this.cells.join()];
      case 1:
        return [(this.typed[this.next] = 5), typed.join(), this.typed.join()];
      case 2:
        return [(this.cells[0] = (this.size + 1) * 2), cells.join(), this.cells.join()];
      case 3:
        return [(this.cells[1] = Math.abs(-this.size)), cells.join(), this.cells.join()];
      default:
        return [(this.cells[2] = this.box - 4), cells.join(), this.cells.join()];
    }
  }
}

const grid = new Grid();
for (const kind of [0, 1, 2, 3, 4]) {
  console.log(grid.put(kind).join(" "));
}

// The whole path to the array is evaluated first, whatever it goes through.
class Table {
  rows = [{ cells: [1, 2, 3] }];
  grid = [[1, 2], [3, 4]];
  byName = { a: { pair: [[1, 2, 3], 0] } };
  zero = 0;
  swap() {
    this.rows = [{ cells: [7, 8, 9] }];
    this.grid = [[7, 8], [9, 9]];
    this.byName = { a: { pair: [[7, 8, 9], 0] } };
    return 1;
  }
  get next() {
    return this.swap();
  }
}

const table = new Table();
const before = { rows: table.rows, grid: table.grid, byName: table.byName };
const show = (value) => {
  console.log(value, before.rows, before.grid, before.byName.a);
  console.log("  now", table.rows, table.grid, table.byName.a);
  table.rows = before.rows;
  table.grid = before.grid;
  table.byName = before.byName;
};
show((table.rows[0].cells[table.next] = 5));
show((table.grid[table.zero][0] = table.swap() + 5));
show((table.grid[table.next][table.zero] += 10));
show((table.byName["a"].pair[0][table.swap()] = 4));

// `??=`, `||=` and `&&=` read their target and write it: a getter in it runs once, as a statement
// and as a value.
class Counted {
  cells = [0, 2, 0];
  reads = 0;
  get next() {
    this.reads++;
    return 0;
  }
  get list() {
    this.reads += 10;
    return this.cells;
  }
  replace() {
    this.cells = [7, 8, 9];
    return 1;
  }
}

const counted = new Counted();
const original = counted.cells;
counted.cells[counted.next] ||= 4;
counted.cells[(counted.next + 1) % 3] &&= 5;
counted.list[2] ||= 6;
console.log(original, counted.reads);
counted.cells[counted.replace()] &&= counted.next + 9;
console.log(original, counted.cells, counted.reads);
console.log((counted.list[counted.next] &&= 3), counted.cells, counted.reads);
