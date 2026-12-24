// An array of a union is written as text where the program makes no value of the class the union
// names (#5939): the text of an element is its `toString()`.
const dates = ["b", "a"];
console.log(dates.join("-"));
const urls = [[1], [2, 3]];
console.log(urls.join("|"));
