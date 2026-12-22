function read(x) {
  try {
    const n = x;
    return `${n.name} ${n.props.a}`;
  } catch (e) {
    return `caught ${e.message}`;
  }
}
function main() {
  // Its trap throws for "b" only, which the check reads and the program doesn't.
  const failing = new Proxy({ a: 1, b: 2 }, {
    get(t, k) {
      if (k === "b") {
        throw new Error("no b");
      }
      return t[k];
    },
  });
  const noKeys = new Proxy({ a: 2 }, {
    ownKeys(t) {
      throw new Error("no keys");
    },
  });
  const doubled = new Proxy({ a: 3 }, {
    get(t, k) {
      return t[k] * 2;
    },
  });
  console.log(read({ name: "plain", props: { a: 4 } }));
  console.log(read({ name: "get", props: failing }));
  console.log(read({ name: "keys", props: noKeys }));
  console.log(read({ name: "doubled", props: doubled }));
}
main();
