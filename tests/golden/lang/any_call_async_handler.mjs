let refuse = false;
function guard(k) {
    if (refuse) {
        throw new RangeError("refused " + k);
    }
}
const hook = guard;
let count = 0;
let last = "";
function note(k) {
    hook(k);
}
async function late(x) {
    if (x > 3) {
        throw new Error("nobody");
    }
    return "x" + x;
}
function component(setup) {
    return setup();
}
const App = component(()=>{
    const button = (label, does)=>({
            label,
            press: (_)=>does()
        });
    return ()=>[
            button("count", ()=>{
                note("count");
                count += 1;
            }),
            button("later", async ()=>{
                note("later");
                last = await late(count);
            })
        ];
});
const all = App();
async function press() {
    for (const p of all){
        try {
            await p.press(1);
        } catch (e) {
            console.log(p.label, "caught", e.message);
        }
    }
    console.log(count, last);
}
await press();
count = 5;
await press();
refuse = true;
await press();
