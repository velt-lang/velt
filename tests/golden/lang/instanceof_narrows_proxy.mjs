// Node twin of instanceof_narrows_proxy.velt: prints its .out.

// A class instance narrowed by `instanceof` from a dynamic value that holds a proxy is read and
// written through the proxy, traps and all, as one converted with `as` is (#7006).
class Item {
  id = 2;
  name = "a name long enough to be on the heap";
  next = null;
  label() {
    return `${this.name} (${this.id})`;
  }
}

class Priced extends Item {
  price = 5;
  label() {
    return `${super.label()} for ${this.price}`;
  }
}

class Other {
  id = 9;
}

class Failure extends Error {
  code = 41;
}

const log = [];
const handler = {
  get(t, k) {
    // A method is called without asking for it.
    if (k !== "label") {
      log.push(`get ${String(k)}`);
    }
    return t[k];
  },
  set(t, k, v) {
    log.push(`set ${String(k)}`);
    t[k] = v;
    return true;
  },
};

function proxied(o) {
  return new Proxy(o, handler);
}

function show(what, text) {
  console.log(what, text, log.join(", "));
  log.length = 0;
}

function early(x) {
  if (!(x instanceof Item)) {
    return "no item";
  }
  return x.name;
}

function kept(x) {
  return x instanceof Item ? x : null;
}

function isItem(x) {
  return x instanceof Item;
}

function ofObject(x) {
  return x instanceof Item && x.id > 1 ? x.id : 0;
}

async function later(x) {
  if (x instanceof Item) {
    await null;
    return x.name;
  }
  return "no item";
}

const x = proxied(new Item());
if (x instanceof Item) {
  show("fields", `${x.id} ${x.name}`);
  show("method", x.label());
  x.name = "another name, long enough as well";
  show("written", x.name);
  const item = x;
  item.next = new Item();
  show("as a variable", `${item.id} ${item.next?.id}`);
  const back = item;
  show("the same object", String(back === x));
}
show("early return", `${early(x)}, ${early(new Item())}, ${early(new Other())}, ${early(3)}`);
show("returned", kept(x)?.name ?? "null");
show("type guard", isItem(x) ? x.name : "no item");
show("object", String(ofObject(x)));
show("task", await later(x));

const priced = proxied(new Priced());
if (priced instanceof Item) {
  show("subclass", priced.label());
}
if (priced instanceof Priced) {
  show("its own", String(priced.price));
}

const items = [];
for (const each of [x, new Item(), "text", priced]) {
  if (each instanceof Item) {
    items.push(each);
  }
}
show("in an array", items.map((i) => i.id).join(" "));

try {
  throw proxied(new Failure("a message long enough to be on the heap"));
} catch (e) {
  if (e instanceof Failure) {
    show("caught", `${e.code} ${e.message}`);
  }
}

const plain = new Proxy(new Item(), {});
if (plain instanceof Item) {
  show("no traps", `${plain.id} ${plain.label()}`);
}
