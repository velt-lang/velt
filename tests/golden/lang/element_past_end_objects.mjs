class Square {
  side;
  constructor(side) {
    this.side = side;
  }
  area() {
    return this.side * this.side;
  }
}
const none = null;
console.log(none === null);
const points = [
  {
    x: 1,
  },
  {
    x: 2,
    label: "two",
  },
];
const shapes = [new Square(2)];
const squares = [new Square(3), new Square(4)];
const pairs = [
  {
    a: 1,
    b: 2,
  },
  null,
];
const trees = [
  {
    n: 1,
    kids: [
      {
        n: 2,
        kids: [],
      },
    ],
  },
];
const origin = {
  x: 0,
  label: "origin",
};
const far = 7;
let before = 0;
before--;
console.log(
  points[7] ?? origin,
  points[far] ?? origin,
  points[before] ?? origin,
  points[1] ?? origin,
);
console.log(points[7] === undefined, points[far] == null, points[before] === undefined);
console.log(points[7] === null, points[1] === undefined, points[1] == null, points[0] != null);
console.log(
  (points[far] ?? origin).label,
  (points[0] ?? origin).label,
  (points[1] ?? origin).label,
);
console.log((shapes[far] ?? new Square(5)).area(), (shapes[0] ?? new Square(5)).area());
console.log(shapes[1] === undefined, shapes[before] == null, shapes[0] !== undefined);
console.log(
  (squares[far] ?? squares[0]).side,
  (squares[before] ?? squares[1]).side,
  squares[2] == null,
);
console.log(pairs[1] ?? "none", pairs[2] ?? "none", pairs[0] ?? "none");
console.log(pairs[1] === null, pairs[2] === null, pairs[1] === undefined, pairs[2] === undefined);
console.log(pairs[1] == null, pairs[2] == null, pairs[1] !== null, pairs[2] !== null);
const grid = [
  [
    {
      x: 5,
    },
  ],
  [],
];
let calls = 0;
const at = (n) => {
  calls++;
  return n;
};
const rows = () => {
  calls++;
  return grid;
};
console.log(grid[0][far] ?? origin, grid[0][0] ?? origin, grid[1][0] === undefined);
console.log(
  rows()[0][at(3)] ?? origin,
  rows()[0][at(0)] ?? origin,
  rows()[1][at(1)] == null,
  calls,
);
console.log(trees[0].kids[0] ?? trees[0], trees[0].kids[1] === undefined, trees[far] ?? "no tree");
let i = 0;
while (points[i] !== undefined) i++;
console.log(i);
for (let k = 0; squares[k] != null; k++) console.log(k, squares[k].side);
let sum = 0;
for (let k = -1; k < 4; k++) sum += (squares[k] ?? new Square(100)).side;
console.log(sum);
const first = points[0] ?? origin;
first.x = 9;
console.log(points[0].x, first === points[0], origin.x);
const empty = [];
console.log((empty[0] ?? squares[0]) === squares[0], empty[0] === undefined, empty.length);
