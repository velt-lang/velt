function main() {
  let p = null;
  const handler = {
    get(t, k, r) {
      return r === p ? `${String(k)}:self` : "other";
    },
  };
  p = new Proxy({ m: 1, n: 2 }, handler);
  console.log("entries", Object.entries(p).map(([k, v]) => v).join(" "));
  console.log("values", Object.values(p).join(" "));
  const { m, ...more } = p;
  console.log("rest", m, JSON.stringify(more));
  console.log("spread", JSON.stringify({ ...p }));
}
main();
