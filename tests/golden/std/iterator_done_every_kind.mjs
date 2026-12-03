// The Node twin of tests/golden/std/iterator_done_every_kind.velt (the same program without
// its types).
function show(label, r) {
  console.log(label, r, "value" in r, r.value === undefined, JSON.stringify(r));
}

function parts(label, r) {
  console.log(label, r.done, "value" in r, r.value === undefined, JSON.stringify(r));
}

function* gen() {
  yield 1;
}

async function* agen() {
  yield 1;
}

function last(it) {
  let r = it.next();
  while (!r.done) {
    r = it.next();
  }
  return r;
}

async function lastAsync(it) {
  let r = await it.next();
  while (!r.done) {
    r = await it.next();
  }
  return r;
}

function* caught() {
  try {
    yield 1;
  } catch (e) {}
}

function* echo() {
  const x = yield 1;
  console.log("echo got", x);
}

async function main() {
  show("array", last([1, 2][Symbol.iterator]()));
  show("array empty", [][Symbol.iterator]().next());
  const m = new Map([["a", 1]]);
  show("map entries", last(m.entries()));
  show("map keys", last(m.keys()));
  show("map values", last(m.values()));
  show("map iterator", last(m[Symbol.iterator]()));
  const s = new Set([1]);
  show("set values", last(s.values()));
  show("set entries", last(s.entries()));
  show("string", last("ab"[Symbol.iterator]()));
  const g = gen();
  show("generator end", last(g));
  show("generator again", g.next());
  show("generator return", gen().return());
  const t = gen();
  t.next();
  try {
    t.throw(new Error("x"));
  } catch (e) {
    show("generator after throw", t.next());
  }
  show("helper map", last(new Set([1, 2]).values().map((x) => x * 2)));
  show("helper filter", last(new Set([1, 2]).values().filter((x) => x > 1)));
  show("helper take", last(new Set([1, 2]).values().take(1)));
  show("helper drop", last(new Set([1, 2]).values().drop(1)));
  show("helper flatMap", last(new Set([1, 2]).values().flatMap((x) => [x, x])));
  show("async generator end", await lastAsync(agen()));
  show("async generator return", await agen().return());
  const rs = new ReadableStream({
    start(c) {
      c.enqueue("a");
      c.close();
    },
  });
  const reader = rs.getReader();
  await reader.read();
  show("stream read", await reader.read());
  const open = new ReadableStream({
    start(c) {
      c.enqueue("c");
    },
  });
  parts("stream iterator return", await open[Symbol.asyncIterator]().return());
  const closed = new ReadableStream({
    start(c) {
      c.enqueue("d");
      c.close();
    },
  });
  parts("stream iterator end", await lastAsync(closed[Symbol.asyncIterator]()));
  const body = new Response("ab").body;
  parts("response body end", await lastAsync(body[Symbol.asyncIterator]()));
  const body2 = new Response("cd").body;
  parts("response body return", await body2[Symbol.asyncIterator]().return());
  const req = new Request("http://localhost/", { method: "POST", body: "ef" }).body;
  parts("request body end", await lastAsync(req[Symbol.asyncIterator]()));
  const mk = m.keys();
  last(mk);
  show("map keys again", mk.next());
  const sv = s.values();
  last(sv);
  show("set values again", sv.next());
  const c = caught();
  c.next();
  show("generator throw caught", c.throw(new Error("y")));
  const ev = echo();
  ev.next();
  show("generator next(v) end", ev.next(2));
  show("generator next(v) again", ev.next(3));
  const hm = new Set([1, 2]).values().map((x) => x * 2);
  hm.next();
  show("helper return", hm.return());
  const again = new ReadableStream({
    start(c) {
      c.enqueue("e");
      c.close();
    },
  });
  const ai = again[Symbol.asyncIterator]();
  await lastAsync(ai);
  parts("stream iterator again", await ai.next());
  parts("stream iterator return after end", await ai.return());
  const kept = new ReadableStream({
    start(c) {
      c.enqueue("f");
    },
  });
  parts("stream preventCancel return", await kept.values({ preventCancel: true }).return());
  const req2 = new Request("http://localhost/", { method: "POST", body: "gh" }).body;
  parts("request body return", await req2[Symbol.asyncIterator]().return());
}

main();
