// Node twin of inherited_generic_arrow_field.velt.
class Plain {
    text = (u)=>typeof u + " " + String(u);
}
class Sub extends Plain {
}
class Base {
    pair = (x, u)=>typeof x + " " + typeof u + " " + String(x) + String(u);
}
class Mid extends Base {
    three = (k, w, v)=>[
            typeof k,
            typeof w,
            typeof v
        ].join() + String(v);
}
class Low extends Mid {
    constructor(){
        super();
    }
}
class Lowest extends Low {
    queue = [];
}
const long = "a text that is long enough for the heap ";
const s = new Sub();
console.log(s.text(3), s.text(long + 1));
const m = new Mid();
console.log(m.pair(4, long + 2), m.three("k", true, 5));
const l = new Low();
console.log(l.pair(long + 3, 6), l.pair("a", false), l.three(7, "w", long + 4));
const q = new Lowest();
console.log(q.pair(long + 5, 8), q.three(9, 10, long + 6), q.queue.length);
