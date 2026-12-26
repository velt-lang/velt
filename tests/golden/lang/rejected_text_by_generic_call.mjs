// Node twin of rejected_text_by_generic_call.velt.
function call(f, x) {
    f(x);
}
function main() {
    const p = new Promise((_, no)=>{
        call(no, "g");
    });
    p.catch((e)=>{
        console.log(typeof e, e === "g");
        return 0;
    });
}
main();
