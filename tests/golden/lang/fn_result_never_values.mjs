function fail(why) {
    throw new Error(why);
}
function run(f) {
    try {
        f();
    } catch (e) {
        return e.message;
    }
}
function pick(c) {
    return c ? fail : (why)=>{
        throw new Error("other " + why);
    };
}
function main() {
    const throws = ()=>{
        throw new Error("arrow");
    };
    const calls = ()=>fail("called");
    const loops = ()=>{
        let n = 0;
        while(true){
            n++;
            if (n > 3) throw new Error("loop " + n);
        }
    };
    const fewer = ()=>fail("fewer");
    const s = {
        stop: ()=>fail("field")
    };
    console.log(run(throws), run(calls), run(loops), run(s.stop));
    console.log(run(()=>fewer("x")), run(()=>pick(true)("a")), run(()=>pick(false)("b")));
}
main();
