// `toUpperCase` and `toLowerCase` of text that is not ASCII: the same program as
// bench/stdport/string_case_wide.velt, on `str::to_uppercase` and `to_lowercase` with JS's
// positions (../js_str.rs).
use std::hint::black_box;

#[path = "../js_str.rs"]
mod js;
use js::mix;

const LINES: [&str; 8] = [
    "Οδυσσέας, ΟΔΥΣΣΕΥΣ και η Πηνελόπη",
    "Москва, САНКТ-ПЕТЕРБУРГ, Новосибирск",
    "Ångström à la carte, NAÏVE FAÇADE",
    "Straße, Fußball, GROẞE Maße",
    "東京都,大阪府,京都府,北海道",
    "Zürich → GENÈVE → Lausanne, ŁÓDŹ",
    "ΣΊΣΥΦΟΣ' ΚΑΙ ΣΟΦΟΣ. Ὀδυσσεύς",
    "ǅemal ǈubljana ǋ ﬁne ﬂow İstanbul",
];

fn main() {
    let lines = black_box(LINES);
    let long: Vec<String> = lines.iter().map(|s| format!("{s} ").repeat(40)).collect();
    let mut sum: i64 = 0;
    for i in 0..200000usize {
        let s = lines[i % 8];
        let u = s.to_uppercase();
        let l = s.to_lowercase();
        sum = mix(sum, js::len(&u) as i64);
        sum = mix(sum, js::char_code_at(&u, (i % 12) as i64));
        sum = mix(sum, js::len(&l) as i64);
        sum = mix(sum, js::char_code_at(&l, (i % 12) as i64));
        if i % 16 == 0 {
            let t = &long[(i >> 4) % 8];
            let lu = t.to_uppercase();
            let ll = t.to_lowercase();
            sum = mix(sum, js::len(&lu) as i64);
            sum = mix(sum, js::char_code_at(&lu, (i % 500) as i64));
            sum = mix(sum, js::len(&ll) as i64);
            sum = mix(sum, js::char_code_at(&ll, (i % 500) as i64));
        }
    }
    println!("{sum}");
}
