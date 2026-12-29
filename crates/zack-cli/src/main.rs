use clap::Parser;
use std::process::ExitCode;

/// Windows gives the first thread 1 MiB, and signing in needs more. Elsewhere it has 8.
fn main() -> ExitCode {
    if !cfg!(windows) {
        return work();
    }
    let large = std::thread::Builder::new().stack_size(8 * 1024 * 1024);
    let done = large.spawn(work).map(|work| work.join());
    done.ok().and_then(Result::ok).unwrap_or(ExitCode::FAILURE)
}
#[tokio::main]
async fn work() -> ExitCode {
    #[cfg(windows)]
    {
        let help = || drop(<zack_cli::Cli as clap::CommandFactory>::command().print_help());
        match zack_cli::os::double_click(help) {
            Ok(false) => {}
            Ok(true) => return ExitCode::SUCCESS,
            Err(_) => return ExitCode::FAILURE,
        }
    }
    match zack_cli::run(zack_cli::Cli::parse()).await {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(error.exit_code())
        }
    }
}
