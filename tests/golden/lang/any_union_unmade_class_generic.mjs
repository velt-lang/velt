// Generic code that holds a value of a type parameter as `any` may hold any union the program
// has, whose members no code makes (#5741).

function held(x) {
  return x;
}
const none = [];
console.log(held(none).length);
const one = { f: [1, 2] };
console.log(held(one).f.length, held(one).f[1]);
