use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=ui/app.slint");
    slint_build::compile("ui/app.slint").expect("Failed to compile ui/app.slint");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let ico_path = out_dir.join("umbra.ico");
    write_umbra_ico(&ico_path).expect("Failed to write umbra.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().expect("Valid UTF-8 ico path"));
    res.set("ProductName", "Umbra");
    res.set("FileDescription", "Umbra — Ambient Procedural Noise Mixer");
    res.set("LegalCopyright", "Umbra");
    if let Err(err) = res.compile() {
        println!("cargo:warning=winresource skipped embedding icon: {err}");
    }
}

fn render_icon_bgra(size: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let center = (s - 1.0) * 0.5;
    let half = s * 0.5;
    let corner_r = s * 0.24;
    let box_half = half - s * 0.06;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 - center;
            let py = y as f32 - center;

            // Signed distance to rounded rectangle
            let qx = px.abs() - (box_half - corner_r);
            let qy = py.abs() - (box_half - corner_r);
            let outside_dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt()
                + qx.max(qy).min(0.0)
                - corner_r;

            let bg_alpha = (0.5 - outside_dist).clamp(0.0, 1.0);
            if bg_alpha <= 0.0 {
                continue;
            }

            let dist = (px * px + py * py).sqrt();
            let ring_r = s * 0.27;
            let ring_w = (s * 0.055).max(1.4);
            let ring_d = (dist - ring_r).abs();

            // Base obsidian gradient
            let grad = ((py / s) + 0.5).clamp(0.0, 1.0);
            let mut r = 20.0 - grad * 7.0;
            let mut g = 18.0 - grad * 6.0;
            let mut b = 17.0 - grad * 5.0;

            // Subtle warm border highlight
            let border_alpha = (1.0 - (outside_dist + 1.2).abs()).clamp(0.0, 1.0) * 0.32;
            r = r * (1.0 - border_alpha) + 64.0 * border_alpha;
            g = g * (1.0 - border_alpha) + 52.0 * border_alpha;
            b = b * (1.0 - border_alpha) + 42.0 * border_alpha;

            // Warm ambient glow around eclipse ring
            let glow = (-((dist - ring_r).powi(2)) / (2.0 * (s * 0.12).powi(2))).exp() * 0.35;
            r += 212.0 * glow;
            g += 149.0 * glow;
            b += 90.0 * glow;

            // Inner eclipse ring (shifted slightly for crescent accent)
            let eclipse_px = px - s * 0.035;
            let eclipse_py = py + s * 0.035;
            let eclipse_dist = (eclipse_px * eclipse_px + eclipse_py * eclipse_py).sqrt();
            let eclipse_mask = ((eclipse_dist - s * 0.185) / 1.5).clamp(0.0, 1.0);

            let ring_alpha = (1.0 - (ring_d - ring_w * 0.5).clamp(0.0, 1.5) / 1.5) * eclipse_mask;
            if ring_alpha > 0.0 {
                r = r * (1.0 - ring_alpha) + 232.0 * ring_alpha;
                g = g * (1.0 - ring_alpha) + 176.0 * ring_alpha;
                b = b * (1.0 - ring_alpha) + 122.0 * ring_alpha;
            }

            // Center subtle amber core dot
            let dot_r = s * 0.065;
            let dot_alpha = (1.0 - (dist - dot_r).clamp(0.0, 1.4) / 1.4).clamp(0.0, 1.0);
            if dot_alpha > 0.0 {
                r = r * (1.0 - dot_alpha) + 212.0 * dot_alpha;
                g = g * (1.0 - dot_alpha) + 149.0 * dot_alpha;
                b = b * (1.0 - dot_alpha) + 90.0 * dot_alpha;
            }

            let idx = ((y * size + x) * 4) as usize;
            pixels[idx] = b.clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = g.clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = r.clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (bg_alpha * 255.0).clamp(0.0, 255.0) as u8;
        }
    }

    pixels
}

fn build_dib_entry(size: u32) -> Vec<u8> {
    let pixels = render_icon_bgra(size);
    let and_row_bytes = ((size + 31) / 32) * 4;
    let and_mask_size = (and_row_bytes * size) as usize;

    let mut dib = Vec::with_capacity(40 + pixels.len() + and_mask_size);
    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    dib.extend_from_slice(&((pixels.len() + and_mask_size) as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    // Bottom-up BGRA pixel rows
    let stride = (size * 4) as usize;
    for row in (0..size as usize).rev() {
        let start = row * stride;
        dib.extend_from_slice(&pixels[start..start + stride]);
    }

    // AND mask (all zeros since alpha channel handles transparency)
    dib.resize(dib.len() + and_mask_size, 0);
    dib
}

fn write_umbra_ico(path: &PathBuf) -> std::io::Result<()> {
    let sizes = [32u32, 64u32];
    let images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, build_dib_entry(s))).collect();

    let count = images.len() as u16;
    let mut ico = Vec::new();
    // ICONDIR header (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (16 * images.len() as u32);
    for (size, data) in &images {
        ico.push(*size as u8); // width
        ico.push(*size as u8); // height
        ico.push(0); // color count
        ico.push(0); // reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes()); // bytes in res
        ico.extend_from_slice(&offset.to_le_bytes()); // image offset
        offset += data.len() as u32;
    }

    for (_, data) in images {
        ico.extend_from_slice(&data);
    }

    fs::write(path, ico)
}
