// Node twin of record_rest_taken.velt.
function make(i) {
  return { a: i, b: i + 1, c: i + 2, d: i + 3 };
}

function fromParam(p) {
  const { a, ...rest } = p;
  rest.z = a;
  return rest;
}

function afterDelete() {
  const r = make(1);
  delete r.b;
  r.e = 9;
  const { c, ...rest } = r;
  return rest;
}

function usedAfter() {
  const r = make(1);
  const { a, ...rest } = r;
  rest.b = 100;
  delete rest.c;
  return `${JSON.stringify(r)} ${JSON.stringify(rest)}`;
}

function bareRest() {
  const bare = Object.create(null);
  bare.n = 1;
  bare.m = 2;
  const { m, ...rest } = bare;
  return `${"toString" in rest} ${JSON.stringify(rest)}`;
}

function viewRest(src) {
  const v = src;
  const { a, ...rest } = v;
  rest.z = 1;
  return rest;
}

function inWalk() {
  const r = make(1);
  const seen = [];
  let kept = {};
  for (const k in r) {
    seen.push(k);
    if (k === "b") {
      const { a, ...rest } = r;
      kept = rest;
    }
  }
  return `${seen} ${JSON.stringify(kept)} ${JSON.stringify(r)}`;
}

function indexKeys() {
  const r = { b: 1, 2: 2, a: 3, 1: 4 };
  const { a, ...rest } = r;
  return rest;
}

function main() {
  console.log(JSON.stringify(fromParam(make(1))));
  const kept = make(2);
  console.log(JSON.stringify(fromParam(kept)), JSON.stringify(kept));
  console.log(Object.keys(afterDelete()), JSON.stringify(afterDelete()));
  console.log(usedAfter());
  console.log(bareRest());
  const o = { a: 1, b: 2 };
  const v = viewRest(o);
  console.log(JSON.stringify(o), JSON.stringify(v));
  console.log(inWalk());
  console.log(Object.keys(indexKeys()), JSON.stringify(indexKeys()));

  let sum = 0;
  for (let i = 0; i < 1000; i++) {
    const { a, ...rest } = make(i);
    sum += rest.b + a;
  }
  console.log(sum);
}

main();
