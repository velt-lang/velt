export var Level = /*#__PURE__*/ function(Level) {
    Level[Level["Low"] = 1] = "Low";
    Level[Level["High"] = 10] = "High";
    return Level;
}({});
export var Tone = /*#__PURE__*/ function(Tone) {
    Tone["Soft"] = "soft";
    Tone["Loud"] = "loud";
    return Tone;
}({});
export function levels() {
    return Object.keys(Level).length;
}
var Inner = /*#__PURE__*/ function(Inner) {
    Inner[Inner["Lo"] = 1] = "Lo";
    Inner[Inner["Hi"] = 5] = "Hi";
    return Inner;
}(Inner || {});
export { Inner as Renamed };
