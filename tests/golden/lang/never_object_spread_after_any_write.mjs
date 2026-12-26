const COUNT = {
    run (arms) {
        arms.hits = 3;
        const copy = {
            ...arms
        };
        return String(copy.hits) + (copy.idle ? copy.idle() : "");
    }
};
const text = COUNT;
const arms = {
    idle: ()=>" idle",
    ready: (v)=>v.toUpperCase()
};
console.log(text.run(arms), arms.hits);
