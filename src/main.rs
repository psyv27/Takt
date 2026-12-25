#![cfg_attr(not(test), windows_subsystem = "windows")]
#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Build Takt for Windows x64.");

mod audio;
mod voice_protocol;
mod group_voice;
mod account_json;
mod account_ui;
mod accounts;
mod crypto;
mod network;

// Verified as a standalone prototype; not enabled in the v0.2 runtime.
#[cfg(test)]
#[allow(dead_code)]
mod screen;
mod ui;
mod win;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn main() {
    ui::run()
}
