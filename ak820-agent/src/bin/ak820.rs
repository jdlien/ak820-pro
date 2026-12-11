//! `ak820` -- the command-line half. The body is per platform:
//! `platform::windows::cli` and `platform::macos`.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "studio") {
        return ak820_agent::studio::cli(&args[1..]);
    }
    ak820_agent::platform::cli_main()
}
