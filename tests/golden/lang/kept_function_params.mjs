// The program of kept_function_params.velt, without its types.
const kept = [];
const inner = (h)=>{
    kept.push(h);
    return ()=>kept[kept.length - 1] === h;
};
const outer = (h)=>inner(h);
console.log(outer((s)=>console.log(s))());
const wide = (h)=>inner(h);
console.log(wide((s)=>{})());
class R {
    all = new Set();
    add(h) {
        this.all.add(h);
        return this.all.has(h);
    }
}
const r = new R();
console.log(r.add((s)=>{}));
const opt = (h)=>{
    if (!h) {
        return false;
    }
    kept.push(h);
    return kept[kept.length - 1] === h;
};
console.log(opt((s)=>{}), opt());
const second = (n, h)=>{
    kept.push(h);
    return kept.indexOf(h) === kept.length - 1;
};
console.log(second(1, (s)=>{}));
const many = (...hs)=>{
    kept.push(...hs);
    return kept[kept.length - 1] === hs[hs.length - 1];
};
console.log(many((s)=>{}, (s)=>{}));
const obj = ({ h })=>{
    kept.push(h);
    return kept[kept.length - 1] === h;
};
console.log(obj({
    h: (s)=>{}
}));
const later = (h)=>{
    const g = ()=>{
        kept.push(h);
        return kept[kept.length - 1] === h;
    };
    return g();
};
console.log(later((s)=>{}));
const tbl = {
    a: (h)=>{
        kept.push(h);
        return kept[kept.length - 1] === h;
    }
};
console.log(tbl["a"]((s)=>{}));
async function as(reg) {
    return await reg((s)=>{});
}
console.log(await as(async (h)=>{
    kept.push(h);
    await null;
    return kept[kept.length - 1] === h;
}));
class Box {
    items = [];
    put(t) {
        this.items.push(t);
        return this.items.includes(t);
    }
}
const bx = new Box();
console.log(bx.put((s)=>{}));
