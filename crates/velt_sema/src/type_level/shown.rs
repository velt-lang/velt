//! A deferred form in a message: with what it is applied to in place of its type parameters.

/// `text`, in which parameter `i` stands as [`slot`]`(i)`, with `args` in their places. A name of `bound`
/// (a mapped type's key, `infer X`) that one of `args` names too gets another letter: `K[P]` for each `P`,
/// with a type parameter `P` for `K`, is `P[Q]`.
pub(super) fn fill(text: &str, bound: &[&str], args: &[String]) -> String {
    let mut text = text.to_string();
    let taken = |n: &str| args.iter().any(|a| words(a).any(|w| w == n));
    for name in bound.iter().filter(|n| taken(n)) {
        let free = |n: &String| !taken(n) && !words(&text).any(|w| w == n);
        let letters = ('K'..='Z').chain('A'..='J');
        if let Some(new) = letters.map(String::from).find(free) {
            text = renamed(&text, name, &new);
        }
    }
    for (i, a) in args.iter().enumerate() {
        text = text.replace(&slot(i), a);
    }
    text
}

/// What stands for parameter `i` until [`fill`]: no name a program writes.
pub(super) fn slot(i: usize) -> String {
    format!("\u{1}{i}\u{1}")
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| !in_word(c)).filter(|w| !w.is_empty())
}

/// `text` with the name `new` for each `name` in it that is no part of a string.
fn renamed(text: &str, name: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let n = match c {
            '"' => (rest[1..].find('"')).map_or(rest.len(), |i| i + 2),
            _ if in_word(c) => rest.find(|c| !in_word(c)).unwrap_or(rest.len()),
            _ => c.len_utf8(),
        };
        let (word, more) = rest.split_at(n);
        out.push_str(if word == name { new } else { word });
        rest = more;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{fill, slot};

    fn filled(text: &str, bound: &[&str], args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let text = text.replace("<0>", &slot(0)).replace("<1>", &slot(1));
        fill(&text, bound, &args)
    }

    #[test]
    fn a_bound_name_gives_way_to_an_argument() {
        let mapped = "{ [P in keyof <0>]: <0>[P] }";
        assert_eq!(filled(mapped, &["P"], &["T"]), "{ [P in keyof T]: T[P] }");
        assert_eq!(filled(mapped, &["P"], &["P"]), "{ [K in keyof P]: P[K] }");
        assert_eq!(
            filled(mapped, &["P"], &["P | K[]"]),
            "{ [L in keyof P | K[]]: P | K[][L] }"
        );
        assert_eq!(
            filled("<0> extends \"P\" ? <1> : infer P", &["P"], &["PP", "P"]),
            "PP extends \"P\" ? P : infer K"
        );
    }
}
