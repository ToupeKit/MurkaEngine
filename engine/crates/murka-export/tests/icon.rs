//! Launcher icon layers (docs/export.md §8, §19.6).

use murka_export::icon::{LAYER_SIZE, make_icon};

fn encode(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut wr = e.write_header().unwrap();
    let mut data = Vec::new();
    for y in 0..h {
        for x in 0..w {
            data.extend(pixel(x, y));
        }
    }
    wr.write_image_data(&data).unwrap();
    drop(wr);
    out
}

fn decode(png_bytes: &[u8]) -> (u32, u32, png::ColorType, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    (info.width, info.height, info.color_type, buf)
}

/// A 600 x 400 picture: the middle square (x 100..500) has a red left half and a blue right
/// half; the cropped-away sides are green.
fn picture() -> Vec<u8> {
    encode(600, 400, |x, _| {
        if !(100..500).contains(&x) {
            [0, 255, 0, 255]
        } else if x < 300 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    })
}

#[test]
fn layers_fill_the_icon_and_repeat_the_edges() {
    let icon = make_icon(&picture(), "icon.png").unwrap();
    let (w, h, color, bg) = decode(&icon.background);
    assert_eq!((w, h, color), (LAYER_SIZE, LAYER_SIZE, png::ColorType::Rgb));
    let px = |x: u32, y: u32| {
        let at = ((y * w + x) * 3) as usize;
        [bg[at], bg[at + 1], bg[at + 2]]
    };
    // Left of the centre red, right of it blue; the margins repeat the edges; no green.
    assert_eq!(px(200, 216), [255, 0, 0]);
    assert_eq!(px(232, 216), [0, 0, 255]);
    assert_eq!(px(0, 0), [255, 0, 0]);
    assert_eq!(px(431, 431), [0, 0, 255]);
    assert_eq!(px(10, 216), px(72, 216));
    assert!(
        (0..w).all(|x| px(x, 300)[1] == 0),
        "green from the cropped sides"
    );
    let (fw, fh, fcolor, fg) = decode(&icon.foreground);
    assert_eq!(
        (fw, fh, fcolor),
        (LAYER_SIZE, LAYER_SIZE, png::ColorType::Rgba)
    );
    assert!(fg.iter().all(|&b| b == 0), "the foreground is transparent");
}

#[test]
fn small_and_transparent_pictures() {
    // 2 x 2: grown with a bilinear filter; transparent pixels are laid on white.
    let small = encode(2, 2, |x, y| match (x, y) {
        (0, 0) => [0, 0, 0, 255],
        _ => [0, 0, 0, 0],
    });
    let icon = make_icon(&small, "s.png").unwrap();
    let (w, _, _, bg) = decode(&icon.background);
    assert_eq!(
        &bg[..3],
        &[0, 0, 0],
        "the top-left corner is the black pixel"
    );
    let last = ((w * w - 1) * 3) as usize;
    assert_eq!(
        &bg[last..last + 3],
        &[255, 255, 255],
        "transparent becomes white"
    );
}

#[test]
fn a_broken_picture_says_how_to_fix_it() {
    let e = make_icon(b"not a picture", "icon.png").unwrap_err();
    assert!(e.message.contains("icon.png"), "{e}");
    assert!(e.to_string().contains("icon = res(\"icon.png\")"), "{e}");
}
