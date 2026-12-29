// Node twin of rejected_text_through_any.velt.
function main() {
    const o = {
        on: (f)=>f("cb")
    };
    const p = new Promise((_, no)=>{
        o.on(no);
    });
    p.catch((e)=>{
        console.log(typeof e, e === "cb");
        return 0;
    });
}
main();
