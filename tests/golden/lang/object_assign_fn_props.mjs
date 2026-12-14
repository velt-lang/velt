// The Node twin of tests/golden/lang/object_assign_fn_props.velt (the same program without its
// types).
function compound(main, sub) {
  return Object.assign(main, sub);
}

const Parent = (p) => "parent " + p.n;
const Child = (p) => "child " + p.n;
const Title = (p) => "title " + p.n;

const Menu = compound(Parent, { Item: Child, Title });
console.log(Menu({ n: 1 }));
console.log(Menu.Item({ n: 2 }), Menu.Title({ n: 3 }));
const held = Parent;
console.log(typeof held.Item, "Title" in held, "Other" in held);

const Card = (p) => "card " + p.n;
const back = Object.assign(Card, { Body: Child, size: 2 });
console.log(back({ n: 4 }));
const cardAny = Card;
console.log(cardAny.size, cardAny.Body({ n: 5 }));

const none = { size: 7 };
const some = { label: "hi", size: 8 };
const Box = (p) => "box " + p.n;
Object.assign(Box, none);
const boxAny = Box;
console.log("label" in boxAny, boxAny.size);
Object.assign(Box, some);
console.log(boxAny.label, boxAny.size);

const parts = { Head: Title, Foot: Child };
const Page = (p) => "page " + p.n;
Object.assign(Page, parts);
const pageAny = Page;
console.log(pageAny.Head({ n: 6 }), pageAny.Foot({ n: 7 }));
