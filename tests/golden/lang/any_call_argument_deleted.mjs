// Node twin of any_call_argument_deleted.velt: prints its .out.

const g = {
    id: 1,
    x: 2
};
const f = (p)=>{
    p.id++;
};
f(g);
delete g.x;
f(g);
console.log(g);
