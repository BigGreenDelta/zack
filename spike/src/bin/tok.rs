use spike::*;
fn main() {
    let s = std::time::Instant::now();
    let t = tokenizer();
    note("tokenizer", s);
    println!("{:?}", ids(&t, "Wie viel Vorlauf braucht der Urlaubsantrag in Bremen?"));
}
