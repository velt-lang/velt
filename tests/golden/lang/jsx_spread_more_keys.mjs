// The elements of the program as calls with a props object, as JSX compiles to.
function Keys(p) {
  return `<i>${JSON.stringify(p)}</i>`;
}

function Wrap(p) {
  const { id, ...rest } = p;
  return Keys({ id: `wrapped ${id}`, ...rest });
}

function Of(p) {
  return `<u>${Object.keys(p).join()}</u>`;
}

function Plain(p) {
  return `<b>${p.id}</b>`;
}

class Point {
  id = "a point, a long text for the heap";
  y = 2;
  #hidden = 3;
  get sum() {
    return this.y + this.#hidden;
  }
}

function show(e) {
  console.log(e.replaceAll('"', "'"));
}

let calls = 0;
function made() {
  calls += 1;
  return { list: [calls, 2], id: `made ${calls}, a long text for the heap`, inner: { deep: true } };
}

/** `key` is the element's, not a prop. */
function unkeyed({ key, ...props }) {
  return props;
}

const t = { z: 1, id: "typed, a long text for the heap", y: [1] };
show(Keys({ ...t }));
show(Keys({ id: "before", ...t }));
show(Keys({ ...t, id: "after", kind: "k" }));
show(Keys({ ...made() }));
show(Keys({ ...new Point() }));
show(Wrap({ ...t }));
show(Wrap({ ...made() }));
show(Plain({ ...t }));
show(Keys(unkeyed({ id: "with a key", key: "k", z: 2 })));

const r = { a: "b, a long text for the heap", c: "d" };
show(Keys({ id: "record", ...r }));
r.kind = "of the record";
show(Keys({ id: "record", kind: "before", ...r }));
show(Keys({ ...r, id: "record", kind: "after" }));
show(Wrap({ id: "record", ...r }));
const none = {};
show(Keys({ id: "none", ...none }));
t.y.push(2);
show(Keys({ ...t, ...r, id: "both" }));
show(Of({ value: 1, ...t }));
show(Of({ ...{ value: "text", more: 1, id: "of" } }));
function maybe(yes) {
  return yes ? { kind: "there", more: "a long text for the heap" } : undefined;
}
show(Keys({ id: "before", ...maybe(true) }));
show(Keys({ id: "alone", ...maybe(false) }));
console.log(JSON.stringify(t), JSON.stringify(r), calls);
