// The elements of the program as calls with a props object, as JSX compiles to.
function Keys(p) {
  return `<i>${JSON.stringify(p)}</i>`;
}

function show(e) {
  console.log(e.replaceAll('"', "'"));
}

const plain = { z: 1, id: "a long text for the heap" };
const proxied = new Proxy(plain, {
  get(target, key) {
    return key === "z" ? 5 : Reflect.get(target, key);
  },
});
const view = { id: "a view, a long text for the heap", more: [2], z: 3 };
show(Keys({ ...plain }));
show(Keys({ ...proxied }));
show(Keys({ ...view }));
show(Keys({ kind: "k", ...view, id: "after" }));
