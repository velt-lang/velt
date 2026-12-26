class Bad extends Error {
    code = 7;
}
function save(v) {
    return JSON.stringify(v);
}
function pretty(v) {
    return JSON.stringify(v, null, 2);
}
function deep(v) {
    return "[" + save(v) + "]";
}
function gen(v) {
    return JSON.stringify(v);
}
function check(name, f) {
    try {
        console.log(name, f());
    } catch (e) {
        console.log(name, e instanceof Bad ? "Bad " + e.code : "other " + String(e));
    }
}
const method = {
    toJSON () {
        throw new Bad("m");
    }
};
const arrow = {
    toJSON: ()=>{
        throw new Bad("a");
    }
};
const fn = {
    toJSON: function() {
        throw new Bad("f");
    }
};
function made() {
    throw new Bad("made");
}
const elsewhere = {
    toJSON: made
};
class Field {
    n = 1;
    toJSON = ()=>{
        throw new Bad("field");
    };
}
const typed = {
    toJSON () {
        throw new Bad("typed");
    }
};
const rec = {};
rec["toJSON"] = ()=>{
    throw new Bad("rec");
};
const fine = {
    toJSON: ()=>"fine"
};
class Writer {
    body(v) {
        return JSON.stringify(v);
    }
    static of(v) {
        return JSON.stringify({
            v
        });
    }
    get text() {
        return JSON.stringify(method);
    }
}
check("method", ()=>save(method));
check("arrow", ()=>save(arrow));
check("function", ()=>save(fn));
check("elsewhere", ()=>save(elsewhere));
check("field", ()=>save(new Field()));
check("typed", ()=>save(typed));
check("record", ()=>save(rec));
check("array", ()=>save([
        1,
        method
    ]));
check("object", ()=>save({
        a: {
            b: method
        }
    }));
check("pretty", ()=>pretty(method));
check("deep", ()=>deep(arrow));
check("generic", ()=>gen(method));
check("generic any", ()=>gen(method));
check("instance", ()=>new Writer().body(arrow));
check("static", ()=>Writer.of(arrow));
check("getter", ()=>new Writer().text);
check("map", ()=>[
        method
    ].map((m)=>JSON.stringify(m)).join());
check("fine", ()=>save(fine));
check("fine2", ()=>save({
        n: 1
    }));
function typedSave(v) {
    return JSON.stringify(v);
}
check("param", ()=>typedSave({
        n: 1,
        toJSON () {
            throw new Bad("p");
        }
    }));
async function send(v) {
    await null;
    return JSON.stringify(v);
}
send(method).catch((e)=>console.log("async", e instanceof Bad));
async function main() {
    try {
        await send(arrow);
    } catch (e) {
        console.log("await", e instanceof Bad);
    } finally{
        console.log("finally");
    }
}
main();
const byText = (a, b)=>JSON.stringify(a) < JSON.stringify(b) ? -1 : 1;
console.log([
    3,
    1,
    2
].sort(byText).join());
