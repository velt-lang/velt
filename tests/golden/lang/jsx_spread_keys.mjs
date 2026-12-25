// The elements of the program as calls with a props object, as JSX compiles to.
let reads = 0;
function hidden(more) {
  reads += 1;
  return Object.assign({ id: `id ${reads}, a long text` }, more);
}

function Keys(p) {
  const { children, ...rest } = p;
  return `<i title="${rest.kind ?? "none"}">${JSON.stringify(rest)}${children ?? ""}</i>`;
}

function Wrap(p) {
  const { id, ...rest } = p;
  return Keys({ id: `wrapped ${id}`, ...rest });
}

function Twice(p) {
  return `<b>${Wrap({ ...p })}${Keys({ ...p, id: "last" })}</b>`;
}

function show(e) {
  console.log(e.replaceAll('"', "'").replace(/^<i title='([^']*)'/, '<i title="$1"').replace(/<i title='([^']*)'/g, '<i title="$1"'));
}

const at = hidden({ title: "t", list: [1, 2] });
show(Keys({ ...at }));
show(Keys({ id: "before", ...at }));
show(Keys({ ...at, id: "after" }));
show(Keys({ ...hidden({ title: "called once" }), kind: "k", children: "<b>child</b>" }));
show(Keys({ kind: "before", ...hidden({ kind: "spread" }) }));
show(Keys({ ...hidden({ kind: "spread" }), kind: "after" }));
show(Keys({ ...hidden({ a: 1 }), ...hidden({ b: 2, a: 3 }) }));
show(Wrap({ ...at }));
show(Twice({ ...at }));
show(Keys({ ...hidden({}) }));
const plain = { id: "plain" };
show(Keys({ ...plain }));
console.log(Object.keys(at).join(), reads);
