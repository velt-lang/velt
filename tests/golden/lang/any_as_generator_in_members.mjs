// Node twin of any_as_generator_in_members.velt.
// A generator that throws, held in an object as `any`, where the object is cast to an object type
// or an interface: in a field, in a list, and as the result of a method, of literals that throw
// different errors.
class Gone extends Error {
  code = 410;
}

async function* lines(path) {
  try {
    yield path + " 1";
    if (path === "/bad") {
      throw new Gone(path);
    }
    yield path + " 2";
  } finally {
    console.log("closed", path);
  }
}

const made = {
  open(path) {
    return {
      body: lines(path),
      cancel() {
        console.log("cancel", path);
      },
    };
  },
  async *events(n) {
    for (let i = 0; i < n; i++) {
      if (i === 2) {
        throw new RangeError("event " + i);
      }
      yield { id: i };
    }
  },
};
const client = made;
const good = client.open("/good");
for await (const l of good.body) {
  console.log(l);
}
good.cancel();
try {
  for await (const l of client.open("/bad").body) {
    console.log(l);
  }
} catch (e) {
  console.log(e instanceof Gone, e.code, e.message);
}
for await (const l of client.open("/left").body) {
  console.log(l);
  break;
}
try {
  for await (const e of client.events(3)) {
    console.log(e.id);
  }
} catch (e) {
  console.log(e instanceof RangeError, e.message);
}

function* page(n) {
  yield "page " + n;
  if (n > 2) {
    throw new Gone("page " + n);
  }
}
const book = { first: page(1), rest: [page(2), page(3)], n: 3 };
const pages = book;
for (const s of pages.first) {
  console.log(s, pages.n);
}
for (const p of pages.rest) {
  try {
    for (const s of p) {
      console.log(s);
    }
  } catch (e) {
    console.log(e.message, "gone");
  }
}

// One interface, two literals: each throws its own error through it.
const a = {
  *run(n) {
    yield "a" + n;
    if (n > 1) {
      throw new Gone("a");
    }
  },
};
const b = {
  *run(n) {
    yield "b" + n;
    if (n > 1) {
      throw new RangeError("b");
    }
  },
};
for (const x of [a, b]) {
  const r = x;
  for (const s of r.run(1)) {
    console.log(s);
  }
  try {
    for (const s of r.run(2)) {
      console.log(s);
    }
  } catch (e) {
    console.log(e instanceof Gone, e instanceof RangeError, e.message);
  }
}
