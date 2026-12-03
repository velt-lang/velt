// Node twin of frozen_catch_ctor_name.velt (#4120): prints frozen_catch_ctor_name.out.
"use strict";
// A frozen array's write caught in the same function, whose `catch` reads
// `e.constructor.name` (#4120): the `catch` takes the `TypeError`, as in Node.
const g = [1, 2];
Object.freeze(g);
function inner(h) {
    try {
        h.push(1);
    }
    catch (e) {
        console.log("inner", e.constructor.name, e.message);
    }
}
inner(g);
try {
    g[0] = 5;
}
catch (e) {
    console.log("top", e.constructor.name);
}
console.log(JSON.stringify(g));
