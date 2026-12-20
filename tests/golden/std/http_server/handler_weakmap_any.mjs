// Node twin of handler_weakmap_any.velt (node:http in place of `serve`).
import http from "node:http";

const seen = [];

function remember(v) {
  for (let i = 0; i < seen.length; i++) {
    if (seen[i] === v) return i;
  }
  seen.push(v);
  return seen.length - 1;
}

function reactive(target) {
  return new Proxy(target, {
    get(t, key, receiver) {
      return Reflect.get(t, key, receiver);
    },
  });
}

const key = { id: 1 };

function counter(start) {
  const state = reactive({ count: start });
  const weak = new WeakMap();
  weak.set(key, start + 1);
  const viewed = reactive(weak);
  return `<button>${state.count} ${remember(viewed)} ${remember(state)} ${remember(viewed)} ${weak.get(key)}</button>`;
}

function reasons() {
  const c = new AbortController();
  c.abort("stop");
  const plain = new AbortController();
  plain.abort();
  const both = AbortSignal.any([new AbortController().signal, c.signal]);
  let thrown = "";
  try {
    plain.signal.throwIfAborted();
  } catch (e) {
    thrown = e.name;
  }
  return `${c.signal.reason} ${plain.signal.reason.name} ${both.reason} ${thrown}`;
}

const server = http.createServer((req, res) => res.end(counter(1)));
server.listen(0, async () => {
  const res = await fetch(`http://127.0.0.1:${server.address().port}/`);
  console.log(await res.text());
  console.log(reasons());
  server.close();
});
