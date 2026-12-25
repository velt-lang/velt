// Node twin of record_view_field_kinds.velt.
var Level = /*#__PURE__*/ function(Level) {
    Level[Level["Low"] = 0] = "Low";
    Level[Level["High"] = 5] = "High";
    return Level;
}(Level || {});
var Name = /*#__PURE__*/ function(Name) {
    Name["A"] = "a";
    Name["B"] = "b";
    return Name;
}(Name || {});
class Box {
    mode = "off";
    step = 1;
    got = "";
    set level(v) {
        this.got = "level " + v;
    }
}
const t = {
    half: 1,
    brain: 1,
    digit: 1,
    digitOr: null,
    mixed: "a",
    yes: null,
    one: 7,
    word: null,
    level: 0,
    name: "a",
    levelOr: null,
    xs: [
        1
    ],
    ints: [
        1
    ],
    rows: [],
    words: [],
    tuple: [
        1,
        "a"
    ],
    rec: {
        a: 1
    },
    counts: {
        a: 1
    },
    point: {
        x: 1
    },
    pointOr: null,
    fn: (x)=>x,
    either: "e",
    intOr: 1,
    last: ""
};
const r = t;
r["half"] = 2.5;
r["brain"] = 2.5;
r["digit"] = 2;
r["digitOr"] = 1;
r["digitOpt"] = 2;
r["mixed"] = 1;
r["yes"] = true;
r["one"] = 7;
r["word"] = "x";
r["wordOpt"] = "y";
r["level"] = 5;
r["name"] = "b";
r["levelOr"] = 5;
r["last"] = "1";
console.log(t.half, t.brain, t.digit, t.digitOr, t.digitOpt, t.mixed, t.yes, t.one);
console.log(t.word, t.wordOpt, t.level === 5, t.name === "b", t.levelOr, t.last);
r["xs"] = [];
r["ints"] = [
    4,
    5
];
r["rows"] = [
    [
        1
    ],
    []
];
r["words"] = [
    "x",
    "y"
];
r["tuple"] = [
    2,
    "b"
];
r["rec"] = {
    b: 2
};
r["counts"] = {
    c: 3
};
r["point"] = {
    x: 2,
    y: 3
};
r["pointOr"] = {
    x: 4
};
r["fn"] = ()=>9;
r["either"] = [];
r["intOr"] = "text";
r["last"] = "2";
console.log(t.xs, t.ints, t.rows, t.words, t.tuple, t.rec, t.counts);
console.log(t.point.x, t.pointOr, t.fn(1), t.either, t.intOr, t.last);
t.xs.push(6);
console.log(r["xs"].length, t.xs);
for (const k of [
    "digitOr",
    "yes",
    "word",
    "levelOr",
    "pointOr"
]){
    r[k] = null;
}
r["digitOpt"] = undefined;
r["mixed"] = [
    "m"
];
r["intOr"] = 12;
r["last"] = "3";
console.log(t.digitOr, t.digitOpt, t.mixed, t.yes, t.word, t.levelOr, t.pointOr, t.intOr, t.last);
const box = new Box();
const held = box;
const rb = held;
rb["mode"] = "on";
rb["step"] = 2;
rb["level"] = 2;
console.log(box.mode, box.step, box.got);
rb["level"] = "max";
console.log(box.got);
