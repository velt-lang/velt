// Node twin of views_table.velt: the casts are no-ops in TypeScript.
class Thing {
  extra = "x";
  constructor(id) {
    this.id = id;
  }
}

const N = 100;

function things() {
  const out = [];
  for (let i = 0; i < N; i++) {
    out.push(new Thing(i));
  }
  return out;
}

function objectViews(objs) {
  const vs = objs.map((o) => o);
  let same = 0;
  for (let i = 0; i < N; i++) {
    if (objs[i] === vs[i]) {
      same++;
    }
  }
  const kept = vs.filter((_, i) => i % 2 === 0);
  vs.length = 0;
  let again = 0;
  let found = 0;
  for (let i = 0; i < N; i++) {
    const v = objs[i];
    if (v === objs[i]) {
      again++;
    }
    if (i % 2 === 0 && v === kept[Math.trunc(i / 2)]) {
      found++;
    }
  }
  kept[3].id = 1000;
  console.log(`objects: ${same} same, ${again} again, ${found} kept, write ${objs[6].id}`);
}

function recordViews(objs) {
  const rs = objs.map((o) => o);
  const half = rs.filter((_, i) => i % 3 === 0);
  rs.length = 0;
  let same = 0;
  for (let i = 0; i < N; i++) {
    const r = objs[i];
    if (r === objs[i] && (i % 3 !== 0 || r === half[Math.trunc(i / 3)])) {
      same++;
    }
  }
  half[1]["id"] = 2000;
  console.log(`records: ${same} same, write ${objs[3].id}`);
}

function arrayViews() {
  const arrays = [];
  for (let i = 0; i < N; i++) {
    arrays.push([`a${i}`, `b${i}`]);
  }
  const strs = arrays.map((a) => a);
  const mixed = arrays.map((a) => a);
  let same = 0;
  for (let i = 0; i < N; i++) {
    const s = arrays[i];
    const m = arrays[i];
    if (s === strs[i] && m === mixed[i] && s[1] === `b${i}` && m[0] === `a${i}`) {
      same++;
    }
  }
  const odd = strs.filter((_, i) => i % 2 === 1);
  strs.length = 0;
  mixed.length = 0;
  let again = 0;
  for (let i = 0; i < N; i++) {
    const s = arrays[i];
    if (s === arrays[i] && (i % 2 === 0 || s === odd[Math.trunc(i / 2)])) {
      again++;
    }
  }
  odd[0][0] = "w";
  console.log(`arrays: ${same} same, ${again} again, write ${arrays[1][0]}`);
}

const p = new Proxy({ id: -1 }, {});
console.log(`proxy: ${p.id}`);
const objs = things();
objectViews(objs);
recordViews(objs);
arrayViews();
objectViews(objs);
