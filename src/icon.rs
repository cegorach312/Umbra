pub fn generate_tray_rgba(size: u32, playing: bool) -> Vec<u8> {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let center = (s - 1.0) * 0.5;
    let half = s * 0.5;
    let corner_r = s * 0.24;
    let box_half = half - s * 0.05;

    let (ring_r_col, ring_g_col, ring_b_col) = if playing {
        (232.0, 176.0, 122.0) // Warm active amber
    } else {
        (145.0, 134.0, 124.0) // Soft muted stone when paused
    };

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 - center;
            let py = y as f32 - center;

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
            let ring_w = (s * 0.065).max(1.5);
            let ring_d = (dist - ring_r).abs();

            let mut r = 20.0;
            let mut g = 18.0;
            let mut b = 17.0;

            if playing {
                let glow = (-((dist - ring_r).powi(2)) / (2.0 * (s * 0.13).powi(2))).exp() * 0.35;
                r += 212.0 * glow;
                g += 149.0 * glow;
                b += 90.0 * glow;
            }

            let eclipse_px = px - s * 0.035;
            let eclipse_py = py + s * 0.035;
            let eclipse_dist = (eclipse_px * eclipse_px + eclipse_py * eclipse_py).sqrt();
            let eclipse_mask = ((eclipse_dist - s * 0.175) / 1.4).clamp(0.0, 1.0);

            let ring_alpha = (1.0 - (ring_d - ring_w * 0.5).clamp(0.0, 1.4) / 1.4) * eclipse_mask;
            if ring_alpha > 0.0 {
                r = r * (1.0 - ring_alpha) + ring_r_col * ring_alpha;
                g = g * (1.0 - ring_alpha) + ring_g_col * ring_alpha;
                b = b * (1.0 - ring_alpha) + ring_b_col * ring_alpha;
            }

            if playing {
                let dot_r = s * 0.075;
                let dot_alpha = (1.0 - (dist - dot_r).clamp(0.0, 1.3) / 1.3).clamp(0.0, 1.0);
                if dot_alpha > 0.0 {
                    r = r * (1.0 - dot_alpha) + 212.0 * dot_alpha;
                    g = g * (1.0 - dot_alpha) + 149.0 * dot_alpha;
                    b = b * (1.0 - dot_alpha) + 90.0 * dot_alpha;
                }
            }

            let idx = ((y * size + x) * 4) as usize;
            pixels[idx] = r.clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = g.clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = b.clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (bg_alpha * 255.0).clamp(0.0, 255.0) as u8;
        }
    }

    pixels
}
