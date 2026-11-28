// Node twin of array_write_at_length.velt: the same program with its types removed.
class Point {
  x = 0;
  constructor(x) {
    this.x = x;
  }
}

class Bag {
  items = [];
}

const shared = [];
const order = [];

function idx(xs) {
  order.push("index");
  return xs.length;
}

function val(s) {
  order.push("value");
  return s;
}

function main() {
  const nums = [];
  for (let i = 0; i < 5; i++) {
    nums[nums.length] = i * i;
  }
  console.log(nums.length, nums.join(","));
  nums[0] = 7;
  nums[nums.length - 1] = 8;
  console.log(nums.join(","));

  const strs = ["a"];
  strs[1] = "b";
  strs[strs.length] = strs[0] + strs[1];
  console.log(strs.length, strs.join("|"));

  const pts = [];
  pts[0] = new Point(1);
  pts[pts.length] = new Point(2);
  pts[1] = new Point(3);
  console.log(pts.length, pts.map((p) => p.x).join(","));

  const grid = [];
  grid[0] = [1];
  grid[grid.length] = [2, 3];
  console.log(grid.length, JSON.stringify(grid));

  const flags = [];
  flags[0] = true;
  flags[1] = !flags[0];
  console.log(flags.length, flags.join(","));

  const bag = new Bag();
  for (let i = 0; i < 3; i++) {
    bag.items[bag.items.length] = `item${i}`;
  }
  console.log(bag.items.length, bag.items.join(","));

  shared[0] = 1.5;
  shared[shared.length] = 2.5;
  console.log(shared.length, shared.join(","));

  const xs = [];
  xs[idx(xs)] = val("v");
  console.log(xs.length, xs[0], order.join(","));
}
main();
