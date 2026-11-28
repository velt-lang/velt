// Node twin of views_table_async.velt: the casts are no-ops in TypeScript.
class Thing {
  tag = "t";
  constructor(id) {
    this.id = id;
  }
}

async function tick() {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

async function worker(k, shared) {
  let same = 0;
  for (let round = 0; round < 20; round++) {
    const own = new Thing(k * 100 + round);
    const v = own;
    const s = shared[round % shared.length];
    const xs = [`${k}`, `${round}`];
    const a = xs;
    await tick();
    if (v === own && s === shared[round % shared.length]) {
      same++;
    }
    if (a === xs && a[1] === `${round}`) {
      same++;
    }
  }
  return same;
}

async function main() {
  const p = new Proxy({ id: -1 }, {});
  console.log(`proxy: ${p.id}`);
  const shared = [];
  for (let i = 0; i < 5; i++) {
    shared.push(new Thing(i));
  }
  const runs = [];
  for (let k = 0; k < 8; k++) {
    runs.push(worker(k, shared));
  }
  const counts = await Promise.all(runs);
  console.log(`same: ${counts.join(" ")}`);
}

await main();
