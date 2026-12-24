// Node twin of empty_array_methods.velt.
console.log([].pop(), [].shift(), [].splice(0, 1), [].at(0));
console.log([].find((x)=>true), [].findLast((x)=>true));
const b = [].pop();
console.log(b, b === undefined, typeof b, `${b}`);
console.log({
    a: [].pop(),
    b: [
        [].shift()
    ]
}, [
    [].pop(),
    1
], [].pop() ?? "none");
console.log([
    []
].map((x)=>x.pop()), [
    []
][0].shift(), [
    []
].pop());
console.log([].slice().pop(), [].concat([]).pop(), [
    ...[]
].pop(), Array.from([]).pop());
console.log([].map((x)=>x).pop(), [].filter((x)=>true).shift());
function last() {
    return [].pop();
}
console.log(last());
const empty = [];
console.log(empty.pop(), empty.shift(), empty.splice(0), empty.length);
for (const x of [
    undefined,
    undefined
].splice(0, 1))console.log(x);
async function later() {
    return [].pop();
}
console.log(await later());
