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
