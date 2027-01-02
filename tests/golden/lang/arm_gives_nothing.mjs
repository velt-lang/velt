"use strict";
function here() { return "a"; }
function show(c) { console.log(c); }
function matchUndef(ready) { return ready.arm(); }
function matchNull(ready) { return ready.arm(); }
function matchBare(arm) { return arm(); }
function matchBothn(ready) { return ready.arm(); }
function matchBlock(ready) { return ready.arm(); }
function matchTwo(a) { return a.x(); }
function matchTwo2(a) { return a.x(); }
class MMethod {
    match(a) { return a.x(); }
    static s(x) { return x(); }
}
function matchNested(ready) { return ready.arm(); }
function matchIface(ready) { return ready.arm(); }
function matchRet(ready) { return ready.arm(); }
function fRet() { return matchRet({ arm: () => here() }); }
function matchParam(t, a) { return a.x(t); }
function matchMethod2(ready) { return ready.arm(); }
async function matchPromiseu(a) { return a.x(); }
async function psPromiseu(p) { show(await p); }
async function matchAsync(a) { return await a.x(); }
async function psAsync(p) { show(await p); }
async function main() {
    console.log("undef");
    {
        show(matchUndef({ arm: () => here() }));
    }
    console.log("null");
    {
        show(matchNull({ arm: () => here() }));
    }
    console.log("bare");
    {
        show(matchBare(() => here()));
    }
    console.log("bothn");
    {
        show(matchBothn({ arm: () => here() }));
    }
    console.log("block");
    {
        let n = 1;
        show(matchBlock({ arm: () => { if (n > 1) {
                return here();
            } return ["x", here()]; } }));
        show(matchBlock({ arm: () => { if (n === 1) {
                return here();
            } return "z"; } }));
    }
    console.log("two");
    {
        show(matchTwo({ x: () => here(), y: () => ["q"] }));
        show(matchTwo({ x: () => "s", y: () => "t" }));
        show(matchTwo({ x: () => here(), y: () => "t" }));
    }
    console.log("two2");
    {
        show(matchTwo2({ x: () => here(), y: () => ["q"] }));
        show(matchTwo2({ x: () => "s", y: () => here() }));
    }
    console.log("method");
    {
        const m = new MMethod();
        show(m.match({ x: () => here() }));
        show(MMethod.s(() => here()));
    }
    console.log("nested");
    {
        show(matchNested({ arm: () => matchNested({ arm: () => here() }) }));
    }
    console.log("iface");
    {
        const p = { n: 1, children: matchIface({ arm: () => here() }) };
        show(p.children);
    }
    console.log("ret");
    {
        show(fRet());
        const g = matchRet({ arm: here });
        show(g);
    }
    console.log("param");
    {
        show(matchParam(here(), { x: (t) => t }));
        show(matchParam([1, 2], { x: (t) => String(t.length) }));
    }
    console.log("method2");
    {
        show(matchMethod2({ arm() { return here(); } }));
        show(matchMethod2({ arm() { return here(); }, other: () => here() }));
    }
    console.log("promiseu");
    {
        await psPromiseu(matchPromiseu({ x: () => here() }));
        show(await matchPromiseu({ x: () => here() }));
    }
    console.log("async");
    {
        await psAsync(matchAsync({ x: async () => here() }));
        show(await matchAsync({ x: async () => here() }));
    }
}
await main();
