use super::is_text;

#[test]
fn a_text_is_told_from_a_declared_name() {
    for text in [
        "<T>(T) => T",
        "{ on: () => void }",
        "A & B",
        "Pick<Shape, \"area\">",
        "Partial<Shape>",
        "Pick<Shape, \"a::b\">",
        "{ \"a::b\": Shape }",
    ] {
        assert!(is_text(text), "{text}");
    }
    for name in [
        "Shape",
        "std/net/tcp_stream::TcpStream",
        "shapes/circle::Round",
        "Outer.Inner",
        "$a_b",
        "my shapes (old) & new/items::Item",
    ] {
        assert!(!is_text(name), "{name}");
    }
}
