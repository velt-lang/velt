//! A tool: the program `VELT_WARM_A`, reloaded as each of the files `VELT_WARM_B` (`:` between).

use super::Differential;

#[test]
#[ignore = "a tool: needs VELT_WARM_A and VELT_WARM_B"]
fn one_program_as_another() {
    let read = |p: &str| std::fs::read_to_string(p).expect("a file");
    let a = read(&std::env::var("VELT_WARM_A").expect("VELT_WARM_A"));
    let mut d = Differential::start(&[("main.velt", &a)]).expect("the program builds");
    for b in std::env::var("VELT_WARM_B")
        .expect("VELT_WARM_B")
        .split(':')
    {
        let out = d.reload(&[("main.velt", &read(b))]);
        eprintln!("{b}: {out:?}, alone {:?}, whole {:?}", d.alone, d.whole);
    }
}
