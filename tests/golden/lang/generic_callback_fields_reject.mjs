function pair(t) {
  return t[0]();
}

function run(o) {
  return o.f();
}

function nested(o) {
  return o.inner.f();
}

function both(t) {
  return t[0].f();
}

function syncPair(t) {
  return t[0]();
}

function runSync(o) {
  return o.f();
}

async function show(label, p) {
  try {
    console.log(label, await p);
  } catch (e) {
    console.log(label, "caught", e.message);
  }
}

async function tuples() {
  await show("tuple", pair([async () => {
    throw new TypeError("tuple");
  }, 2]));
  await show("tuple value", pair([async () => 8, 1]));
  const t = [async () => {
    throw new TypeError("tuple var");
  }, 3];
  await show("tuple var", pair(t));
}

async function objects() {
  const o = { f: async () => {
    throw new RangeError("object var");
  } };
  const r = run(o);
  await show("object var", r);
  const v = { f: async () => 7 };
  await show("object value", run(v));
  await show("object lit", run({ f: async () => {
    throw new RangeError("object lit");
  } }));
  const n = { inner: { f: async () => {
    throw new RangeError("nested");
  } }, n: 1 };
  const q = nested(n);
  await show("nested", q);
  await show("in tuple", both([{ f: async () => {
    throw new TypeError("in tuple");
  } }, 3]));
  await show("in tuple value", both([{ f: async () => "v" }, 4]));
}

function syncs() {
  try {
    console.log(syncPair([() => {
      throw new RangeError("sync pair");
    }, 5]));
  } catch (e) {
    console.log("sync pair caught", e.message);
  }
  console.log(syncPair([() => "s", 6]));
  const c = { f: () => {
    throw new RangeError("sync object");
  } };
  try {
    console.log(runSync(c));
  } catch (e) {
    console.log("sync object caught", e.message);
  }
}

async function tell(p) {
  try {
    return `value ${await p[0]()}`;
  } catch (e) {
    return `caught ${e.message}`;
  }
}

function tellSync(p) {
  try {
    return `value ${p[0]()}`;
  } catch (e) {
    return `caught ${e.message}`;
  }
}

function tellObject(o) {
  try {
    return `value ${o.f()}`;
  } catch (e) {
    return `caught ${e.message}`;
  }
}

async function afterOthers() {
  console.log(await tell([async () => {
    throw new TypeError("async lit");
  }, 1]));
  const tup = [async () => {
    throw new RangeError("async var");
  }, 2];
  console.log(await tell(tup));
  console.log(tellSync([() => {
    throw new TypeError("sync lit");
  }, 1]));
  const bad = [() => {
    throw new RangeError("sync var");
  }, 2];
  console.log(tellSync(bad));
  const good = [() => 7, 3];
  console.log(tellSync(good));
  console.log(tellObject({ f: () => {
    throw new TypeError("object lit");
  } }));
  const ob = { f: () => {
    throw new RangeError("object var");
  } };
  console.log(tellObject(ob));
  const og = { f: () => 4 };
  console.log(tellObject(og));
}

async function main() {
  await tuples();
  await objects();
  syncs();
  await afterOthers();
}

main();
