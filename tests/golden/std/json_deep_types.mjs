const o = {
    a: {
        a: {
            a: {
                a: {
                    a: {
                        a: {
                            a: {
                                a: {
                                    a: {
                                        a: {
                                            a: {
                                                a: {
                                                    a: {
                                                        a: {
                                                            a: {
                                                                a: {
                                                                    a: {
                                                                        a: {
                                                                            a: {
                                                                                a: {
                                                                                    a: {
                                                                                        a: {
                                                                                            a: {
                                                                                                a: {
                                                                                                    a: {
                                                                                                        a: {
                                                                                                            a: {
                                                                                                                a: {
                                                                                                                    a: {
                                                                                                                        a: {
                                                                                                                            a: {
                                                                                                                                a: {
                                                                                                                                    a: {
                                                                                                                                        a: {
                                                                                                                                            a: {
                                                                                                                                                a: {
                                                                                                                                                    a: {
                                                                                                                                                        a: {
                                                                                                                                                            a: {
                                                                                                                                                                a: 1
                                                                                                                                                            }
                                                                                                                                                        }
                                                                                                                                                    }
                                                                                                                                                }
                                                                                                                                            }
                                                                                                                                        }
                                                                                                                                    }
                                                                                                                                }
                                                                                                                            }
                                                                                                                        }
                                                                                                                    }
                                                                                                                }
                                                                                                            }
                                                                                                        }
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
};
console.log(JSON.stringify(o));
console.log(JSON.stringify([
    o,
    o
]).length);
let text = '{"v":7}';
for(let i = 1; i <= 40; i++){
    text = `{"l":${text},"k":${i}}`;
}
const parsed = JSON.parse(text);
console.log(JSON.stringify(parsed) === text, parsed.k, parsed.l.k);
const short = {
    l: null,
    k: 1
};
console.log(JSON.stringify({
    short
}), JSON.stringify([
    short
], null, 1));
function size(v) {
    return JSON.stringify({
        v
    }).length;
}
const dynamic = parsed;
console.log(size(parsed), size([
    o
]), JSON.stringify(dynamic).length);
const copy = structuredClone(parsed);
copy.l.k = 0;
console.log(copy.l.k, parsed.l.k);
const rows = [
    [
        [
            [
                [
                    [
                        [
                            [
                                [
                                    [
                                        [
                                            [
                                                [
                                                    [
                                                        [
                                                            [
                                                                [
                                                                    [
                                                                        [
                                                                            [
                                                                                [
                                                                                    [
                                                                                        [
                                                                                            [
                                                                                                [
                                                                                                    [
                                                                                                        [
                                                                                                            [
                                                                                                                [
                                                                                                                    [
                                                                                                                        [
                                                                                                                            [
                                                                                                                                [
                                                                                                                                    [
                                                                                                                                        [
                                                                                                                                            [
                                                                                                                                                [
                                                                                                                                                    [
                                                                                                                                                        [
                                                                                                                                                            [
                                                                                                                                                                1
                                                                                                                                                            ]
                                                                                                                                                        ]
                                                                                                                                                    ]
                                                                                                                                                ]
                                                                                                                                            ]
                                                                                                                                        ]
                                                                                                                                    ]
                                                                                                                                ]
                                                                                                                            ]
                                                                                                                        ]
                                                                                                                    ]
                                                                                                                ]
                                                                                                            ]
                                                                                                        ]
                                                                                                    ]
                                                                                                ]
                                                                                            ]
                                                                                        ]
                                                                                    ]
                                                                                ]
                                                                            ]
                                                                        ]
                                                                    ]
                                                                ]
                                                            ]
                                                        ]
                                                    ]
                                                ]
                                            ]
                                        ]
                                    ]
                                ]
                            ]
                        ]
                    ]
                ]
            ]
        ]
    ]
];
console.log(JSON.stringify(rows));
class C0 {
    v = 7;
}
class C1 {
    l = new C0();
}
class C2 {
    l = new C1();
}
class C3 {
    l = new C2();
}
class C4 {
    l = new C3();
}
class C5 {
    l = new C4();
}
class C6 {
    l = new C5();
}
class C7 {
    l = new C6();
}
class C8 {
    l = new C7();
}
class C9 {
    l = new C8();
}
class C10 {
    l = new C9();
}
class C11 {
    l = new C10();
}
class C12 {
    l = new C11();
}
class C13 {
    l = new C12();
}
class C14 {
    l = new C13();
}
class C15 {
    l = new C14();
}
class C16 {
    l = new C15();
}
class C17 {
    l = new C16();
}
class C18 {
    l = new C17();
}
class C19 {
    l = new C18();
}
class C20 {
    l = new C19();
}
class C21 {
    l = new C20();
}
class C22 {
    l = new C21();
}
class C23 {
    l = new C22();
}
class C24 {
    l = new C23();
}
class C25 {
    l = new C24();
}
class C26 {
    l = new C25();
}
class C27 {
    l = new C26();
}
class C28 {
    l = new C27();
}
class C29 {
    l = new C28();
}
class C30 {
    l = new C29();
}
class C31 {
    l = new C30();
}
class C32 {
    l = new C31();
}
class C33 {
    l = new C32();
}
class C34 {
    l = new C33();
}
class C35 {
    l = new C34();
}
class C36 {
    l = new C35();
}
class C37 {
    l = new C36();
}
class C38 {
    l = new C37();
}
class C39 {
    l = new C38();
}
class C40 {
    l = new C39();
}
console.log(JSON.stringify(new C40()));
