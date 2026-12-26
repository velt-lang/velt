// Node twin of record_parts_seen_as_objects.velt.
const raw = JSON.parse('{"nested":{"a":{"b":1,"z":0}},"name":"n","x":[1,2]}');
const cfg = raw;
cfg.opts = {
    deep: true
};
cfg.opts.list = [
    "p"
];
cfg.opts.list.push("q");
raw.opts.deep = false;
raw.nested.a.b = 5;
cfg.nested.a.b++;
raw.name += "2";
console.log(cfg.opts.deep, cfg.nested.a.b, cfg.name, JSON.stringify(raw));
cfg.nested = {
    a: {
        b: 100
    }
};
console.log(raw.nested.a.b, cfg.nested.a === cfg.nested.a, raw.nested === cfg.nested);
delete cfg.opts;
console.log("opts" in raw, "x" in cfg, Object.keys(cfg), Object.entries(cfg).length);
cfg.when = null;
console.log(raw.when, cfg.when === null);
const c = {
    ...cfg
};
c.name = "clone";
console.log(cfg.name, c.name, JSON.stringify(c));
console.log(cfg);
for(const k in cfg){
    console.log(k);
}
const pt = {
    x: 1,
    y: 2
};
const lit = {
    x: 5,
    y: 6
};
const rec = {
    id: 1,
    pos: pt
};
const a = rec;
const b = rec;
a.pos.x = 10;
b.pos.x++;
b.tag = "t";
a.id = 3;
console.log(pt.x, b.id, JSON.stringify(rec));
rec.pos = lit;
a.pos.y = 60;
b.pos.x = 50;
console.log(lit.x, lit.y);
const evs = JSON.parse('[{"type":"add","item":{"n":1}},{"type":"del","id":4}]');
for (const e of evs){
    if (e.type === "add") {
        e.item.n += 5;
    } else {
        e.id = 0;
    }
}
console.log(JSON.stringify(evs));
const one = evs[0];
if (one.type === "add") {
    one.item = {
        n: 99
    };
}
console.log(JSON.stringify(evs));
const typed = {
    p: 1
};
const holder = {
    cfg: typed
};
holder.cfg.p = 5;
console.log(typed["p"], JSON.stringify(holder));
const text = JSON.parse('{"name":"n","tree":["a",["b"]],"extra":{"x":[1,{"y":null}]},"by":{"k":["c"]}}');
const page = text;
page.name = "m";
if (Array.isArray(page.tree)) {
    page.tree.push("z");
}
page.by["k"] = "one";
console.log(JSON.stringify(text), JSON.stringify(page.extra));
const last = {
    kind: "list",
    next: null
};
const node = last;
if (node.kind === "list") {
    node.items = [
        7
    ];
    node.items.push(8);
}
console.log(JSON.stringify(last));
