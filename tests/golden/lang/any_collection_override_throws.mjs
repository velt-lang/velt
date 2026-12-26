// Node twin of any_collection_override_throws.velt: prints any_collection_override_throws.out.
class Bag extends Map {
    get(k) {
        if (k === "bad") {
            throw new RangeError("get");
        }
        return super.get(k);
    }
    has(k) {
        if (k === "bad") {
            throw new RangeError("has");
        }
        return super.has(k);
    }
    set(k, v) {
        if (k === "bad") {
            throw new RangeError("set");
        }
        return super.set(k, v);
    }
    delete(k) {
        if (k === "bad") {
            throw new RangeError("delete");
        }
        return super.delete(k);
    }
}
class Tags extends Set {
    has(k) {
        if (k === "bad") {
            throw new RangeError("has");
        }
        return super.has(k);
    }
    add(k) {
        if (k === "bad") {
            throw new RangeError("add");
        }
        return super.add(k);
    }
}
function t(name, f) {
    try {
        console.log(name, f());
    } catch (e) {
        console.log(name, String(e));
    }
}
const b = new Bag([
    [
        "a",
        1
    ]
]);
const s = new Tags([
    "x"
]);
t("get", ()=>b.get("a") + b.get("bad"));
t("has", ()=>b.has("a") && b.has("bad"));
t("set", ()=>b.set("c", 3).size + b.set("bad", 1).size);
t("delete", ()=>b.delete("c") && b.delete("bad"));
t("add", ()=>s.add("y").size + s.add("bad").size);
t("set has", ()=>s.has("x") && s.has("bad"));
t("new Bag", ()=>new Bag([
        [
            "bad",
            1
        ]
    ]).size);
t("new Tags", ()=>new Tags([
        "bad"
    ]).size);
t("spread", ()=>[
        ...b,
        ...s
    ].join());
t("Reflect.has", ()=>Reflect.has(b, "get"));
t("Reflect.get", ()=>Reflect.get(b, "size"));
t("Reflect.ownKeys", ()=>Reflect.ownKeys(b).length);
const r = {
    x: 1
};
t("own", ()=>r.hasOwnProperty("x") && !("bad" in r));
t("record get", ()=>String(Reflect.get(r, "x")) + Reflect.get(r, "bad"));
t("record has", ()=>Reflect.has(r, "bad"));
t("record set", ()=>Reflect.set(r, "bad", 2));
t("record keys", ()=>Reflect.ownKeys(r).join());
t("record delete", ()=>Reflect.deleteProperty(r, "x"));
t("record text", ()=>JSON.stringify(r) + r);
const p = {
    q: 1
};
p["bad"] = 2;
t("typed", ()=>JSON.stringify(p) + ("bad" in p) + p["bad"] + Object.entries(p).join());
t("clone", ()=>structuredClone(p)["bad"]);
const o = new Proxy(p, {});
t("proxy", ()=>Object.keys(o).join() + o["bad"]);
delete p["bad"];
t("deleted", ()=>Object.keys({
        ...p,
        z: 3
    }).join());
t("Symbol.for", ()=>Symbol.for("bad") === Symbol.for("bad"));
t("keyFor", ()=>Symbol.keyFor(Symbol.for("bad")));
const doc = JSON.parse('{ "bad": { "a": [1, { "bad": 2 }] } }');
t("parsed", ()=>JSON.stringify(doc) + doc.bad.a[1].bad);
