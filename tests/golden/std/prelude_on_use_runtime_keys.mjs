// Prelude modules loaded on use (#2248): members reached through `any`, by a written name or by
// a key known only at run time, answer as they do with the whole prelude loaded. `in` and
// `Reflect.has` on a built-in answer from lists of Node's names; a call through `any` by a
// written name dispatches through std code naming what it calls.
function key(parts) {
  return parts.join("");
}

function main() {
  const o = {};
  const wm = new WeakMap();
  const ws = new WeakSet();
  wm.set(o, 1);
  ws.add(o);
  const set = key(["s", "et"]);
  const has = key(["h", "as"]);
  const nope = key(["no", "pe"]);
  console.log(set in wm, has in ws, nope in wm);
  console.log(Reflect.has(wm, set), Reflect.has(ws, has), Reflect.has(ws, nope));
  console.log(wm.get(o), ws.has(o), wm.has({}));
  const ref = new WeakRef(o);
  console.log(key(["de", "ref"]) in ref, ref.deref() === o);
  console.log(typeof setTimeout, typeof clearInterval);
}
main();
