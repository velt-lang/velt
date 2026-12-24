let kept = 0;
function keep(n) {
    kept += n;
}
class Own {
    total = 0;
    run(n) {
        return n * 2;
    }
    keepAlive(n) {
        this.total += n;
    }
}
class Holder {
    seam;
    constructor(seam){
        this.seam = seam;
    }
}
function patch(seam) {
    seam.keepAlive ??= (n)=>{
        kept += 100 * n;
    };
    seam.run ||= (n)=>n - 1;
    return seam;
}
const literal = patch({
    run: (n)=>n + 1,
    keepAlive: keep
});
literal.keepAlive(2);
console.log(kept, literal.run(1));
const own = new Own();
patch(own).keepAlive(5);
console.log(kept, own.total, own.run(4));
const h = new Holder(own);
h.seam.keepAlive ??= keep;
h.seam.keepAlive(1);
console.log(kept, own.total);
