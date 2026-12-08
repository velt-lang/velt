// Node twin of tests/golden/lang/any_iterator_next_union.velt.
class Oops extends Error {}



class Box {
  get(n) {
    return n > 0 ? { ok: n } : "none";
  }
  list(n) {
    return n > 1 ? [n, n] : n;
  }
}

function main() {
  const m = new Map([["a", 1], ["b", 2]]);
  const mi = m.values();
  console.log(mi.next().value, mi.next().value, mi.next().done);
  const s = new Set(["x"]);
  const si = s.values();
  console.log(si.next().value, si.next().done);
  const ai = [5, 6][Symbol.iterator]();
  console.log(ai.next().value, ai.next().value, ai.next().done);
  const b = new Box();
  console.log(b.get(3).ok, b.get(0));
  console.log(b.list(2), b.list(1));
  const it = new Map([["p", 1], ["q", 2], ["r", 3]]).values().map((x) => {
    if (x == 2) throw new Oops("helper " + x);
    return x;
  });
  try {
    console.log([...it]);
  } catch (e) {
    console.log("caught " + (e instanceof Oops) + " " + e.message);
  }
}

main();
