mod analyze;
mod cli;
mod cycles;
mod lang;
mod scanner;

fn main() -> std::process::ExitCode {
    cli::run()
}
