// Node twin of any_object_array_fits.velt: prints its .out.

function raise(r) {
    r.n += 1;
    r.nums.push(6);
}
const own = {
    nums: [
        1,
        2
    ],
    n: 1
};
own.nums.push(3);
own.nums[0] = -4;
raise(own);
own.extra = 5;
console.log(JSON.stringify(own));
function add(o, x) {
    o.nums.push(x);
}
const more = {
    nums: [
        1
    ],
    n: 1
};
add(more, 2);
raise(more);
more.extra = 6;
console.log(JSON.stringify(more));
function pass(r) {
    return r;
}
const first = {
    name: "n",
    e: 1
};
const back = pass(first);
const five = 5;
back[five] = "five";
back[7] = "seven";
back.name = "m";
console.log(back[5], back[7], back.name, Object.keys(back).join());
