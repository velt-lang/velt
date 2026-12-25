"use strict";
class S {
    [Symbol.dispose]() { throw new Error("s"); }
}
function* f() { try {
    yield 1;
    yield 2;
}
finally {
    throw new Error("long enough to be on the heap " + 1);
} }
async function* a() { try {
    yield 1;
    yield 2;
}
finally {
    throw new Error("long enough to be on the heap " + 2);
} }
function drop() { const i = f(); console.log(i.next().value); }
async function adrop() { const i = a(); const r = await i.next(); console.log(r.value); }
function nested() {
    for (const x of f()) {
        try {
            for (const y of f()) {
                throw new Error("in" + x + y);
            }
        }
        catch (e) {
            return String(e);
        }
    }
    return "none";
}
async function anested() {
    for await (const x of a()) {
        try {
            for await (const y of a()) {
                throw new Error("in" + x + y);
            }
        }
        catch (e) {
            console.log(String(e));
            break;
        }
    }
    return "none";
}
drop();
adrop().then(async () => {
    try {
        console.log(nested());
    }
    catch (e) {
        console.log("n", String(e));
    }
    try {
        console.log(await anested());
    }
    catch (e) {
        console.log("an", String(e));
    }
    outer: for (const q of [1, 2]) {
        try {
            for (const x of f()) {
                continue outer;
            }
        }
        catch (e) {
            console.log(q, String(e));
        }
    }
});
