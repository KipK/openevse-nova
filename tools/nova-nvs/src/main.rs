//! `nova-nvs` command line; the logic is in the library (see `lib.rs`).
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match nova_nvs::cli::run(&args, &mut std::io::stdin().lock()) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("nova-nvs: {message}");
            ExitCode::from(2)
        }
    }
}
