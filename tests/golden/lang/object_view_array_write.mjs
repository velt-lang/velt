const p = {
    x: 1,
    y: "a"
};
const one = p;
one.x = 6;
const arr = [
    {
        x: 1,
        y: "b"
    },
    {
        x: 2,
        y: "c"
    }
];
const views = arr;
console.log(p.x, arr[1].x, views[1].x);
views[1].x = 9;
console.log(arr[1].x, arr[1].y, views[1].x, arr[0].x);
