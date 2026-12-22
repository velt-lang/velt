// A record with no map yet read through a borrow (`JSON.stringify`, `console.log`, the reflection
// of an `any`): the read makes no map, since the callee promises not to write what it is lent,
// and a release build reads the record's field again after the call. The first write then makes it.
// Twin of record_no_map_borrow.velt.
function show(r) {
  return `${JSON.stringify(r)} ${Object.keys(r).length}`;
}

function log(r) {
  console.log(r);
}

function text(r) {
  return `${String(r)} ${r} ${Object.keys(r).length}`;
}

function reflect(x) {
  return `${JSON.stringify(x)} ${Object.keys(x).length} ${JSON.stringify(Object.entries(x))}`;
}

function run(n) {
  let t = 0;
  for (let i = 0; i < n; i++) {
    const e = {};
    t += show(e).length;
    if (i % 2 == 1) {
      e[`k${i}`] = i;
      t += show(e).length;
    }
  }
  return t;
}

function main() {
  const r = {};
  console.log(show(r));
  log(r);
  console.log(text(r));
  console.log(reflect(r));
  r[`k${1}`] = 1;
  console.log(text(r));
  console.log(show(r), "k1" in r, reflect(r));
  log(r);
  const e = {};
  log(e);
  console.log(show(e), `${e}`);
  console.log({ inner: e, list: [e, r] });
  console.log(run(100));
}

main();
