// Node twin of ctor_unset_tuple_boxed.velt.
class Sq {
    s = 1;
}
class Pair {
    f;
    constructor(other){
        probe(this, other);
        this.f = [
            new Sq(),
            2
        ];
        probe(this, this);
    }
}
function probe(x, y) {
    console.log(x.f === x.f, y === null ? "alone" : x.f === y.f, x.f !== x.f);
}
const a = new Pair(null);
new Pair(a);
const f = a.f;
f[1] = 8;
console.log(a.f[1], a.f[1]);
