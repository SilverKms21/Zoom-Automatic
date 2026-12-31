use rayon::prelude::*;

/// Recorte e redimensionamento Bilinear rápido (usado na aba de pré-visualização).
pub fn crop_and_resize_bilinear(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let mut out = vec![0u8; (dst_w * dst_h * 3) as usize];
    let stride_in = (src_w * 3) as usize;
    let stride_out = (dst_w * 3) as usize;
    let scale_x = crop_w as f64 / dst_w.max(1) as f64;
    let scale_y = crop_h as f64 / dst_h.max(1) as f64;
    let max_x = (src_w - 1) as f64;
    let max_y = (src_h - 1) as f64;

    for y in 0..dst_h {
        let sy = (crop_y as f64 + (y as f64 + 0.5) * scale_y - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min((src_h - 1) as usize);
        let wy = sy - y0 as f64;
        let row_out = y as usize * stride_out;

        for x in 0..dst_w {
            let sx = (crop_x as f64 + (x as f64 + 0.5) * scale_x - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min((src_w - 1) as usize);
            let wx = sx - x0 as f64;

            let p00 = y0 * stride_in + x0 * 3;
            let p10 = y0 * stride_in + x1 * 3;
            let p01 = y1 * stride_in + x0 * 3;
            let p11 = y1 * stride_in + x1 * 3;
            let dst_idx = row_out + x as usize * 3;

            for c in 0..3 {
                let top = src[p00 + c] as f64 + (src[p10 + c] as f64 - src[p00 + c] as f64) * wx;
                let bot = src[p01 + c] as f64 + (src[p11 + c] as f64 - src[p01 + c] as f64) * wx;
                out[dst_idx + c] = (top + (bot - top) * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    out
}

#[inline]
fn catmull_rom_weights(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t + t2 - 0.5 * t3,
        1.0 - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2.0 * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

/// Recorte e redimensionamento Bicúbico (Catmull-Rom) em paralelo com Rayon para exportação.
pub fn crop_and_resize_bicubic_parallel(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
    dst_w: u32,
    dst_h: u32,
    out: &mut [u8],
) {
    let sw = src_w as isize;
    let sh = src_h as isize;
    let stride_in = (src_w * 3) as usize;
    let stride_out = (dst_w * 3) as usize;
    let scale_x = crop_w as f64 / dst_w.max(1) as f64;
    let scale_y = crop_h as f64 / dst_h.max(1) as f64;

    out.par_chunks_mut(stride_out)
        .enumerate()
        .for_each(|(y, row_out)| {
            let sy = crop_y as f64 + (y as f64 + 0.5) * scale_y - 0.5;
            let yi = sy.floor() as isize;
            let wy = catmull_rom_weights(sy - yi as f64);

            let ys = [
                (yi - 1).clamp(0, sh - 1) as usize * stride_in,
                yi.clamp(0, sh - 1) as usize * stride_in,
                (yi + 1).clamp(0, sh - 1) as usize * stride_in,
                (yi + 2).clamp(0, sh - 1) as usize * stride_in,
            ];

            for x in 0..dst_w as usize {
                let sx = crop_x as f64 + (x as f64 + 0.5) * scale_x - 0.5;
                let xi = sx.floor() as isize;
                let wx = catmull_rom_weights(sx - xi as f64);

                let xs = [
                    (xi - 1).clamp(0, sw - 1) as usize * 3,
                    xi.clamp(0, sw - 1) as usize * 3,
                    (xi + 1).clamp(0, sw - 1) as usize * 3,
                    (xi + 2).clamp(0, sw - 1) as usize * 3,
                ];

                let dst_idx = x * 3;
                for c in 0..3 {
                    let mut sum = 0.0;
                    for j in 0..4 {
                        let row_off = ys[j] + c;
                        let row_val = src[row_off + xs[0]] as f64 * wx[0]
                            + src[row_off + xs[1]] as f64 * wx[1]
                            + src[row_off + xs[2]] as f64 * wx[2]
                            + src[row_off + xs[3]] as f64 * wx[3];
                        sum += row_val * wy[j];
                    }
                    row_out[dst_idx + c] = sum.round().clamp(0.0, 255.0) as u8;
                }
            }
        });
}

/// Desenha o escurecimento externo, moldura azul e mira verde do enquadramento facial.
pub fn draw_crop_guide(
    rgb: &mut [u8],
    w: u32,
    h: u32,
    x1: u32,
    y1: u32,
    crop_w: u32,
    crop_h: u32,
    anchor_x: f64,
    anchor_y: f64,
) {
    let x2 = (x1 + crop_w).min(w);
    let y2 = (y1 + crop_h).min(h);
    let stride = (w * 3) as usize;

    // Escurece área externa
    for y in 0..h {
        let row = y as usize * stride;
        let inside_y = y >= y1 && y < y2;
        for x in 0..w {
            if !inside_y || x < x1 || x >= x2 {
                let i = row + x as usize * 3;
                rgb[i] = (rgb[i] as f32 * 0.42) as u8;
                rgb[i + 1] = (rgb[i + 1] as f32 * 0.42) as u8;
                rgb[i + 2] = (rgb[i + 2] as f32 * 0.42) as u8;
            }
        }
    }

    let set_px = |buf: &mut [u8], px: i32, py: i32, color: [u8; 3]| {
        if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
            let i = py as usize * stride + px as usize * 3;
            buf[i] = color[0];
            buf[i + 1] = color[1];
            buf[i + 2] = color[2];
        }
    };

    // Moldura azul macOS (#0A84FF) com 2px de espessura
    let blue = [10u8, 132u8, 255u8];
    for t in 0..2i32 {
        for x in x1 as i32..x2 as i32 {
            set_px(rgb, x, y1 as i32 + t, blue);
            set_px(rgb, x, y2 as i32 - 1 - t, blue);
        }
        for y in y1 as i32..y2 as i32 {
            set_px(rgb, x1 as i32 + t, y, blue);
            set_px(rgb, x2 as i32 - 1 - t, y, blue);
        }
    }

    // Mira verde (#30D158) no ponto de ancoragem
    let green = [48u8, 209u8, 88u8];
    let cx = (anchor_x * w as f64).round() as i32;
    let cy = (anchor_y * h as f64).round() as i32;
    for d in -8..=8i32 {
        set_px(rgb, cx + d, cy, green);
        set_px(rgb, cx + d, cy + 1, green);
        set_px(rgb, cx, cy + d, green);
        set_px(rgb, cx + 1, cy + d, green);
    }
}
