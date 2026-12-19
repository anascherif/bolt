#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.len() == 2 && args[0] == "--edit" {
        std::process::exit(bolt_lib::app::run_edit(args[1].clone().into()));
    }
    bolt_lib::run();
}
