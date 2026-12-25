// The Node twin of overload_tried_closure_reused.velt.
const engine = {
  read(key, fetcher) {
    return { key: fetcher === undefined ? `${key} without` : `${key} with`, value: null };
  },
};

function useData(keyArg, f, o) {
  const fetcher = typeof f === "function" ? f : undefined;
  return engine.read(String(keyArg()), fetcher);
}

const late = (q) => () => "late:" + q;

console.log(useData(() => "a", async (k) => k + "!").key);
console.log(useData(() => ["b", 1], async (k) => k.length).key);
console.log(useData(() => null, async (k) => k).key);
console.log(useData(late("c"), async (k) => k + "!").key);
const again = [1, 2].map((n) => useData(() => `k${n}`, async (k) => k.length + n).key);
console.log(again.join(" "));
