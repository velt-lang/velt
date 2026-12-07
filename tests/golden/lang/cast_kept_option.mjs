






function find(pets, name) {
  const p = pets.find((x) => x.name === name);
  if (!p) {
    return "none";
  }
  return p.name + " " + p.age.toString();
}

function firstAge(pets, min) {
  const p = pets.find((x) => x.age >= min);
  if (p === undefined) return -1;
  return p.age;
}

function guarded(pets, name) {
  const p = pets.find((x) => x.name === name);
  if (p == null) throw new Error("no " + name);
  const shout = () => p.name.toUpperCase();
  return p !== undefined ? shout() : "-";
}

function lastName(pets, name) {
  const p = pets.find((x) => x.name === name);
  if (!p) {
    console.log("missing", name);
  }
  // Not narrowed here: TypeScript types `p` as `Pet`, and the cast reads the present value.
  return p.name;
}

// A strict comparison with the nothing the option does not hold tests nothing: the cast reads
// the present value.
function strictOther(pets, name) {
  const p = pets.find((x) => x.name === name);
  if (p === null) return "none";
  const tags = ["t"];
  const t = tags[0];
  if (t === undefined) return "no tag";
  return p.name + " " + t + " " + ((tags[0]) === undefined).toString();
}

// A `let` written after its test may hold a nothing again: the cast reads the present value.
function rewritten(m) {
  let p = m.get("a");
  if (p === undefined) return -1;
  p = m.get("b");
  p += 1;
  p++;
  return p;
}

function main() {
  const m = new Map ();
  m.set("a", 1);
  console.log((m.get("z")) ?? 0, (m.get("a")) ?? 0);
  console.log((m.get("z")) || 5, (m.get("a")) || 5);
  console.log((m.get("z")) && 5, (m.get("a")) && 5);
  console.log((m.get("z")) == null, (m.get("a")) !== undefined);
  console.log(!(m.get("z")), (m.get("a")) ? "yes" : "no");
  const names = new Map ();
  names.set("k", "kay");
  console.log((names.get("q"))?.length, (names.get("k"))?.length);
  console.log((names.get("q"))?.toUpperCase(), (names.get("k"))?.toUpperCase().length);
  console.log((names.get("q"))?.[0], (names.get("k"))?.[1]);
  console.log((names.get("q")) ?? "dflt");
  const pets = [{ name: "rex", age: 3, inner: { name: "pup", age: 1 } }, { name: "tom", age: 7 }];
  console.log(find(pets, "tom"), find(pets, "bob"));
  console.log(firstAge(pets, 5), firstAge(pets, 10));
  const byName = new Map ();
  byName.set("rex", pets[0]);
  console.log((byName.get("x"))?.inner?.name, (byName.get("rex"))?.inner?.name);
  const got = byName.get("y");
  console.log(got?.name ?? "no pet");
  const v = byName.get("rex");
  if (v !== undefined && v.inner) {
    console.log("inner", v.inner.name);
  }
  const w = byName.get("q");
  while (w) {
    console.log("never");
    break;
  }
  const z = byName.get("q");
  console.log(z ? z.name : "empty");
  const n = m.get("a");
  if (n) {
    console.log("n is", n + 1);
  }
  try {
    console.log(guarded(pets, "rex"));
    console.log(guarded(pets, "bob"));
  } catch (e) {
    console.log("caught", (e).message);
  }
  console.log(lastName(pets, "tom"));
  console.log(strictOther(pets, "rex"));
  const ab = new Map ();
  ab.set("a", 1);
  ab.set("b", 5);
  console.log(rewritten(ab));
  // Not tested: the present value, as `x!` reads it.
  const s = names.get("k");
  console.log(s.toUpperCase(), (m.get("a")) + 1);
}

main();
