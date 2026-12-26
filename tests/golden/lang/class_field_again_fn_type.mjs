// Node twin of class_field_again_fn_type.velt: prints class_field_again_fn_type.out.
class Base {
    by = (x)=>x;
    list = [];
    late = Promise.resolve(1);
    opts = {
        on: (_x)=>{}
    };
    pair = [
        ()=>1,
        "a"
    ];
    use(x) {
        return this.by(x);
    }
}
class Later extends Base {
    by = (x)=>x + 1;
    list = [
        ()=>"later"
    ];
    late = Promise.resolve(2);
    opts = {
        on: (x)=>console.log("on", x)
    };
    pair = [
        ()=>2,
        "b"
    ];
}
class Last extends Later {
    by = (x)=>{
        if (x > 5) {
            throw new RangeError(`too big: ${x}`);
        }
        return x * 10;
    };
}
class Box {
    map = (x)=>x;
}
class NumBox extends Box {
    map = (x)=>x + 100;
}
class Same extends Box {
    map = (x)=>{
        console.log("same");
        return x;
    };
}
class Named {
    f;
    constructor(f){
        this.f = f;
    }
}
class Again extends Named {
    f;
    constructor(f){
        super(()=>"base"), this.f = f;
    }
}
try {
    console.log("t");
} catch  {}
for (const b of [
    new Base(),
    new Later(),
    new Last()
]){
    console.log(b.by(2), b.use(3), b.list.map((f)=>f()).join(), await b.late, b.pair[0](), b.pair[1]);
    b.opts.on(4);
}
const l = new Last();
try {
    console.log(l.by(9));
} catch (e) {
    console.log(e.name, e.message);
}
console.log(new NumBox().map(1), new Same().map("s"), new Again(()=>"own").f());
