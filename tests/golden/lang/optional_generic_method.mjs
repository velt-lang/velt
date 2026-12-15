// The Node twin of tests/golden/lang/optional_generic_method.velt; its .out is what Node 22 prints.
// An optional generic method (`wrapAction?<A>(a: A, o: object): A`, sigx's `AsyncEngine`) is a
// field of a generic function type: called where a test made it present, through `?.`, or
// after a test of the field itself, as an optional method of a plain function type is.

function use(engine, action) {
  return engine?.wrapAction ? engine.wrapAction(action, {}) : action;
}
const plain = { read: (x) => x };
const wrapping = {
  read: (x) => x * 2,
  wrapAction: (action, options) => {
    console.log("wrapped", Object.keys(options).length);
    return action;
  },
};
console.log(use(plain, { run: () => "p" }).run());
console.log(use(wrapping, { run: () => "w" }).run());
console.log(use(null, { run: () => "n" }).run());
if (wrapping.wrapAction) {
  console.log(wrapping.wrapAction(5, { a: 1 }), wrapping.wrapAction("s", {}));
}
console.log(plain.wrapAction?.(1, {}) ?? "none", wrapping.read(3));
