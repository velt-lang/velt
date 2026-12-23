// The array of an index assignment is evaluated before its index, which may put another one in its
// place (#5549): the write lands in the array that was there, for every operator, element type and
// path, as a statement and as a value.

const olds = [];
class Rows {
    text = [];
    nums = [];
    small = [];
    mixed = [];
    floats = new Float64Array(2);
    grid = [];
    pairs = [];
    box = {
        list: []
    };
    objects = [];
    constructor(){
        this.fill(1);
    }
    fill(from) {
        this.text = [
            `first text ${from}`,
            `second text ${from}`
        ];
        this.nums = [
            from,
            from + 1
        ];
        this.small = [
            from,
            from + 1
        ];
        this.mixed = [
            from,
            from + 1
        ];
        this.floats = new Float64Array([
            from,
            from + 1
        ]);
        this.grid = [
            [
                from,
                from + 1
            ]
        ];
        this.pairs = [
            [
                from,
                "p"
            ]
        ];
        this.box = {
            list: [
                `boxed ${from}`
            ]
        };
        this.objects = [
            {
                n: from
            }
        ];
    }
    get at() {
        this.fill(7);
        return 0;
    }
    get word() {
        this.fill(20);
        return " and more";
    }
    get five() {
        this.fill(20);
        return 5;
    }
}
function each(what, get, run) {
    const r = new Rows();
    const old = get(r);
    const value = run(r);
    console.log(what, JSON.stringify(old), JSON.stringify(get(r)), value);
}
const none = 0;
each("text +=", (r)=>r.text, (r)=>{
    r.text[(r.at + 1) % 2] += r.word;
    return none;
});
each("text += v", (r)=>r.text, (r)=>r.text[r.at] += "!");
each("nums +=", (r)=>r.nums, (r)=>{
    r.nums[r.at] += r.five;
    return none;
});
each("nums |=", (r)=>r.nums, (r)=>{
    r.nums[r.at] |= r.five;
    return none;
});
each("nums >>>=", (r)=>r.nums, (r)=>r.nums[r.at] >>>= 1);
each("nums ++", (r)=>r.nums, (r)=>r.nums[r.at]++);
each("nums --", (r)=>r.nums, (r)=>--r.nums[r.at]);
each("small ^=", (r)=>r.small, (r)=>{
    r.small[r.at] ^= 3;
    return none;
});
each("small ++", (r)=>r.small, (r)=>r.small[r.at]++);
each("mixed -=", (r)=>r.mixed, (r)=>{
    r.mixed[r.at] -= r.five;
    return none;
});
each("mixed ++", (r)=>r.mixed, (r)=>{
    r.mixed[r.at]++;
    return none;
});
each("floats |=", (r)=>r.floats, (r)=>{
    r.floats[r.at] |= 6;
    return none;
});
each("grid |=", (r)=>r.grid, (r)=>{
    r.grid[r.at][1] |= 9;
    return none;
});
each("row |=", (r)=>r.grid, (r)=>{
    r.grid[0][r.at] |= 8;
    return none;
});
each("pairs +=", (r)=>r.pairs, (r)=>{
    r.pairs[r.at][1] += r.word;
    return none;
});
each("box +=", (r)=>r.box, (r)=>{
    r.box.list[r.at] += r.word;
    return none;
});
each("objects ++", (r)=>r.objects, (r)=>r.objects[r.at].n++);
let list = [
    "a",
    "b"
];
const before = list;
list[(list = [
    "c",
    "d"
]).length - 1] += "!";
console.log(before.join(), list.join());
