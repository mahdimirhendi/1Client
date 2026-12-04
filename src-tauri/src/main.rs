// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Started by the app to ask about one command-line query: the Touch ID prompt, and its answer.
    if let Some(answer) = oneclient_lib::cli::approve::prompt() {
        std::process::exit(answer);
    }
    // Started through the `1client` link (Install Command Line Tool…): the terminal command.
    if oneclient_lib::cli::invoked() {
        std::process::exit(oneclient_lib::cli::client::main());
    }
    oneclient_lib::run()
}
