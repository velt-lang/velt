class Io extends Error {}
class Reader {
  read(n) {
    return new Promise((resolve, reject) => {
      if (n > 1) reject(new Io("read " + n));
      else resolve("read " + n);
    });
  }
}
class Fixed extends Reader {
  async read(n) {
    return "fixed " + n;
  }
}
class Guarded extends Reader {
  read(n) {
    return super.read(n).catch((e) => "caught " + e.message);
  }
}
class Shape {
  value;
  constructor(value) {
    this.value = value;
  }
}
class Rejecting extends Shape {
  load(ok) {
    return ok ? Promise.resolve(this.value) : Promise.reject(new Io("load"));
  }
}
class Loaded extends Shape {
  async load(ok) {
    return this.value;
  }
}
const readers = [new Reader(), new Fixed(), new Guarded()];
for (const r of readers) {
  for (const n of [1, 2]) {
    try {
      console.log(await r.read(n));
    } catch (e) {
      console.log("rejected", e.message);
    }
  }
}
const shapes = [
  new Rejecting({
    name: "a",
  }),
  new Loaded({
    name: "b",
  }),
];
for (const s of shapes) {
  for (const ok of [true, false]) {
    try {
      console.log(await s.load(ok));
    } catch (e) {
      console.log("rejected", e.message);
    }
  }
}
