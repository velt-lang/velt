// Node twin of closure_capture_changed_runs.velt.
function keepAndRun(into, h) {
  for (let i = 0; i < 20; i++) {
    into.push(() => i);
  }
  into.push(h);
  console.log(h());
}
function runs(hooks) {
  keepAndRun(hooks, () => hooks.length);
}
function intoRecord(props) {
  props["onUpdate"] = () => props["value"];
}
function intoAny(xs) {
  xs.push(() => xs.length);
}
class Subscribers {
  hooks = [];
  subscribe(h) {
    this.hooks.push(h);
    return h();
  }
}
function idOf(t) {
  return t === t ? 1 : 0;
}
function subscribeSelf(t, all) {
  all.set(t, t.subscribe(() => idOf(t)));
}
runs([]);
const props = { value: 5 };
intoRecord(props);
props["value"] = 6;
console.log(props["onUpdate"]());
const xs = [1, 2];
intoAny(xs);
console.log(xs[2]());
const all = new Map();
const t = new Subscribers();
subscribeSelf(t, all);
console.log(all.get(t), t.hooks.length);
