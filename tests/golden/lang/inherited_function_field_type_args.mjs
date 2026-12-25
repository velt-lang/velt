// Node twin of inherited_function_field_type_args.velt.
class Base {
    same = (x)=>x;
    show = (x)=>typeof x + " " + String(x);
    ops = {
        eq: (a, b)=>a === b
    };
    steps = [
        (x)=>x,
        (x)=>{
            const inner = (y)=>y;
            return inner(x);
        }
    ];
    later = async (x)=>x;
    twice = function*(x) {
        yield x;
        yield x;
    };
}
class Fixed extends Base {
}
class Swapped extends Base {
    own = (a, b)=>typeof a + " " + typeof b;
}
class Lower extends Swapped {
    constructor(){
        super();
    }
}
class Lowest extends Lower {
    queue = [];
    add = (q)=>count(double(q));
}
function double(x) {
    return [
        x,
        x
    ];
}
function count(xs) {
    return xs.length;
}
class NamedError extends Error {
    name = ((s)=>s + "Error")("Named");
    format = (x)=>"<" + String(x) + ">";
}
class TextError extends NamedError {
}
class PairError extends NamedError {
}
const text = "a text that is long enough for the heap ";
async function main() {
    const f = new Fixed();
    console.log(f.same(text + 1), f.show(text + 2));
    console.log(f.ops.eq(text + 3, text + 3), f.ops.eq("a", "b"));
    console.log(f.steps.map((s)=>s(text + 4)).join("|"));
    console.log(await f.later(text + 5));
    for (const x of f.twice(text + 6)){
        console.log(x);
    }
    const s = new Swapped();
    console.log(s.show(text + 7), s.own(1, "b"), s.steps[1](text + 8));
    const n = new Swapped();
    console.log(n.show(9), n.own("a", 1), n.same(10), n.ops.eq(1, 1));
    const l = new Lower();
    console.log(l.show(text + 11), l.own(1, "b"));
    const q = new Lowest();
    console.log(q.show(text + 12), q.own(1, "b"), q.add(true), q.queue.length);
    const kept = q.same;
    q.same = l.same;
    console.log(q.same(text + 13), kept(text + 14));
    const as = q;
    console.log(as.show(text + 15));
    try {
        throw new TextError("one");
    } catch (e) {
        if (e instanceof TextError) {
            console.log(e.name, e.message, e.format(text + 16));
        }
    }
    try {
        throw new PairError("two");
    } catch (e) {
        if (e instanceof PairError) {
            console.log(e.name, e.message);
        }
    }
}
main();
