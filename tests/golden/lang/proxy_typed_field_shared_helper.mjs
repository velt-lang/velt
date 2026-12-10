// Node twin of tests/golden/lang/proxy_typed_field_shared_helper.velt.
class SigxError extends Error {}

class Item {
  constructor(name, rank) {
    this.name = name;
    this.rank = rank;
  }
}

let failing = "nope";

function proxied(name, rank) {
  return new Proxy(new Item(name, rank), {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  });
}

const items = [proxied("c", 3), proxied("a", 1), proxied("b", 2)];

function key(it) {
  return it.rank;
}

function byKey(a, b) {
  return key(a) - key(b);
}

function nameLength(it) {
  return it.name.length;
}

let auditCaught = false;

function audit(it) {
  return it.name;
}

function cmpAudit(a, b) {
  try {
    audit(a);
  } catch (e) {
    auditCaught = e instanceof SigxError;
  }
  return b.rank - a.rank;
}

function order() {
  return items.map((it) => it.name).join("");
}

items.sort(byKey);
console.log("byKey", order());
items.sort((a, b) => nameLength(a) - nameLength(b) || key(b) - key(a));
console.log("wrapper", order());
failing = "name";
items.sort(cmpAudit);
console.log("cmpAudit", items.map((it) => String(it.rank)).join(""), "audit caught", auditCaught);
failing = "rank";
try {
  console.log("key", key(items[0]));
} catch (e) {
  console.log("key caught", e instanceof SigxError, e.message);
}
failing = "name";
try {
  console.log("audit", audit(items[0]));
} catch (e) {
  console.log("audit later caught", e instanceof SigxError, e.message);
}
try {
  console.log("nameLength", nameLength(items[0]));
} catch (e) {
  console.log("nameLength caught", e instanceof SigxError, e.message);
}
failing = "nope";
console.log("end", order());
