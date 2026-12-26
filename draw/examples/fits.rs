//! Render one picture under every fit, so they can be looked at.
//! Geometry tests prove the rectangles; only eyes prove the result.
use bitui_draw::canvas::{Canvas, Rgba};
use bitui_draw::picture::{self, Fit};
use smithay::utils::{Rectangle, Size};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a picture");
    let out = args.next().expect("an output directory");
    // A deliberately awkward screen: 16:9 picture, 4:3 screen, so every
    // mode has to do something visibly different.
    let (w, h) = (1280, 960);
    let picture = picture::load(std::path::Path::new(&path), Size::from((2560, 1440)))
        .expect("it must load");
    std::fs::create_dir_all(&out).expect("a directory");
    for (fit, name) in [
        (Fit::Cover, "zoomed"),
        (Fit::Contain, "fit"),
        (Fit::Stretch, "stretched"),
        (Fit::Centre, "centred"),
        (Fit::Tile, "tiled"),
    ] {
        let mut data = vec![0u8; (w * h * 4) as usize];
        let mut canvas = Canvas::new(&mut data, w, h).expect("a canvas");
        picture::draw_fitted(
            &mut canvas,
            &picture,
            Rectangle::from_size(Size::from((w, h))),
            fit,
            Rgba::hex(0x14161A),
        );
        // The canvas is BGRA premultiplied; PNG wants RGBA.
        let mut rgba = data.clone();
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let image = image::RgbaImage::from_raw(w as u32, h as u32, rgba).expect("pixels");
        let file = format!("{out}/{name}.png");
        image.save(&file).expect("it must write");
        println!("{file}");
    }
}
