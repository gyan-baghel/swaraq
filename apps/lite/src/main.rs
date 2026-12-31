use std::process::ExitCode;

fn main() -> ExitCode {
    vanuku_dictate::cli::run(std::env::args().skip(1).collect())
}
