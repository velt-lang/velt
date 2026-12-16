// The Node twin of tests/golden/lang/object_copy_options_spread.velt; its .out is what Node 22
// prints.
const engine = {
  read(f, o, inst) {
    return String(f()) + ":" + (o.server === false ? "client" : "server");
  },
};

function useData(f, a, b) {
  const options = typeof a === "function" ? b : a;
  const instance = {
    _useAsync: (k, g, o) => k + (o.server === false ? "-c" : "-s"),
  };
  if (instance._useAsync) {
    const x = instance._useAsync("k", f, options ?? {});
    return x + "|" + engine.read(f, options ?? {}, instance);
  }
  return "";
}

function render(d) {
  const resolved = { ...d, template: d.template + "!" };
  return resolved.template;
}

console.log(useData(() => 1), useData(() => 2, { server: false }));
console.log(render({ template: "t" }), render({ template: "u", ctx: null }));
