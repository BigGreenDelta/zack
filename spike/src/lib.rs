use std::{io::Write, path::PathBuf, time::Instant};
pub fn status(key: &str) -> u64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = text.lines().find(|l| l.starts_with(key)).unwrap();
    line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
}
pub fn note(what: &str, start: Instant) {
    println!("{what}: {:.0} ms, rss {} MB, anonymous {} MB, peak {} MB", start.elapsed().as_secs_f64() * 1e3,
        status("VmRSS"), status("RssAnon"), status("VmHWM"));
}
pub fn dir() -> PathBuf { std::env::var_os("MODEL_DIR").expect("MODEL_DIR").into() }
pub fn threads() -> usize { std::env::var("THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(2) }
pub fn tokenizer() -> tokenizers::Tokenizer {
    let mut t = tokenizers::Tokenizer::from_file(dir().join("tokenizer.json")).unwrap();
    t.with_truncation(None).unwrap();
    t
}
pub fn ids(t: &tokenizers::Tokenizer, text: &str) -> Vec<u32> { t.encode(text, true).unwrap().get_ids().to_vec() }
/// Mean over the tokens, unit length. One text at a time needs no padding.
pub fn pool(hidden: &[f32]) -> Vec<f32> {
    let mut v = vec![0f32; 384];
    for row in hidden.chunks_exact(384) { for (a, b) in v.iter_mut().zip(row) { *a += b; } }
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter_mut().for_each(|x| *x /= n);
    v
}
pub fn bench(name: &str, mut run: impl FnMut(&[u32]) -> Vec<f32>, t: &tokenizers::Tokenizer) {
    let short = ["Wie viel Vorlauf braucht der Urlaubsantrag in Bremen?", "How often do employees get a new computer?",
        "Wann muss ich Bescheid sagen, wenn ich die Firma verlasse?", "When do backups start in Mainz?"];
    let start = Instant::now();
    run(&ids(t, short[0]));
    note("first query", start);
    let mut times: Vec<f64> = (0..200).map(|i| { let s = Instant::now(); run(&ids(t, short[i % 4])); s.elapsed().as_secs_f64() * 1e3 }).collect();
    times.sort_by(f64::total_cmp);
    println!("query: median {:.2} ms, p95 {:.2} ms", times[100], times[190]);
    let long: String = short.join(" ").repeat(3);
    let passage = ids(t, &long);
    let start = Instant::now();
    for _ in 0..100 { run(&passage); }
    println!("passage of {} tokens: {:.2} ms", passage.len(), start.elapsed().as_secs_f64() * 10.0);
    note("after 300 runs", start);
    let mut out = std::fs::File::create(format!("{name}.vectors")).unwrap();
    for text in short { for x in run(&ids(t, text)) { out.write_all(&x.to_le_bytes()).unwrap(); } }
}
