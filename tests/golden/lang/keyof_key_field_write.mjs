const byCast = {
    a: {
        n: 1
    },
    b: {
        n: 2
    }
};
function bumpCast(s) {
    byCast[s].n++;
}
bumpCast("b");
console.log(byCast);
const byKey = {
    a: {
        n: 1
    },
    b: {
        n: 2
    }
};
function bumpKey(k) {
    byKey[k].n += 4;
}
bumpKey("b");
console.log(byKey);
const lists = {
    a: [
        1
    ],
    b: [
        2
    ]
};
function replace(s) {
    lists[s][0] = 9;
    lists[s].push(3);
}
replace("a");
console.log(lists);
