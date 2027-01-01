// Node twin of any_in_common_names.velt.
class Point {
    x = 1;
    toString() {
        return "a point";
    }
    get far() {
        return false;
    }
}
class Named extends Point {
    name = "n";
}
const NAMES = [
    "x",
    "name",
    "far",
    "a",
    "b",
    "0",
    "1",
    "2",
    "length",
    "added",
    "size",
    "get",
    "constructor",
    "toString",
    "toLocaleString",
    "valueOf",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
    "push",
    "map",
    "indexOf",
    "at",
    "flat",
    "toSorted",
    "with",
    "then",
    "",
    "tostring",
    "toStrin",
    "toStringg",
    "hasOwnPropertx",
    "constructo"
];
function answers(x) {
    return NAMES.filter((n)=>n in x).join(" ");
}
function main() {
    const opt = {
        a: 1
    };
    const both = {
        a: 1,
        b: "b"
    };
    const pair = [
        1,
        "two"
    ];
    const record = {
        a: 1,
        size: 2
    };
    const all = [
        [
            "class",
            new Point()
        ],
        [
            "subclass",
            new Named()
        ],
        [
            "object",
            opt
        ],
        [
            "object with b",
            both
        ],
        [
            "numbers",
            [
                1,
                2
            ]
        ],
        [
            "strings",
            [
                "a"
            ]
        ],
        [
            "empty",
            []
        ],
        [
            "tuple",
            pair
        ],
        [
            "record",
            record
        ],
        [
            "frozen",
            Object.freeze({
                a: 1,
                x: 2
            })
        ],
        [
            "frozen array",
            Object.freeze([
                1
            ])
        ]
    ];
    for (const [what, x] of all){
        console.log(`${what}: ${answers(x)}`);
    }
    const list = [
        1
    ];
    console.log(Symbol.iterator in list, "[Symbol.iterator]" in list, Symbol.iterator in all[0][1]);
    console.log(0 in list, 1 in list);
}
main();
