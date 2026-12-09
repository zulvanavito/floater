use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/floater.rc");
    println!("cargo:rerun-if-changed=assets/floater.manifest");
    println!("cargo:rerun-if-changed=assets/floater.ico");

    let ico_path = Path::new("assets/floater.ico");
    if !ico_path.exists() {
        generate_placeholder_ico(ico_path)
            .expect("failed to generate placeholder assets/floater.ico");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/floater.rc", embed_resource::NONE);
    }
}

fn generate_placeholder_ico(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    const SIZES: [u32; 4] = [16, 24, 32, 48];
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(SIZES.len());
    for &size in &SIZES {
        frames.push((size, build_dib_frame(size)));
    }

    let mut out = File::create(path)?;
    // ICONDIR header: reserved(0), type(1 = icon), count(4)
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&(frames.len() as u16).to_le_bytes())?;

    let mut offset = 6u32 + (frames.len() as u32) * 16;
    for (size, frame) in &frames {
        let wh = *size as u8;
        out.write_all(&[wh, wh, 0, 0])?; // width, height, color count, reserved
        out.write_all(&1u16.to_le_bytes())?; // planes
        out.write_all(&32u16.to_le_bytes())?; // bpp
        out.write_all(&(frame.len() as u32).to_le_bytes())?; // bytes in res
        out.write_all(&offset.to_le_bytes())?; // image offset
        offset += frame.len() as u32;
    }

    for (_, frame) in &frames {
        out.write_all(frame)?;
    }

    Ok(())
}

fn build_dib_frame(size: u32) -> Vec<u8> {
    let and_stride = size.div_ceil(32) * 4;
    let xor_bytes = size * size * 4;
    let and_bytes = and_stride * size;
    let mut buf = Vec::with_capacity(40 + xor_bytes as usize + and_bytes as usize);

    // BITMAPINFOHEADER (40 bytes)
    buf.extend_from_slice(&40u32.to_le_bytes()); // biSize
    buf.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    buf.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    buf.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    buf.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    buf.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    buf.extend_from_slice(&(xor_bytes + and_bytes).to_le_bytes()); // biSizeImage
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    let s = size as f32;
    let radius = s * 0.22;
    let margin = s * 0.08;

    // Bottom-up 32-bit BGRA XOR bitmap: #2A4D7A badge + #F3F3F5 shelf glyph.
    for row_from_bottom in 0..size {
        let y = (size - 1 - row_from_bottom) as f32 + 0.5;
        for col in 0..size {
            let x = col as f32 + 0.5;
            if inside_rounded_rect(
                x,
                y,
                margin,
                margin,
                s - 2.0 * margin,
                s - 2.0 * margin,
                radius,
            ) {
                let in_tray_glyph =
                    x >= s * 0.26 && x <= s * 0.74 && y >= s * 0.34 && y <= s * 0.66;
                if in_tray_glyph {
                    buf.extend_from_slice(&[0xF5, 0xF3, 0xF3, 0xFF]); // #F3F3F5 in BGRA
                } else {
                    buf.extend_from_slice(&[0x7A, 0x4D, 0x2A, 0xFF]); // #2A4D7A in BGRA
                }
            } else {
                buf.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
            }
        }
    }

    // 1bpp AND mask (0 where visible via 32bpp alpha)
    buf.resize(buf.len() + and_bytes as usize, 0);
    buf
}

fn inside_rounded_rect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if px < x || px > x + w || py < y || py > y + h {
        return false;
    }
    let cx = if px < x + r {
        x + r
    } else if px > x + w - r {
        x + w - r
    } else {
        return true;
    };
    let cy = if py < y + r {
        y + r
    } else if py > y + h - r {
        y + h - r
    } else {
        return true;
    };
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= r * r
}
