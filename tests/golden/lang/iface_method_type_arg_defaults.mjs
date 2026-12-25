const named = {
    x: "x",
    all: [],
    pick (k, ...rest) {
        return k + rest.length;
    },
    opt (...rest) {
        return rest;
    },
    first (a, ...rest) {
        return `${typeof a} ${rest.length}`;
    },
    two (a, ...rest) {
        return rest;
    }
};
const none = named.opt();
none.push(1, 2);
console.log(none, named.first(), named.opt().length);
const lists = named.two("a");
lists.push([
    "b"
]);
console.log(lists);
console.log(named.opt("s", "t"), named.first("a"), named.first("a", "b"), named.first());
console.log(named.two("a", [
    "b"
]), named.opt(), named.opt(true));
console.log(named.pick(4), named.pick(4, 5, 6));
const base = named;
const more = base.opt();
more.push(7);
console.log(more, base.first(), base.pick(1), base.all.length);
class Box {
    all = [
        "z"
    ];
    pick(k, ...rest) {
        return k.length + rest.length;
    }
    opt(...rest) {
        return rest;
    }
    first(a, ...rest) {
        return `box ${typeof a}`;
    }
    two(a, ...rest) {
        return rest;
    }
}
const boxed = new Box();
const words = boxed.opt();
words.push("one more word than fits in line");
console.log(words, boxed.first(), boxed.pick("abc"), boxed.two(1).length);
