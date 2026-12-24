#![cfg_attr(not(test), windows_subsystem = "windows")]
#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Build Takt for Windows x64.");

mod audio;
mod crypto;
mod network;
mod ui;
mod win;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn main() {
    ui::run()
}
