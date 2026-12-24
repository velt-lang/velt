// The program of const_read_object_kept.velt without its types.
class Box {
  mid;
  constructor(mid){
    this.mid = mid;
  }
}
function top(i) {
  return {
    mid: {
      tag: `tag of ${i}, long enough to allocate`,
      n: i
    },
    k: i
  };
}
function churn() {
  let t = 0;
  for(let i = 0; i < 50; i++)t += top(i).mid.n;
  return t;
}
const reg = [];
const boxes = [];
const ks = [];
function dropAll() {
  reg.length = 0;
  boxes.length = 0;
  churn();
}
function pushed(o, run) {
  const m = o.mid;
  ks.push(m);
  run();
  const r = ks[0].tag;
  ks.length = 0;
  churn();
  return `${r} ${m.tag}`;
}
function captured(o, run) {
  const m = o.mid;
  let f = ()=>m.tag;
  run();
  const r = f();
  f = null;
  churn();
  return `${r} ${m.tag}`;
}
function twice(o, run) {
  const m = o.mid;
  let two = [
    m,
    m
  ];
  run();
  const r = two[1].tag;
  two = [];
  churn();
  return `${r} ${two.length} ${m.tag}`;
}
function spread(o, run) {
  const m = o.mid;
  const s = {
    ...m
  };
  run();
  churn();
  return `${s.tag} ${m.tag}`;
}
function inObject(o, run) {
  const m = o.mid;
  let t = {
    mid: m,
    k: 1
  };
  run();
  const r = t.mid.tag;
  t = null;
  churn();
  return `${r} ${t === null} ${m.tag}`;
}
function second(o, run) {
  const m = o.mid;
  let r = "";
  {
    const q = m;
    r = q === o.mid ? q.tag : "";
  }
  run();
  churn();
  return `${r} ${m.tag}`;
}
function fromClass(b, run) {
  const m = b.mid;
  ks.push(m);
  run();
  const r = ks[0].tag;
  ks.length = 0;
  churn();
  return `${r} ${m.tag}`;
}
function compared(o, x, run) {
  const m = o.mid;
  const same = m === x;
  run();
  churn();
  return `${same} ${m.tag}`;
}
function main() {
  const t0 = top(0);
  const t1 = t0;
  const b0 = new Box(t0.mid);
  const b1 = b0;
  console.log(t0 === t1, t0.mid === t1.mid, b0 === b1);
  const all = [
    pushed,
    captured,
    twice,
    spread,
    inObject,
    second
  ];
  for(let i = 0; i < all.length; i++){
    reg.push(top(100 + i));
    console.log(all[i](reg[0], dropAll));
  }
  reg.push(top(200));
  console.log(pushed(reg[0], dropAll));
  reg.push(top(201));
  console.log(captured(reg[0], dropAll));
  reg.push(top(202));
  console.log(twice(reg[0], dropAll));
  reg.push(top(203));
  console.log(spread(reg[0], dropAll));
  reg.push(top(204));
  console.log(inObject(reg[0], dropAll));
  reg.push(top(205));
  console.log(second(reg[0], dropAll));
  reg.push(top(206));
  console.log(compared(reg[0], reg[0].mid, dropAll));
  boxes.push(new Box(top(207).mid));
  console.log(fromClass(boxes[0], dropAll));
}
main();
