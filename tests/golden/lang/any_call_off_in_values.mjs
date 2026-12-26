// check: no leaks
// A function that calls through `any` in a closure held by an array, given to a function type whose
// `throws` names another error: such calls throw nothing in the functions used as values, and the
// `catch`es of the rest of the program still take what theirs throw.
function check(x) {
    if (x < 0) {
        throw new RangeError("neg " + x);
    }
    return x;
}
const table = { check };
function other() {
    try {
        table.check(-5);
        console.log("no");
    }
    catch (e) {
        console.log("caught " + e.message);
    }
}
other();
try {
    table.check(-6);
}
catch (e) {
    console.log("top " + e.message);
}
const jobs = [(x) => table.check(x)];
function both(x) {
    if (x > 10) {
        throw new TypeError("big");
    }
    return jobs[0](x);
}
const g = both;
for (const x of [1, 11]) {
    try {
        console.log(g(x));
    }
    catch (e) {
        console.log("caught", `${e}`);
    }
}
