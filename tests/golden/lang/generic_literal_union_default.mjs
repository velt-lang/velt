function make(o) {
  return typeof o.t === "string" ? o.t : "f";
}
const text = "w" + String(1);
const base = {
  t: "z",
};
console.log(
  make({
    t: "t",
    app: () => "a",
  }),
  make({
    app: () => "a",
    t: text,
  }),
);
console.log(
  make({
    t: () => "x",
    app: () => "a",
  }),
  make({
    ...base,
    app: () => "a",
  }),
);
console.log(
  make({
    t: "q",
    app: (p) => "a" + p,
  }),
  make({
    t: "q",
    app: (p) => "a" + p,
  }),
);
console.log(
  make({
    t: (p) => "x" + p,
    app: () => "a",
  }),
);
function createFetchHandler(options) {
  return async (url, platform) => {
    const t =
      typeof options.template === "string" ? options.template : await options.template(platform);
    return t + options.app(url, platform);
  };
}
const html = "<html>";
console.log(
  await createFetchHandler({
    template: html,
    app: () => "app",
  })("/a", 1),
);
console.log(
  await createFetchHandler({
    template: html,
    app: (url) => "app" + url,
    onError: () => {},
  })("/b", null),
);
console.log(
  await createFetchHandler({
    template: (p) => "n" + p,
    app: () => "app",
  })("/c", 5),
);
function two(o) {
  return typeof o.x;
}
console.log(
  two({
    x: "a",
    y: () => 1,
  }),
  two({
    x: () => 5,
    y: () => true,
  }),
);
function outer(o) {
  return typeof o.inner.t;
}
console.log(
  outer({
    inner: {
      t: "a",
      app: () => "b",
    },
  }),
);
class K {
  n = 3;
}
function held(o) {
  return o.v instanceof K ? o.v.n : 0;
}
console.log(
  held({
    v: new K(),
    f: () => "r",
  }),
  held({
    v: () => new K(),
    f: (x) => "r",
  }),
);
