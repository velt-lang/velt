import { Level as L, Tone, levels } from "./_enum_values/lib.mjs";
console.log(L[10], L[L.Low], Object.values(Tone), levels());
function show(Tone) {
    return Tone[0];
}
console.log(show([
    "shadowed"
]), L[7] ?? "none", L[7] === undefined);
for (const t of Object.values(Tone)){
    switch(t){
        case Tone.Soft:
            console.log("s");
            break;
        case Tone.Loud:
            console.log("l");
            break;
    }
}
const pick = (k)=>Tone[k];
console.log(pick("Loud"), pick("Soft") === Tone.Soft);
const byName = (k)=>L[k];
console.log(byName("High") === L.High);
function isTone(s) {
    return Object.values(Tone).includes(s);
}
console.log(isTone("loud"), isTone("x"));
console.log(Tone === Tone, JSON.stringify(Tone), JSON.stringify(L));
