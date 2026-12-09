// Node twin of tests/golden/lang/proxy_typed_field_throws.velt.
class SigxError extends Error {}

let failing = "";

const state = new Proxy(
  { name: "a", count: 0 },
  {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
    set(t, k, v, r) {
      if (k === failing) {
        throw new SigxError("write " + String(k));
      }
      return Reflect.set(t, k, v, r);
    },
  },
);

function read() {
  return state.name;
}

function write(n) {
  state.count = n;
}

function bump() {
  state.count += 1;
}

function taken() {
  const { name } = state;
  return name;
}

function readTwice() {
  return read() + read();
}

async function readLater() {
  await Promise.resolve();
  return state.name;
}

async function main() {
  console.log(read(), readTwice());
  write(2);
  bump();
  console.log(state.count);

  failing = "name";
  try {
    console.log(read());
  } catch (e) {
    console.log("caught", e instanceof SigxError, e.message);
  }
  try {
    console.log(readTwice());
  } catch (e) {
    console.log("caught twice", e instanceof SigxError);
  }
  try {
    console.log(taken());
  } catch (e) {
    console.log("caught taken", e instanceof SigxError);
  }
  await readLater()
    .then((v) => console.log("then", v))
    .catch((e) => console.log("async caught", e instanceof SigxError, e.message));
  try {
    await readLater();
  } catch (e) {
    console.log("await caught", e instanceof SigxError);
  }

  failing = "count";
  try {
    write(5);
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    bump();
  } catch (e) {
    console.log("caught bump", e.message);
  }

  failing = "";
  console.log(read(), state.count);
}

main();
