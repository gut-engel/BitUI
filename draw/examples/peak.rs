//! Peak resident memory while loading a wallpaper. Not a test: it
//! measures the process, so it has to be the only thing in it.
use bitui_draw::picture;
use smithay::utils::Size;

fn hwm_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

fn main() {
    let path = std::env::args().nth(1).expect("a picture to load");
    let predicted = picture::decode_cost(std::path::Path::new(&path)).unwrap_or(0);
    let before = hwm_kb();
    let picture = picture::load(std::path::Path::new(&path), Size::from((2560, 1440)))
        .expect("it must load");
    let after = hwm_kb();
    println!(
        "{:>7.1} MB peak   kept {:>5.1} MB   {}x{}",
        after as f64 / 1024.0,
        (picture.width as f64 * picture.height as f64 * 4.0) / 1048576.0,
        picture.width,
        picture.height,
    );
    println!(
        "        predicted {:>7.1} MB   ratio {:.2}",
        predicted as f64 / 1048576.0,
        after as f64 * 1024.0 / predicted as f64,
    );
    let _ = before;
}
