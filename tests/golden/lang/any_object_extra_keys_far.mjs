// The keys a type lacks are kept whatever the way to the method the `any` is converted in (#5360):
// one of 70 classes linked in a row, which the last field of `Root` reaches the long way, and
// a class whose type argument is large or grows with every call. Each has a type of its own.

const make = ()=>{
    const s = Object.create(null);
    s.d = 1;
    s.head = 2;
    return s;
};
const show = (a)=>`${a.head} ${Object.keys(a).join()}`;
class C0 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C1 {
    next = null;
}
class C2 {
    next = null;
}
class C3 {
    next = null;
}
class C4 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C5 {
    next = null;
}
class C6 {
    next = null;
}
class C7 {
    next = null;
}
class C8 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C9 {
    next = null;
}
class C10 {
    next = null;
}
class C11 {
    next = null;
}
class C12 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C13 {
    next = null;
}
class C14 {
    next = null;
}
class C15 {
    next = null;
}
class C16 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C17 {
    next = null;
}
class C18 {
    next = null;
}
class C19 {
    next = null;
}
class C20 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C21 {
    next = null;
}
class C22 {
    next = null;
}
class C23 {
    next = null;
}
class C24 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C25 {
    next = null;
}
class C26 {
    next = null;
}
class C27 {
    next = null;
}
class C28 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C29 {
    next = null;
}
class C30 {
    next = null;
}
class C31 {
    next = null;
}
class C32 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C33 {
    next = null;
}
class C34 {
    next = null;
}
class C35 {
    next = null;
}
class C36 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C37 {
    next = null;
}
class C38 {
    next = null;
}
class C39 {
    next = null;
}
class C40 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C41 {
    next = null;
}
class C42 {
    next = null;
}
class C43 {
    next = null;
}
class C44 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C45 {
    next = null;
}
class C46 {
    next = null;
}
class C47 {
    next = null;
}
class C48 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C49 {
    next = null;
}
class C50 {
    next = null;
}
class C51 {
    next = null;
}
class C52 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C53 {
    next = null;
}
class C54 {
    next = null;
}
class C55 {
    next = null;
}
class C56 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C57 {
    next = null;
}
class C58 {
    next = null;
}
class C59 {
    next = null;
}
class C60 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C61 {
    next = null;
}
class C62 {
    next = null;
}
class C63 {
    next = null;
}
class C64 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C65 {
    next = null;
}
class C66 {
    next = null;
}
class C67 {
    next = null;
}
class C68 {
    next = null;
    put(s) {
        return show(s);
    }
}
class C69 {
    put(s) {
        return show(s);
    }
}
class Root {
    c69 = new C69();
    c68 = new C68();
    c67 = new C67();
    c66 = new C66();
    c65 = new C65();
    c64 = new C64();
    c63 = new C63();
    c62 = new C62();
    c61 = new C61();
    c60 = new C60();
    c59 = new C59();
    c58 = new C58();
    c57 = new C57();
    c56 = new C56();
    c55 = new C55();
    c54 = new C54();
    c53 = new C53();
    c52 = new C52();
    c51 = new C51();
    c50 = new C50();
    c49 = new C49();
    c48 = new C48();
    c47 = new C47();
    c46 = new C46();
    c45 = new C45();
    c44 = new C44();
    c43 = new C43();
    c42 = new C42();
    c41 = new C41();
    c40 = new C40();
    c39 = new C39();
    c38 = new C38();
    c37 = new C37();
    c36 = new C36();
    c35 = new C35();
    c34 = new C34();
    c33 = new C33();
    c32 = new C32();
    c31 = new C31();
    c30 = new C30();
    c29 = new C29();
    c28 = new C28();
    c27 = new C27();
    c26 = new C26();
    c25 = new C25();
    c24 = new C24();
    c23 = new C23();
    c22 = new C22();
    c21 = new C21();
    c20 = new C20();
    c19 = new C19();
    c18 = new C18();
    c17 = new C17();
    c16 = new C16();
    c15 = new C15();
    c14 = new C14();
    c13 = new C13();
    c12 = new C12();
    c11 = new C11();
    c10 = new C10();
    c9 = new C9();
    c8 = new C8();
    c7 = new C7();
    c6 = new C6();
    c5 = new C5();
    c4 = new C4();
    c3 = new C3();
    c2 = new C2();
    c1 = new C1();
    c0 = new C0();
}
const root = new Root();
const lost = [];
if (root.c0.put(make()) !== "2 d,head") {
    lost.push(0);
}
if (root.c4.put(make()) !== "2 d,head") {
    lost.push(4);
}
if (root.c8.put(make()) !== "2 d,head") {
    lost.push(8);
}
if (root.c12.put(make()) !== "2 d,head") {
    lost.push(12);
}
if (root.c16.put(make()) !== "2 d,head") {
    lost.push(16);
}
if (root.c20.put(make()) !== "2 d,head") {
    lost.push(20);
}
if (root.c24.put(make()) !== "2 d,head") {
    lost.push(24);
}
if (root.c28.put(make()) !== "2 d,head") {
    lost.push(28);
}
if (root.c32.put(make()) !== "2 d,head") {
    lost.push(32);
}
if (root.c36.put(make()) !== "2 d,head") {
    lost.push(36);
}
if (root.c40.put(make()) !== "2 d,head") {
    lost.push(40);
}
if (root.c44.put(make()) !== "2 d,head") {
    lost.push(44);
}
if (root.c48.put(make()) !== "2 d,head") {
    lost.push(48);
}
if (root.c52.put(make()) !== "2 d,head") {
    lost.push(52);
}
if (root.c56.put(make()) !== "2 d,head") {
    lost.push(56);
}
if (root.c60.put(make()) !== "2 d,head") {
    lost.push(60);
}
if (root.c64.put(make()) !== "2 d,head") {
    lost.push(64);
}
if (root.c68.put(make()) !== "2 d,head") {
    lost.push(68);
}
if (root.c69.put(make()) !== "2 d,head") {
    lost.push(69);
}
console.log(lost.length, root.c32.put(make()));
class Large {
    value = null;
    put(s) {
        return show(s);
    }
}
const large = new Large();
console.log(large.put(make()));
class Growing {
    value = null;
    grow() {
        return new Growing();
    }
    put(s) {
        return show(s);
    }
}
const growing = new Growing();
console.log(growing.put(make()), "|", growing.grow().grow().put(make()));
