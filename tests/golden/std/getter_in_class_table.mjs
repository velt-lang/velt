// A class whose table holds a getter that the program neither reads nor names (`DOMException`'s
// `name`, which overrides `Error`'s): it is compiled with the table.
const e = new DOMException("m", "AbortError");
console.log(e.message);
