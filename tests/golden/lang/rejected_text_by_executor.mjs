// Node twin of rejected_text_by_executor.velt.
function main() {
    const p = new Promise((_, no)=>{
        no("x");
    });
    p.catch((e)=>{
        console.log(typeof e, e === "x");
        return 0;
    });
}
main();
