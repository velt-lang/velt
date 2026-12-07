
class Stack {
  items = [];
  push(x) {
    this.items.push(x);
  }
}

function log(s) {
  console.log(s);
}

class Box {
  n = 0;
  bump() {
    this.n++;
  }
}

function pick(flag) {
  if (flag) {
    console.log("pick");
  }
}

function main() {
  const r = log("c") ?? 5;
  console.log(r);
  const s = log("d") ?? "fallback";
  console.log(s);
  const out = [];
  log("b") ?? out.push(2);
  console.log(out.length);
  const n = out.push(3) ?? 0;
  console.log(n);
  const b = new Box();
  const t = b.bump() ?? b.n * 10;
  console.log(t, b.n);
  const u = pick(true) ?? pick(false) ?? 7;
  console.log(u);
  const f = () => {};
  console.log(f() ?? "arrow");
  console.log((log("e") ?? 1) + 1);
  const st = new Stack();
  console.log(st.push(1) ?? 5, (st.push(2) ?? 5) + 1, st.items.length);
  const arr = [];
  console.log(arr.push(9) ?? 0, arr.length);
}

main();
