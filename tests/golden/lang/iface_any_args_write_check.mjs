const c = {
    props: {
        n: 1
    },
    name () {
        return "c";
    }
};
const a = c;
a.props = {
    n: 4
};
console.log(c.props.n);
a.props = {
    n: 5,
    extra: true
};
console.log(c.props.n);
