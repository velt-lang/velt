function chain(n) {
  let o = { n: 0 };
  for (let i = 1; i <= n; i++) {
    o = { next: o, n: i };
  }
  return o;
}

function steps(n) {
  let o = "end";
  for (let i = 1; i <= n; i++) {
    o = { next: o, step: () => i };
  }
  return o;
}

function deeps(n) {
  let l = { depth: () => 0 };
  for (let i = 1; i <= n; i++) {
    const inner = l;
    l = { depth: () => (i > 3 ? i : inner.depth() + 1) };
  }
  return l;
}

function walk(head, n) {
  let at = head;
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const l = at;
    sum += l.n;
    at = l.next;
  }
  return sum;
}

// Every link kept at once, each a reference of its own.
function held(head, n) {
  const all = [];
  let at = head;
  for (let i = 0; i < n; i++) {
    all.push(at);
    at = at.next;
  }
  return all.length;
}

async function later(head, n) {
  await null;
  return walk(head, n);
}

const N = 100000;

async function main() {
  const c = chain(N);
  console.log(walk(c, N), held(c, N), walk(c, N));
  console.log(await later(c, N));
  let s = steps(N);
  let k = 0;
  for (let i = 0; i < N; i++) {
    const p = s;
    k += p.step();
    s = p.next;
  }
  console.log(k, s);
  console.log(deeps(3).depth(), deeps(N).depth());
}

main();
