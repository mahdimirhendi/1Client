// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Started through the `1client` link (Install Command Line Tool…): the terminal command.
    if oneclient_lib::cli::invoked() {
        std::process::exit(oneclient_lib::cli::client::main());
    }
    oneclient_lib::run()
}
