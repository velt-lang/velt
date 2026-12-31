// A field that the program adds through a cast to an object of a class of std's stays on it, for the next cast
// and wherever the object goes; an object that gets none has none.

function put(v, text) { const s = v; s.label = text; s.more = [1, 2]; }
function get(v) { const s = v; return `${s.label ?? "none"} ${s.more?.length ?? 0}`; }
class Named extends Map { own = 1; }
class MyError extends Error { code = 7; }
const all = [
  ["event", new Event("a"), new Event("b")],
  ["map", new Map([["k", 1]]), new Map()],
  ["my map", new Named(), new Named()],
  ["set", new Set([1]), new Set()],
  ["url", new URL("http://a.b/?q=1"), new URL("http://c.d/")],
  ["blob", new Blob(["abc"]), new Blob([])],
  ["error", new Error("e"), new Error("f")],
  ["type error", new TypeError("e"), new TypeError("f")],
  ["my error", new MyError("e"), new MyError("f")],
  ["date", new Date(5), new Date(6)],
  ["regexp", /a/g, /b/],
  ["signal", new AbortController().signal, new AbortController().signal],
  ["params", new URLSearchParams("a=1"), new URLSearchParams("")],
  ["target", new EventTarget(), new EventTarget()],
];
for (const [name, a, b] of all) {
  put(a, name);
  console.log(name, "|", get(a), "|", get(b), "|", Object.keys(a).includes("label"), "label" in a, "label" in b);
}
// A handler notes something on an event, the next one reads it.
const event = new Event("click");
put(event, "x");
const target = new EventTarget();
target.addEventListener("click", (e) => { console.log("handler 1", e.type, get(e)); put(e, "from 1"); });
target.addEventListener("click", (e) => { console.log("handler 2", get(e)); });
target.dispatchEvent(event);
console.log(get(event), event.type);
// The object works as before, and another made of it has no such field.
const map = new Map([["k", 1]]);
put(map, "map");
map.set("z", 2);
console.log(map.size, [...map.keys()].join(), get(map), "|", get(new Map(map)));
const url = new URL("http://a.b/x");
put(url, "url");
url.pathname = "/y";
console.log(url.href, get(url), JSON.stringify(url));
const set = new Set([1]);
put(set, "set");
const empty = new Map();
put(empty, "empty");
console.log(map, set, empty, new Map(), { map });
console.log(JSON.stringify(map), JSON.stringify({ map, set, none: new Map() }));
// One without such a field has none in JSON: its entries are no fields.
console.log(JSON.stringify({ map, plain: new Map([["k", 1]]), keys: new Set(["k"]) }));
const mine = new Named(), text = set;
put(mine, "mine");
console.log(mine, new Named(), JSON.stringify(mine), JSON.stringify(text));
const any = map;
console.log(any.label, Object.keys(map).join(), { ...any }.label, delete (any).label, get(map), "label" in any);

(any).self = map;
console.log((any).self === map);
(any).self = null;
