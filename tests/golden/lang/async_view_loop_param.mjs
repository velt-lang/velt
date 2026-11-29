// The Node twin of tests/golden/lang/async_view_loop_param.velt; its .out is what Node 22 prints.
const pp = new Proxy({ id: 7 }, {});
async function mutate(rounds, step) {
  const objs = [{ id: 1 }, { id: 2 }, { id: 3 }];
  const keep = [];
  for (let r = 0; r < rounds; r += step) {
    keep.push(objs[r % 3]);
    if (keep.length > 4) {
      keep.shift();
      keep.unshift(objs[0]);
      keep.reverse();
      keep.sort((a, b) => a.id - b.id);
    }
  }
  return keep.map((k) => k.id).join(",");
}
function syncMutate(rounds) {
  const objs = [{ id: 5 }];
  let t = 0;
  for (let r = 0; r < rounds; r++) {
    t += (objs[0]).id;
  }
  return t;
}
async function* gen(rounds) {
  const objs = [{ id: 4 }];
  for (let r = 0; r < rounds; r++) {
    yield (objs[0]).id + r;
  }
}
async function hammer(rounds) {
  const objs = [{ id: 1 }];
  let t = 0;
  for (let r = 0; r < rounds; r++) {
    t += objs[0].id;
  }
  return t;
}
async function main() {
  console.log(await hammer(3));
  console.log(await mutate(10, 1), await mutate(9, 2), syncMutate(3), pp.id);
  const bound = 3;
  const arrow = async () => {
    const objs = [{ id: 2 }];
    let t = 0;
    for (let r = 0; r < bound; r++) {
      t += (objs[0]).id;
    }
    return t;
  };
  console.log(await arrow());
  const got = [];
  for await (const v of gen(3)) {
    got.push(v);
  }
  console.log(got.join(","));
}
await main();
