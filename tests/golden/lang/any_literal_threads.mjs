const spawn = (task) => task;

function nested(n, core) {
  let o = core;
  for (let i = 0; i < n; i++) {
    o = { in: o, name: `level${i} of a nested literal` };
  }
  return o;
}

function walk(head) {
  let at = head;
  let total = 0;
  for (let i = 0; i < 20; i++) {
    const o = at;
    total += o.name.length;
    at = o.in;
  }
  return total + at.length;
}

async function job(v) {
  let total = 0;
  for (let i = 0; i < 2000; i++) {
    const copy = v;
    total += walk(copy);
  }
  return total;
}

async function keep(v) {
  return { in: v, name: "kept" + walk(v) };
}

async function steps(v) {
  const s = v;
  return s.step() + s.step();
}

async function main() {
  const shared = nested(20, "core");
  const inner = shared.in;
  const jobs = [];
  for (let i = 0; i < 8; i++) {
    jobs.push(spawn(job(shared)));
  }
  let here = 0;
  for (let i = 0; i < 2000; i++) {
    const copy = shared;
    here += walk(copy);
  }
  const all = await Promise.all(jobs);
  console.log(here, all.join(), inner.name);

  // The last reference moves.
  console.log(await spawn(job(nested(20, "moved"))));

  // Shared with a literal that stays here, and back.
  const back = await spawn(keep(shared));
  const b = back;
  console.log(b.name, walk(b.in), walk(shared));

  let n = 0;
  const step = { in: "x", step: () => 5 };
  for (let i = 0; i < 4; i++) {
    n += await spawn(steps(step));
  }
  console.log(n, step.step());

  const list = [shared, shared, inner];
  const lens = await spawn(sum(list));
  console.log(lens, list.length, walk(list[1]));
}

async function sum(list) {
  return walk(list[0]) + walk(list[1]) + (list[2]).name.length;
}

main();
