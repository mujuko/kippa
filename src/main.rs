#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod power;

#[cfg(windows)]
fn main() {
    if let Err(error) = app::run() {
        app::show_error(&format!(
            "kippa を起動または継続できませんでした。\n{error}"
        ));
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("kippa は Windows 用のアプリです。");
    std::process::exit(1);
}
