class N {
    next = null;
    name;
    key = null;
    v;
    constructor(v){
        this.v = v;
    }
    get fresh() {
        return new N(this.v);
    }
}
function chain(x) {
    x.next ??= new N(5);
    x.next.next ??= new N(6);
    x.next.next.next ??= new N(7);
    x.next.next.v ||= 9;
    x.next.next.v &&= x.next.next.v + 1;
    return x.next.next.v * 10 + x.next.next.next.v;
}
function names(x) {
    x.next ??= new N(1);
    x.next.name ??= "ab";
    x.next.name = x.next.name + "c";
    x.next.key ||= 4;
    const key = x.next.key;
    x.next["next"] ??= new N(2);
    return `${x.next.name.length} ${key} ${x.next["next"].v}`;
}
function loop(x) {
    const out = [];
    x.next = new N(1);
    for(let i = 0; i < 4; i++){
        x.next.name ??= "n" + i;
        out.push(x.next.name.toUpperCase());
        if (i % 2 === 1) {
            x.next.name = undefined;
        }
    }
    out.push(String(x.next.name));
    return out.join();
}
function cleared(x) {
    x.next = new N(1);
    x.next.key ??= "set";
    const same = x.next;
    same.key = null;
    const key = x.next.key;
    return JSON.stringify({
        key,
        again: x.next.key
    });
}
function result(x) {
    if (x.next === null) {
        return "none";
    }
    x.next.key ??= "set";
    const same = x.next;
    same.key = null;
    return x.next.key;
}
function pattern(x) {
    x.next = new N(1);
    x.next.key ??= "set";
    const same = x.next;
    same.key = null;
    const [key, { again }] = [
        x.next.key,
        {
            again: x.next.key
        }
    ];
    return `${key} ${again}`;
}
function tested(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    switch(typeof x.next.key){
        case "string":
            return x.next.key;
        default:
            return "number";
    }
}
function chosen(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    return typeof x.next.key === "string" ? x.next.key : "number";
}
function chosenLater(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    cut(x);
    return typeof x.next.key === "string" ? x.next.key : "cut";
}
function copied(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    cut(x);
    const key = x.next.key;
    const again = key;
    return again;
}
function copiedTested(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    cut(x);
    const key = x.next.key;
    if (key === null) {
        return "cut";
    }
    return key;
}
function neither(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    cut(x);
    if (typeof x.next.key === "string") {
        return "string";
    }
    return x.next.key;
}
function copiedKind(x, clear) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    if (clear) {
        cut(x);
    }
    const key = x.next.key;
    if (typeof key === "string") {
        return key.length;
    }
    return key;
}
function copiedAtOnce(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    const key = x.next.key;
    return typeof key === "string" ? key : "number";
}
class Lazy {
    text = null;
}
function lazy(x) {
    x.at.text ??= "lazy";
    return x.at.text;
}
function cut(x) {
    if (x.next !== null) {
        x.next.key = null;
    }
    return true;
}
function cutFirst(x) {
    x.next ??= new N(1);
    x.next.key ??= "text";
    return cut(x) ? x.next.key : 1;
}
function getter(x) {
    x.fresh.key ??= 5;
    const key = x.fresh.key;
    return `${key} ${x.fresh.key === null}`;
}
let reads = [];
function watched(target) {
    return new Proxy(target, {
        get: (o, key)=>{
            reads.push(String(key));
            const v = o[key];
            return v instanceof N ? watched(v) : v;
        }
    });
}
const root = new N(1);
console.log(chain(root), chain(root));
console.log(names(new N(1)));
console.log(loop(new N(1)));
console.log(cleared(new N(1)));
const held = new N(1);
console.log(result(held));
held.next = new N(2);
console.log(result(held), pattern(new N(1)));
console.log(tested(new N(1)).length, chosen(new N(1)).length, chosenLater(new N(1)).length);
console.log(lazy({
    at: new Lazy()
}).length, cutFirst(new N(1)));
console.log(copied(new N(1)), copiedTested(new N(1)).toString());
console.log(neither(new N(1)), copiedKind(new N(1), true), copiedKind(new N(1), false));
console.log(copiedAtOnce(new N(1)).length);
console.log(getter(new N(1)));
const seen = watched(new N(1));
console.log(chain(seen));
console.log(reads.join());
reads = [];
console.log(names(watched(new N(1))), reads.join());
console.log(loop(watched(new N(1))));
