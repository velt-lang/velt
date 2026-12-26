// The program without its types.
function name(u) {
  switch (u.st) {
    case "on":
      return `ON${u.n}`;
    case "off":
      return `OFF${u.n}`;
  }
}

function flip(o) {
  o.st = o.st === "on" ? "off" : "on";
}

function next(s) {
  const u = s;
  if (u.st === "on") {
    s.st = "off";
    return s;
  }
  s.st = "on";
  s.n = u.n + 1;
  return s;
}

async function later(s) {
  const u = s;
  await null;
  s.st = u.st === "on" ? "off" : "on";
  await null;
  s.n = u.n + 1;
}

function* steps(y) {
  const u = y;
  yield u.kind;
  y.kind = "other";
  yield y.kind;
}

class Holder {
  u;
  constructor(u) {
    this.u = u;
  }
}

async function main() {
  // In a loop, by a function, and in an async one.
  let s = { st: "on", n: 0 };
  const out = [];
  for (let i = 0; i < 4; i++) {
    const u = s;
    out.push(u.st + u.n);
    s.st = u.st === "on" ? "off" : "on";
    s.n++;
  }
  console.log(out.join());
  for (let i = 0; i < 3; i++) {
    s = next(s);
  }
  console.log(s);
  await later(s);
  await later(s);
  console.log(s);

  // Read again, the value is what the object is now: by a test, a `switch`, its text.
  const y = { st: "off", n: 1 };
  const u = y;
  y.st = "on";
  console.log(u.st, u.st === "on" ? "is on" : "is off", name(u), JSON.stringify(u), u);
  u.st = "off";
  console.log(u.st, name(u), y.st);
  flip(y);
  console.log(u.st, name(u));

  // Wherever the value is kept.
  const list = [y, { st: "off", n: 7 }];
  const byName = new Map([["y", y]]);
  const held = new Holder(y);
  const maybe = out.length > 0 ? y : null;
  const none = out.length > 9 ? y : null;
  const look = () => u.st;
  for (let i = 0; i < 2; i++) {
    flip(y);
    console.log(list.map(name).join(), byName.get("y").st, held.u.st, maybe?.st, none?.st, look());
  }
  // Through the object's own type.
  const own = y;
  own.st = "off";
  own.n = 9;
  console.log(name(u), u.st, maybe !== null && maybe.st === "off");

  // A type the object isn't viewed at has no say, nor has a view nothing reads again.
  const fin = { st: "done", n: 1 };
  const d = fin;
  const state = { st: "idle", n: 0 };
  const job = state;
  for (const to of ["busy", "done", "idle"]) {
    state.st = to;
    console.log(job.st, d.n);
  }
  console.log([...steps({ kind: "b", s: "q" })].join());

  // Tags that are booleans and numbers.
  const r = { ok: true, val: 1 };
  const res = r;
  r.ok = false;
  r.val = 2;
  console.log(res.ok, res.ok ? "fine" : `failed ${res.val}`);
  const w = { v: 1, a: "q" };
  const ver = w;
  w.v = 2;
  w.a = "r";
  console.log(ver.v, ver.v === 2 ? ver.a : "");
}

await main();
