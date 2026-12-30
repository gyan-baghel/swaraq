use std::process::ExitCode;

fn main() -> ExitCode {
    swaraq_lite::cli::run(std::env::args().skip(1).collect())
}
