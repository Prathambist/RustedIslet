//! The Settings program. It only runs while its window is open, or for a moment to look for a newer
//! version, so nothing of it stays in memory. It draws without the graphics card, like the island.
#![windows_subsystem = "windows"]

mod clips;
mod fade;
mod listening;
mod look;
mod paint;
mod palette;
mod update;
mod window;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--check") => {
            update::tidy();
            if let Ok(Some(version)) = update::check()
                && !update::failed_before(version)
            {
                islet_shared::tell_update(version);
            }
        }
        // Whatever goes wrong, the island asks again in an hour.
        Some("--install") => {
            if let Ok(Some(version)) = update::check() {
                let _ = update::install(version);
            }
        }
        // It only fails if Windows can't make a window at all.
        _ => _ = window::run(std::env::args().skip_while(|a| a != "--page").nth(1).as_deref()),
    }
}
