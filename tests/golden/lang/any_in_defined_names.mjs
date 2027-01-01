// Node twin of any_in_defined_names.velt.
const NAMES = [
    "a",
    "b",
    "added",
    "late",
    "toString",
    "hasOwnProperty",
    "__proto__",
    "length",
    "at",
    "none",
    ""
];
function answers(x) {
    return NAMES.filter((n)=>n in x).join(" ");
}
function main() {
    const one = {
        a: 1
    };
    const other = {
        a: 2
    };
    const list = [
        1,
        2
    ];
    console.log(answers(one), "|", answers(other), "|", answers(list));
    Object.defineProperty(one, "added", {
        value: 2,
        enumerable: false
    });
    Object.defineProperty(other, "late", {
        value: 3,
        configurable: true
    });
    console.log(answers(one), "|", answers(other), "|", answers(list));
    Object.defineProperty(one, "toString", {
        value: "own"
    });
    delete other.late;
    console.log(answers(one), "|", answers(other), "|", one.toString);
}
main();
