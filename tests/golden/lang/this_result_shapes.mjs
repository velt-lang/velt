class Box {
    n = 0;
    label() {
        return "box " + this.n;
    }
    viaLet() {
        let r = this;
        r.n++;
        return r;
    }
    viaLetReset(k) {
        let r = this;
        for (let i = 0; i < k; i++) {
            r.n += 10;
            r = this;
        }
        return r;
    }
    viaCond() {
        const r = this.n > 5 ? this : this;
        return r;
    }
    viaSatisfies() {
        this.n += 100;
        return this;
    }
    viaArrow() {
        const r = this;
        const f = () => r;
        return f();
    }
    viaArrowBlock() {
        const f = () => {
            const r = this;
            r.n += 1000;
            return r;
        };
        return f();
    }
    viaArrowChain() {
        const f = () => this;
        const g = () => (this.n > 0 ? f() : this);
        const r = g();
        return r;
    }
    viaObject() {
        const { r, k } = { k: 2, r: this };
        r.n += k;
        return r;
    }
    viaArray() {
        const xs = [this, this];
        const [r, s] = xs;
        s.n += 3;
        return r;
    }
}
class Big extends Box {
    shout() {
        return this.label().toUpperCase();
    }
}
function main() {
    const b = new Big();
    console.log(b.viaLet().viaLetReset(2).viaCond().shout());
    console.log(b.viaSatisfies().viaArrow().viaArrowBlock().shout());
    console.log(b.viaArrowChain().viaObject().viaArray().shout());
    const kept = b.viaArray();
    console.log(kept === b, kept.viaLet() === b, b.n);
    const plain = new Box();
    console.log(plain.viaObject().viaArray().label());
}
main();
