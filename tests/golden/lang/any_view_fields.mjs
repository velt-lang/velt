// Node twin of any_view_fields.velt.
// Fields read through a view of an object held as `any`: of objects of several layouts at one type,
// also in a loop that writes them, of values that own memory, of an accessor, of a field some of the
// objects lack, and after the object itself was written.

const made = [
  { n: 1, name: "one", tags: ["a"], at: new Date(1) },
  { at: new Date(2), extra: true, tags: ["b", "c"], name: "two", n: 2, run:() => 22 },
  { name: "three", n: 3, tags: [], at: new Date(3), z: { deep: 1 } },
  { tags: ["d"], n: 4, at: new Date(4), name: "four", first: 0 },
  { first: 0, tags: ["e"], n: 5, at: new Date(5), name: "five" },
  {
    tags: ["f"],
    get n() {
      return this.tags.length * 6;
    },
    set n(v) {
      this.tags.push("set " + v);
    },
    at: new Date(6),
    name: "six",
  },
];

function read(r) {
  let n = 0;
  for (let i = 0; i < 3; i++) {
    n += r.n;
    r.name = r.name + i;
  }
  return r.name + " " + n + " " + r.tags.join("/") + " " +(r.run?.() ?? -1) + " " + r.at.getTime();
}

for (const m of made) {
  console.log(read(m));
  console.log(m.name, m.n);
}

function swap(r, raw) {
  const old = r.tags;
  const name = r.name;
  raw.tags = ["new"];
  raw.name = "renamed";
  r.n = 40;
  console.log(old.length, name, r.tags.join(), r.name, raw.n);
}

swap(made[1], made[1]);
swap(made[3], made[3]);

class Point {
  n = 7;
  name = "point";
  tags = ["p"];
  at = new Date(7);
}

const p = new Point();
console.log(read(p), p.name);
