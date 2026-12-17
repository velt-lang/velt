// A union whose members left by narrowing are all arrays reads as the read-only array of
// their elements: its length, an element, the methods that don't change it, `for...of` and
// spreads (#5142).

function describe(raw) {
  if (raw === null || raw === undefined || raw === false) return "none";
  if (raw === "") return "empty";
  if (typeof raw === "string") return "key " + raw;
  if (Array.isArray(raw)) {
    const parts = [];
    for (let i = 0; i < raw.length; i++) {
      const el = raw[i];
      parts.push(typeof el);
    }
    return "tuple " + raw.length + " " + parts.join(",");
  }
  return "other";
}

function plain(raw) {
  if (Array.isArray(raw)) return "array " + raw.length + " " + raw[0] + " " + raw.slice(1).join("|");
  return "string " + raw;
}

function both(xs, n) {
  const kinds = [];
  for (const x of xs) kinds.push(typeof x);
  xs.forEach((x) => kinds.push(String(x)));
  const marked = xs.map((x) => String(x) + "!");
  const copy = [...xs];
  const all = ["start"];
  all.push(...xs);
  return xs.length + " " + xs[n - 1] + " " + kinds.join(",") + " " + marked.join(",") + " " +
    copy.length + " " + all.join("-");
}

console.log(describe("k"), describe(["x", 1, true]), describe([null, [1]]), describe(false), describe(""));
console.log(plain("q"), plain([1, 2, 3]), plain(["a", "b"]));
console.log(both([1, 2, 3], 3));
console.log(both(["a", "b"], 1));
