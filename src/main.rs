#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod language;
#[cfg(windows)]
mod power;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod startup;

#[cfg(windows)]
fn main() {
    let mut language = language::Language::system();
    if let Err(error) = app::run(&mut language) {
        app::show_error(&format!("{}\n{error}", language.text().startup_error));
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("kippa requires Windows.");
    std::process::exit(1);
}
