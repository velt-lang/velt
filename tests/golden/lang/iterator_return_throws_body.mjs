"use strict";
class It {
    n = 0;
    next() { this.n++; return { value: this.n, done: false }; }
    return() { throw new Error("close"); }
}
class C {
    [Symbol.iterator]() { return new It(); }
}
class AIt {
    n = 0;
    async next() { this.n++; return { value: this.n, done: false }; }
    async return() { throw new Error("aclose"); }
}
class AC {
    [Symbol.asyncIterator]() { return new AIt(); }
}
try {
    for (const x of new C()) {
        throw new Error("body" + x);
    }
}
catch (e) {
    console.log(String(e));
}
try {
    for (const x of new C()) {
        break;
    }
}
catch (e) {
    console.log(String(e));
}
async function m() {
    try {
        for await (const x of new AC()) {
            throw new Error("body" + x);
        }
    }
    catch (e) {
        console.log(String(e));
    }
    try {
        for await (const x of new AC()) {
            break;
        }
    }
    catch (e) {
        console.log(String(e));
    }
}
m().then(() => console.log("end"));
