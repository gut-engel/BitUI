//! What the wallpaper picker would list for a given set of folders,
//! or for the defaults when none are named.
use bitui_draw::picture::find;
use std::path::PathBuf;

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let folders = if args.is_empty() { find::default_folders() } else { args };
    println!("searching:");
    for folder in &folders {
        println!("  {} {}", if folder.is_dir() { "[yes]" } else { "[ - ]" }, folder.display());
    }
    let found = find::pictures(&folders);
    println!("\n{} picture(s):", found.len());
    for path in &found {
        println!("  {}", path.display());
    }
}
