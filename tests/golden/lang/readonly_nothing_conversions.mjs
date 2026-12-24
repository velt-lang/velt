// What readonly_nothing_conversions.velt prints, computed by Node.
// node tests/golden/lang/readonly_nothing_conversions.mjs > tests/golden/lang/readonly_nothing_conversions.out
"use strict";
const long = "a string that is long enough for the heap ";
class A {
    name;
    constructor(name) {
        this.name = name;
    }
}
function showA(list) {
    console.log(list);
}
function converted(entry) {
    const list = entry[1];
    showA(list);
}
class B {
    name;
    constructor(name) {
        this.name = name;
    }
}
function showB(list) {
    console.log(list);
}
function castUndefined(o) {
    const list = o.list;
    showB(list ?? null);
}
class C {
    name;
    constructor(name) {
        this.name = name;
    }
}
function showC(list) {
    console.log(list);
}
function castNull(list) {
    showC(list ?? undefined);
}
class D {
    name;
    constructor(name) {
        this.name = name;
    }
}
function showD(rows) {
    console.log(rows);
}
function inLoop(all) {
    for (const rows of all) {
        showD(rows ?? null);
    }
}
class E {
    name;
    constructor(name) {
        this.name = name;
    }
}
function showE(list) {
    console.log(list);
}
function inMap(all) {
    for (const entry of all) {
        const list = entry[1];
        showE(list);
    }
}
const tuple = ["t", [new A(long + 1)]];
const object = { list: [new B(long + 2)] };
const nullable = [new C(long + 3)];
const rows = [[[new D(long + 4)], [new D(long + 5)]], null];
const map = new Map([["e", [new E(long + 6)]]]);
for (let i = 0; i < 2; i++) {
    converted(tuple);
    castUndefined(object);
    castNull(nullable);
    inLoop(rows);
    inMap(map);
}
console.log(tuple, object, nullable);
console.log(rows, map);
