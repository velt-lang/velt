// The program without its types.

class Item {
  kind = "a";
  n = 1;
}

function name(u) {
  switch (u.kind) {
    case "a":
      return `A${u.n}`;
    case "b":
      return `B${u.n}`;
  }
}

function known(u) {
  switch (u.kind) {
    case "a":
      return "A";
    default:
      return "not A";
  }
}

function count(u) {
  const seen = [];
  switch (u.kind) {
    case "a":
      seen.push("a");
      break;
    case "b":
      seen.push("b");
      break;
  }
  return `${seen.length}`;
}

function main() {
  const item = new Item();
  const u = item;
  item.kind = "b";
  console.log(name(u), u.kind, JSON.stringify(u));
  item.kind = "a";
  item.n = 4;
  console.log(name(u), u.kind === "a", u.n);

  const row = { kind: "a", n: 2 };
  const v = row;
  const kept = new Set([v]);
  const list = [v];
  row.kind = "b";
  const w = row;
  console.log(name(v), name(w), v === w, kept.has(w), list.indexOf(w), new Set([v, w]).size);
  const other = { kind: "b", n: 2 };
  console.log(other === w, kept.has(other));

  // A tag no member has.
  row.kind = "c";
  console.log(v.kind === "a", v.kind === "b", v.kind !== "b", known(v), count(v), v === w, row.n);
  row.kind = "a";
  console.log(name(v), known(v), count(v));

  // One member alone, and a field of fewer literals than the object's.
  const only = new Item();
  console.log(only.kind, only.n);
  const mode = { mode: "on", n: 1 };
  const fewer = mode;
  mode.mode = "off";
  console.log(fewer.mode, fewer.n);
}

main();
