// Twin of record_shaped_for_in.velt.
function sum(r) {
  let t = 0;
  for (const k in r) {
    t += r[k];
  }
  return t;
}

function names(r) {
  let out = "";
  for (const k in r) {
    out += k + ";";
  }
  return out;
}

function grow(r) {
  let seen = "";
  for (const k in r) {
    seen += k + ";";
    r[k + "2"] = r[k] * 2;
  }
  return seen;
}

function pairs(r) {
  let n = 0;
  for (const a in r) {
    for (const b in r) {
      if (a < b) {
        n += r[a] * r[b];
      }
    }
  }
  return n;
}

function main() {
  const r = { one: 1, two: 2, three: 3, "with space": 4, z: 5 };
  console.log(sum(r), names(r));
  console.log(pairs(r));
  const g = { a: 1, b: 2, c: 3 };
  console.log(grow(g), JSON.stringify(g), names(g));
  const props = { id: 7, cls: "row", on: true, n: 2.5 };
  let text = "";
  for (const k in props) {
    text += k + "=" + typeof props[k] + ";";
  }
  console.log(text);
  let total = 0;
  for (let i = 0; i < 50; i++) {
    const p = { x: i, y: 2, w: 3 };
    total += sum(p);
  }
  console.log(total);
}

main();
