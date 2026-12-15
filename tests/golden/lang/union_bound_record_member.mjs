// The Node twin of tests/golden/lang/union_bound_record_member.velt (the same program without
// its types).

function canon(v) {
  if (v === null || typeof v !== "object") {
    return JSON.stringify(v);
  }
  if (Array.isArray(v)) {
    return "[" + v.map((x) => canon(x)).join(",") + "]";
  }
  const rec = v;
  const keys = Object.keys(rec).sort();
  return "{" + keys.map((k) => JSON.stringify(k) + ":" + canon(rec[k])).join(",") + "}";
}

function useKey(key) {
  const k = key();
  if (!k) {
    return "idle";
  }
  return typeof k === "string" ? k : canon(k);
}

function main() {
  const rec = { id: "x", a: "y" };
  console.log(useKey(() => "plain"));
  console.log(useKey(() => ["user", 7, true, null]));
  console.log(useKey(() => ["a", rec]));
  console.log(useKey(() => ["q", { b: 1, a: [2, "z"] }]));
  console.log(useKey(() => ["n", { outer: { y: "2", x: "1" } }]));
  const on = false;
  console.log(useKey(() => (on ? ["x", rec] : null)));
  rec["id"] = "changed";
  console.log(useKey(() => ["after", rec]), rec["id"]);
}

main();
