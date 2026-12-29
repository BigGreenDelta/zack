//! `zack-hands look|work [seconds]`: one session over stdin and stdout.

use std::time::Duration;
use zack_hands::{Level, Session, stdio};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level = args.first().and_then(|level| level.parse::<Level>().ok());
    let seconds = args.get(1).map(|seconds| seconds.parse::<u64>());
    let (Some(level), None | Some(Ok(_)), true) = (level, &seconds, args.len() < 3) else {
        eprintln!("usage: zack-hands look|work [seconds]");
        std::process::exit(2);
    };
    let time = seconds.and_then(Result::ok).map(Duration::from_secs);
    stdio(Session::new(level, time))
}
