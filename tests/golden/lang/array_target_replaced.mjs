// Node twin of array_target_replaced.velt.
const a1 = ["a0", "a1"];
const a2 = ["b0", "b1"];
let arr = a1;
function swap() { arr = a2; return "y"; }

const n1 = [1, 2];
const n2 = [10, 20];
let narr = n1;
function nswap() { narr = n2; return 5; }

const s1 = ["s0", "s1"];
const s2 = ["t0", "t1"];
let sarr = s1;
function sswap() { sarr = s2; return "z"; }

const e1 = ["e0"];
const e2 = ["f0"];
let earr = e1;
function eswap() { earr = e2; return "w"; }

class H { xs = ["h0"]; }
let h = new H();
const h0 = h;
function hswap() { h = new H(); h.xs[0] = "new"; return "z"; }

class Bag { items = ["a", "b"]; }
const bag = new Bag();
const oldItems = bag.items;
function bswap() { bag.items = ["q", "r", "s"]; return "x"; }

let mod = [1, 2];
const oldMod = mod;
function mswap() { mod = [7, 8, 9]; return 3; }

function main() {
  arr[0] += swap();
  console.log(a1.join(","), a2.join(","));
  narr[0] += nswap();
  console.log(n1.join(","), n2.join(","));
  sarr[0] = sarr[0] + sswap();
  console.log(s1.join(","), s2.join(","));
  earr[0] = eswap();
  console.log(e1.join(","), e2.join(","));
  h.xs[0] += hswap();
  console.log(h0.xs.join(","), h.xs.join(","));
  let ys = ["a", "b"];
  const old = ys;
  ys[0] += `${(ys = ["c", "d"]).length}`;
  console.log(old.join(","), ys.join(","));
  let zs = [1, 2];
  const zold = zs;
  zs[0] = (zs = [7, 8, 9]).length;
  console.log(zold.join(","), zs.join(","));
  bag.items[1] = bswap();
  console.log(oldItems.join(","), bag.items.join(","));
  mod[0] = mswap();
  console.log(oldMod.join(","), mod.join(","));
  // At the length: the append goes to the old array too.
  const itemsBefore = bag.items;
  bag.items[bag.items.length] = bswap();
  console.log(itemsBefore.join(","), bag.items.join(","));
  const modBefore = mod;
  mod[mod.length] = mswap();
  console.log(modBefore.join(","), mod.join(","));
}
main();
