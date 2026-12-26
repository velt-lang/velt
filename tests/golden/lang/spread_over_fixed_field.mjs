// check: no leaks
// A field whose type has one value, before a spread.

const Only = { One: 3 };
function hidden(more) { return Object.assign({ x: 1 }, more); }
function show(f) {
  try { console.log(f()); } catch (e) { console.log("refused", (e).name); }
}
const plain = hidden({ more: 2 });
show(() => { const e = { kind: "button", ...plain }; return e; });
show(() => { const e = { kind: "button", ...hidden({ kind: "button" }) }; return e; });
show(() => { const e = { n: 5, ...hidden({ n: 5 }) }; return e.n; });
show(() => { const e = { b: true, ...hidden({ b: true }) }; return e.b; });
show(() => { const e = { z: null, ...hidden({ z: null }) }; return e.z; });
show(() => { const e = { u: undefined, ...hidden({ q: 4 }) }; return e.u; });
show(() => { const e = { c: Only.One, ...hidden({ c: 3 }) }; return e.c; });
show(() => { const e = { kind: "button", ...hidden({ kind: "button" }) }; return e; });

function made(at, id) { return { kind: "button", id, tag: 1, ...at }; }
show(() => made(hidden({ id: "from the spread, a long text" }), "own, a long text too"));
const two = (a, b) => ({ kind: "button", ...a, id: "between", tag: 1, ...b });
show(() => two(hidden({ kind: "button", id: "lost" }), hidden({ more: [1, 2] })));
show(() => ({ outer: { kind: "button", ...hidden({ y: 1 }) }, n: 1 }));
show(() => JSON.stringify(made(hidden({ z: 1 }), "j")));
async function later(at) { await null; return { kind: "button", id: "async", tag: 1, ...at }; }
console.log(await later(hidden({ w: "w" })));
