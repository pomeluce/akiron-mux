#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main()
{
    if let Err(error) = akmux_core::gui::app::run() {
        eprintln!("AkironMux failed to start: {error}");
        std::process::exit(1);
    }
}
