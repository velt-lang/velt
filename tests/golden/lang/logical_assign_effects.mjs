
class Box {
  v = null;
  n = 0;
}

let calls = 0;

function key() {
  calls++;
  return 0;
}

const boxes = [new Box(), new Box()];

function pick(i) {
  calls++;
  return boxes[i];
}

async function slot(n) {
  calls++;
  return n;
}

async function more() {
  const grid = [[undefined, 1], [2, undefined]];
  let r = 0;
  let c = 0;
  grid[r++][c++] ??= 10;
  grid[r++][c++] ??= 20;
  console.log(grid, r, c);

  const rec = {};
  const name = () => {
    calls++;
    return "k";
  };
  rec[name()] ??= 1;
  rec[name()] ??= 2;
  rec[name()] ||= 3;
  console.log(rec, calls);

  const holes = [undefined];
  holes[await slot(0)] ??= "set";
  holes[await slot(0)] ??= "again";
  console.log(holes, calls);

  const bits = [false, true];
  let p = 0;
  const v1 = (bits[p++] ||= true);
  const v2 = (bits[p++] &&= false);
  console.log(v1, v2, bits, p);
  const text = [null];
  const s = (text[key()] ??= "x") + (text[key()] ??= "y");
  console.log(s, text, calls);
}

async function main() {
  const q = [undefined, 2];
  let i = 0;
  q[i++] ??= 7;
  console.log(q, i);
  q[i++] ??= 9;
  console.log(q, i);

  const xs = [null];
  xs[key()] ??= 5;
  xs[key()] ??= 6;
  console.log(xs, calls);

  pick(0).v ??= 3;
  pick(0).v ??= 4;
  pick(1).n ||= 8;
  pick(1).n &&= 2;
  console.log(boxes[0].v, boxes[1].n, calls);

  const flags = [true, false];
  let k = 0;
  flags[k++] &&= false;
  flags[k++] ||= true;
  console.log(flags, k);

  const r = (q[0] ??= 1) + (xs[key()] ??= 0);
  console.log(r, calls);
  await more();
}

main();
