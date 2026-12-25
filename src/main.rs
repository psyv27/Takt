#![cfg_attr(not(test), windows_subsystem = "windows")]
#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Build Takt for Windows x64.");

mod audio;
mod audio_resample;
mod voice_protocol;
mod group_voice;
mod account_json;
mod account_ui;
mod performance;
mod room_search;
mod accounts;
mod crypto;
mod network;

#[allow(dead_code)]
mod screen;
mod video_codec;
mod avatar_file;
mod video_quality;
mod video_camera;
mod video_capture;
mod media_protocol;
mod desktop_printable;
mod attended_control;
mod group_media;
mod ui;
mod win;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn main() {
    ui::run()
}
