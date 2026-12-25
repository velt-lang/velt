function chain(length, copied) {
    let head = {
        n: 0
    };
    for(let i = 1; i <= length; i++){
        const src = {
            next: head,
            n: i
        };
        const link = src;
        head = copied ? {
            ...link,
            n: i
        } : link;
    }
    return head;
}
function depth(head) {
    let at = head;
    let n = 0;
    while(at.next !== undefined){
        at = at.next;
        n++;
    }
    return n;
}
for (const copied of [
    false,
    true
]){
    console.log(depth(chain(100000, copied)));
}
