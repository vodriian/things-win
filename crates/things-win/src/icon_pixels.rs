// App icon, drawn procedurally: a blue rounded square with a white check.
// Shared by build.rs (for the .exe icon) and the tray icon at runtime.

/// RGBA pixels of a `size` x `size` icon, row-major from the top.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    let radius = s * 0.22;
    let inset = s * 0.04;
    // Check mark polyline in unit coordinates.
    let check = [(0.28_f32, 0.53_f32), (0.44, 0.68), (0.73, 0.36)];
    let stroke = s * 0.085;

    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Signed distance to the rounded square.
            let (cx, cy) = (s / 2.0, s / 2.0);
            let half = s / 2.0 - inset;
            let qx = (px - cx).abs() - (half - radius);
            let qy = (py - cy).abs() - (half - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let d_box = outside + qx.max(qy).min(0.0) - radius;
            let box_alpha = (0.5 - d_box).clamp(0.0, 1.0);
            if box_alpha <= 0.0 {
                continue;
            }

            // Vertical gradient from a lighter to a deeper blue.
            let t = py / s;
            let (r0, g0, b0) = (62.0, 142.0, 255.0);
            let (r1, g1, b1) = (22.0, 98.0, 226.0);
            let mut r = r0 + (r1 - r0) * t;
            let mut g = g0 + (g1 - g0) * t;
            let mut b = b0 + (b1 - b0) * t;

            // Distance to the check polyline.
            let mut d_check = f32::MAX;
            for w in check.windows(2) {
                let (ax, ay) = (w[0].0 * s, w[0].1 * s);
                let (bx, by) = (w[1].0 * s, w[1].1 * s);
                let (vx, vy) = (bx - ax, by - ay);
                let h = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                let (dx, dy) = (px - ax - vx * h, py - ay - vy * h);
                d_check = d_check.min((dx * dx + dy * dy).sqrt());
            }
            let check_alpha = (stroke / 2.0 + 0.5 - d_check).clamp(0.0, 1.0);
            r += (255.0 - r) * check_alpha;
            g += (255.0 - g) * check_alpha;
            b += (255.0 - b) * check_alpha;

            let i = ((y * size + x) * 4) as usize;
            out[i] = r as u8;
            out[i + 1] = g as u8;
            out[i + 2] = b as u8;
            out[i + 3] = (box_alpha * 255.0) as u8;
        }
    }
    out
}

/// A Windows .ico file containing the icon at several sizes (32-bit BMP entries).
#[allow(dead_code)]
pub fn icon_ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<Vec<u8>> = Vec::new();
    for &size in sizes {
        let rgba = icon_rgba(size);
        let mut img = Vec::new();
        // BITMAPINFOHEADER; height is doubled to include the AND mask.
        img.extend_from_slice(&40u32.to_le_bytes());
        img.extend_from_slice(&(size as i32).to_le_bytes());
        img.extend_from_slice(&((size * 2) as i32).to_le_bytes());
        img.extend_from_slice(&1u16.to_le_bytes());
        img.extend_from_slice(&32u16.to_le_bytes());
        img.extend_from_slice(&0u32.to_le_bytes());
        img.extend_from_slice(&(size * size * 4).to_le_bytes());
        img.extend_from_slice(&[0u8; 16]);
        // XOR bitmap: BGRA, bottom-up.
        for y in (0..size).rev() {
            for x in 0..size {
                let i = ((y * size + x) * 4) as usize;
                img.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        // AND mask: all zero (alpha channel is used), rows padded to 4 bytes.
        let row = size.div_ceil(32) * 4;
        img.extend(std::iter::repeat_n(0u8, (row * size) as usize));
        images.push(img);
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&size, img) in sizes.iter().zip(&images) {
        let dim = if size >= 256 { 0 } else { size as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}
