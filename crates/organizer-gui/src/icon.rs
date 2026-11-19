//! Procedural app/tray icon: teal folder with amber tab. No asset files,
//! no emoji, palette per workspace rules.

pub fn rgba() -> (Vec<u8>, u32, u32) {
    let (w, h) = (32u32, 32u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    let teal = [20u8, 184, 166, 255];
    let dark = [15u8, 118, 110, 255];
    let amber = [245u8, 158, 11, 255];
    let gloss = [255u8, 255, 255, 110];
    for y in 6..10 {
        for x in 3..14 {
            put(&mut px, w, x, y, amber);
        }
    }
    for y in 10..27 {
        for x in 2..30 {
            put(&mut px, w, x, y, teal);
        }
    }
    for y in 10..12 {
        for x in 2..30 {
            put(&mut px, w, x, y, dark);
        }
    }
    for y in 13..16 {
        for x in 5..13 {
            put(&mut px, w, x, y, gloss);
        }
    }
    (px, w, h)
}

fn put(px: &mut [u8], w: u32, x: u32, y: u32, c: [u8; 4]) {
    let i = ((y * w + x) * 4) as usize;
    px[i..i + 4].copy_from_slice(&c);
}
