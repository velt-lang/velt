import { Tone as Again, Twice } from "./_enum_values/again.mjs";
import * as lib from "./_enum_values/lib.mjs";
import { Level as L, Renamed, Tone, levels } from "./_enum_values/lib.mjs";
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
console.log(Object.values(lib.Tone), lib.Level[10], lib.Level[9], lib.Level[lib.Level.Low]);
console.log(Object.values(Renamed), Renamed[5], Object.keys(Twice), Twice[1], Object.keys(Again));
