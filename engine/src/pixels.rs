//! Pixel helpers that need no OS APIs (so they are unit-tested on any machine): NV12 scaling/cropping, YUY2 and RGBA
//! conversion, PNG writing.

use std::sync::Arc;

/// One captured picture, always packed NV12 (w*h luma bytes followed by w*h/2 interleaved chroma bytes).
#[derive(Clone)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub data: Arc<Vec<u8>>,
    /// device timestamp in 100 ns units
    pub ts: i64,
    pub seq: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

pub fn nv12_len(w: usize, h: usize) -> usize {
    w * h * 3 / 2
}

/// Scale the `crop` area of an NV12 picture into the `out` area of an NV12 destination. Luma is bilinear, chroma
/// nearest. All coordinates must be even. The rest of the destination is left untouched.
pub fn blit_scaled_nv12(src: &[u8], sw: usize, sh: usize, crop: Rect, dst: &mut [u8], dw: usize, dh: usize, out: Rect) {
    if crop.w < 2 || crop.h < 2 || out.w < 2 || out.h < 2 || crop.x + crop.w > sw || crop.y + crop.h > sh || out.x + out.w > dw || out.y + out.h > dh {
        return;
    }
    if src.len() < nv12_len(sw, sh) || dst.len() < nv12_len(dw, dh) {
        return;
    }
    let (dy, duv) = dst.split_at_mut(dw * dh);
    let xs = (((crop.w - 1) as u64) << 16) / (out.w - 1) as u64;
    let ys = (((crop.h - 1) as u64) << 16) / (out.h - 1) as u64;
    let xmap: Vec<(usize, u32)> = (0..out.w)
        .map(|x| {
            let f = x as u64 * xs;
            (crop.x + (f >> 16) as usize, ((f >> 8) & 0xff) as u32)
        })
        .collect();
    let ymax = crop.y + crop.h - 1;
    for y in 0..out.h {
        let f = y as u64 * ys;
        let y0 = (crop.y + (f >> 16) as usize).min(ymax);
        let fy = ((f >> 8) & 0xff) as u32;
        let y1 = (y0 + 1).min(ymax);
        let (r0, r1) = (&src[y0 * sw..(y0 + 1) * sw], &src[y1 * sw..(y1 + 1) * sw]);
        let row = &mut dy[(out.y + y) * dw + out.x..(out.y + y) * dw + out.x + out.w];
        for (o, &(x0, fx)) in row.iter_mut().zip(&xmap) {
            let x1 = (x0 + 1).min(crop.x + crop.w - 1);
            let top = r0[x0] as u32 * (256 - fx) + r0[x1] as u32 * fx;
            let bot = r1[x0] as u32 * (256 - fx) + r1[x1] as u32 * fx;
            *o = ((top * (256 - fy) + bot * fy) >> 16) as u8;
        }
    }
    let uv = &src[sw * sh..];
    for y in 0..out.h / 2 {
        let sy_luma = (crop.y + ((((y * 2) as u64) * ys) >> 16) as usize).min(ymax);
        let srow = &uv[(sy_luma / 2).min(sh / 2 - 1) * sw..];
        let drow = &mut duv[(out.y / 2 + y) * dw + out.x..(out.y / 2 + y) * dw + out.x + out.w];
        for (px, o) in drow.chunks_exact_mut(2).enumerate() {
            let sx = (xmap[(px * 2).min(out.w - 1)].0 & !1).min(sw - 2);
            o[0] = srow[sx];
            o[1] = srow[sx + 1];
        }
    }
}

pub fn fill_black_nv12(dst: &mut [u8], w: usize, h: usize) {
    let (y, uv) = dst.split_at_mut(w * h);
    y.fill(16);
    uv.fill(128);
}

/// Digital zoom: the centre-ish `100/percent` part of the picture (moved by pan 0..100) scaled back to full size.
pub fn zoom_nv12(src: &[u8], w: usize, h: usize, percent: u32, pan_x: u32, pan_y: u32) -> Option<Vec<u8>> {
    if percent <= 100 || w < 16 || h < 16 {
        return None;
    }
    let cw = ((w * 100 / percent as usize) & !1).max(8);
    let ch = ((h * 100 / percent as usize) & !1).max(8);
    let cx = ((w - cw) * pan_x.min(100) as usize / 100) & !1;
    let cy = ((h - ch) * pan_y.min(100) as usize / 100) & !1;
    let mut out = vec![0u8; nv12_len(w, h)];
    blit_scaled_nv12(src, w, h, Rect { x: cx, y: cy, w: cw, h: ch }, &mut out, w, h, Rect { x: 0, y: 0, w, h });
    Some(out)
}

/// Vertical output for phone live streams. mode 0 = fill (crop the sides), 1 = fit (whole picture with bars),
/// 2 = square in the middle.
pub fn vertical_nv12(src: &[u8], sw: usize, sh: usize, ow: usize, oh: usize, mode: u32) -> Vec<u8> {
    let mut out = vec![0u8; nv12_len(ow, oh)];
    fill_black_nv12(&mut out, ow, oh);
    let (crop, dest) = match mode {
        0 => {
            let cw = ((sh * ow / oh) & !1).clamp(2, sw & !1);
            (Rect { x: ((sw - cw) / 2) & !1, y: 0, w: cw, h: sh & !1 }, Rect { x: 0, y: 0, w: ow, h: oh })
        }
        2 => {
            let cw = sh.min(sw) & !1;
            (Rect { x: ((sw - cw) / 2) & !1, y: 0, w: cw, h: sh & !1 }, Rect { x: 0, y: ((oh - ow) / 2) & !1, w: ow, h: ow })
        }
        _ => {
            let dh = ((ow * sh / sw) & !1).clamp(2, oh);
            (Rect { x: 0, y: 0, w: sw & !1, h: sh & !1 }, Rect { x: 0, y: ((oh - dh) / 2) & !1, w: ow, h: dh })
        }
    };
    blit_scaled_nv12(src, sw, sh, crop, &mut out, ow, oh, dest);
    out
}

#[inline]
fn yuv_px(yv: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let c = 298 * (yv - 16);
    (
        ((c + 459 * v + 128) >> 8).clamp(0, 255) as u8,
        ((c - 55 * u - 136 * v + 128) >> 8).clamp(0, 255) as u8,
        ((c + 541 * u + 128) >> 8).clamp(0, 255) as u8,
    )
}

/// NV12 -> RGBA, scaled to `tw` x `th` (bilinear luma). `dst` must hold tw*th*4 bytes.
pub fn nv12_to_rgba_scaled(src: &[u8], w: usize, h: usize, dst: &mut [u8], tw: usize, th: usize) {
    if w < 2 || h < 2 || tw == 0 || th == 0 || src.len() < nv12_len(w, h) || dst.len() < tw * th * 4 {
        return;
    }
    let uv = &src[w * h..];
    let mut cols: Vec<(usize, usize, u32, usize)> = Vec::with_capacity(tw);
    for x in 0..tw {
        let fx = ((x as f32 + 0.5) * w as f32 / tw as f32 - 0.5).clamp(0.0, (w - 1) as f32);
        let x0 = fx as usize;
        let x1 = (x0 + 1).min(w - 1);
        let wt = ((fx - x0 as f32) * 256.0) as u32;
        let cx = ((fx + 0.5) as usize).min(w - 2) & !1;
        cols.push((x0, x1, wt, cx));
    }
    for y in 0..th {
        let fy = ((y as f32 + 0.5) * h as f32 / th as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let y0 = fy as usize;
        let y1 = (y0 + 1).min(h - 1);
        let wy = ((fy - y0 as f32) * 256.0) as u32;
        let cy = (((fy + 0.5) as usize).min(h - 1)) / 2;
        let (r0, r1) = (&src[y0 * w..(y0 + 1) * w], &src[y1 * w..(y1 + 1) * w]);
        let uvrow = &uv[cy * w..(cy + 1) * w];
        let out = &mut dst[y * tw * 4..(y + 1) * tw * 4];
        for (o, &(x0, x1, wx, cx)) in out.chunks_exact_mut(4).zip(cols.iter()) {
            let top = r0[x0] as u32 * (256 - wx) + r0[x1] as u32 * wx;
            let bot = r1[x0] as u32 * (256 - wx) + r1[x1] as u32 * wx;
            let l = ((top * (256 - wy) + bot * wy + 32768) >> 16) as i32;
            let (r, g, b) = yuv_px(l, uvrow[cx] as i32 - 128, uvrow[cx + 1] as i32 - 128);
            o[0] = r;
            o[1] = g;
            o[2] = b;
            o[3] = 255;
        }
    }
}

/// Full-size NV12 -> packed RGB (for screenshots).
pub fn nv12_to_rgb(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut rgb = vec![0u8; w * h * 3];
    if src.len() < nv12_len(w, h) {
        return rgb;
    }
    let uv = &src[w * h..];
    for y in 0..h {
        let uvrow = &uv[(y / 2) * w..(y / 2 + 1) * w];
        for x in 0..w {
            let ui = x & !1;
            let (r, g, b) = yuv_px(src[y * w + x] as i32, uvrow[ui] as i32 - 128, uvrow[ui + 1] as i32 - 128);
            let o = (y * w + x) * 3;
            rgb[o] = r;
            rgb[o + 1] = g;
            rgb[o + 2] = b;
        }
    }
    rgb
}

fn yuy2_band(src: &[u8], w: usize, y0: usize, y1: usize, h: usize, yp: &mut [u8], uvp: &mut [u8]) {
    for y in y0..y1 {
        let row = &src[y * w * 2..(y + 1) * w * 2];
        let ly = y - y0;
        for (px, o) in row.chunks_exact(4).zip(yp[ly * w..(ly + 1) * w].chunks_exact_mut(2)) {
            o[0] = px[0];
            o[1] = px[2];
        }
        if y % 2 == 0 {
            let r2 = if y + 1 < h { &src[(y + 1) * w * 2..(y + 2) * w * 2] } else { row };
            let uy = ly / 2;
            for ((a, b), o) in row.chunks_exact(4).zip(r2.chunks_exact(4)).zip(uvp[uy * w..(uy + 1) * w].chunks_exact_mut(2)) {
                o[0] = ((a[1] as u16 + b[1] as u16) >> 1) as u8;
                o[1] = ((a[3] as u16 + b[3] as u16) >> 1) as u8;
            }
        }
    }
}

/// Packed YUY2 (4:2:2) -> NV12 using a few threads (a 4K frame is too much for one).
pub fn yuy2_to_nv12(src: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    if w < 2 || h < 2 || w % 2 != 0 || h % 2 != 0 || src.len() < w * h * 2 {
        return None;
    }
    let mut out = vec![0u8; nv12_len(w, h)];
    let (yp, uvp) = out.split_at_mut(w * h);
    let rows_per = ((h / 4) + 1) & !1;
    std::thread::scope(|sc| {
        let (mut yrest, mut uvrest) = (yp, uvp);
        let mut y0 = 0;
        while y0 < h {
            let y1 = (y0 + rows_per).min(h);
            let (ya, yb) = yrest.split_at_mut((y1 - y0) * w);
            let (ua, ub) = uvrest.split_at_mut((y1 - y0).div_ceil(2) * w);
            yrest = yb;
            uvrest = ub;
            sc.spawn(move || yuy2_band(src, w, y0, y1, h, ya, ua));
            y0 = y1;
        }
    });
    Some(out)
}

/// Copy NV12 rows that carry `stride` bytes per row into a packed buffer. A negative stride means bottom-up. `ah` is the
/// number of luma rows the source allocates before the chroma plane (>= h; some drivers pad 1080 to 1088).
pub fn repack_nv12(src: &[u8], w: usize, h: usize, stride: i32, ah: usize) -> Option<Vec<u8>> {
    let st = stride.unsigned_abs() as usize;
    let ah = ah.max(h);
    if st < w || src.len() < st * ah + st * h / 2 {
        return None;
    }
    let mut out = vec![0u8; nv12_len(w, h)];
    for y in 0..h {
        let sy = if stride < 0 { h - 1 - y } else { y };
        out[y * w..(y + 1) * w].copy_from_slice(&src[sy * st..sy * st + w]);
    }
    for y in 0..h / 2 {
        let sy = if stride < 0 { h / 2 - 1 - y } else { y };
        let so = st * ah + sy * st;
        out[w * h + y * w..w * h + (y + 1) * w].copy_from_slice(&src[so..so + w]);
    }
    Some(out)
}

pub fn write_png(path: &str, rgb: &[u8], w: usize, h: usize) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(rgb).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Vec<u8> {
        let mut v = vec![0u8; nv12_len(w, h)];
        for y in 0..h {
            for x in 0..w {
                v[y * w + x] = (16 + (x * 200 / w)) as u8;
            }
        }
        for b in v[w * h..].iter_mut() {
            *b = 128;
        }
        v
    }

    #[test]
    fn identity_scale_keeps_picture() {
        let (w, h) = (64, 32);
        let s = gradient(w, h);
        let mut d = vec![0u8; nv12_len(w, h)];
        blit_scaled_nv12(&s, w, h, Rect { x: 0, y: 0, w, h }, &mut d, w, h, Rect { x: 0, y: 0, w, h });
        assert_eq!(s, d);
    }

    #[test]
    fn vertical_modes_do_not_panic() {
        let (w, h) = (1920, 1080);
        let s = gradient(w, h);
        for m in 0..3 {
            let v = vertical_nv12(&s, w, h, 720, 1280, m);
            assert_eq!(v.len(), nv12_len(720, 1280));
            let v = vertical_nv12(&s, w, h, 1080, 1920, m);
            assert_eq!(v.len(), nv12_len(1080, 1920));
        }
        let v = vertical_nv12(&gradient(1280, 720), 1280, 720, 720, 1280, 1);
        assert_eq!(v.len(), nv12_len(720, 1280));
        // bars are black in fit mode
        assert_eq!(v[0], 16);
    }

    #[test]
    fn zoom_works_and_odd_sizes_are_safe() {
        let (w, h) = (640, 360);
        let s = gradient(w, h);
        assert!(zoom_nv12(&s, w, h, 100, 50, 50).is_none());
        for p in [125, 200, 300] {
            for pan in [0, 50, 100] {
                let z = zoom_nv12(&s, w, h, p, pan, pan).unwrap();
                assert_eq!(z.len(), s.len());
            }
        }
    }

    #[test]
    fn preview_and_yuy2() {
        let (w, h) = (128, 72);
        let s = gradient(w, h);
        let mut d = vec![0u8; 64 * 36 * 4];
        nv12_to_rgba_scaled(&s, w, h, &mut d, 64, 36);
        assert_eq!(d[3], 255);
        let yuy = vec![128u8; w * h * 2];
        let n = yuy2_to_nv12(&yuy, w, h).unwrap();
        assert_eq!(n.len(), nv12_len(w, h));
        assert_eq!(nv12_to_rgb(&s, w, h).len(), w * h * 3);
    }

    #[test]
    fn repack_handles_stride() {
        let (w, h, st) = (8usize, 4usize, 16usize);
        let mut src = vec![0u8; st * h * 3 / 2];
        for (i, b) in src.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let p = repack_nv12(&src, w, h, st as i32, h).unwrap();
        assert_eq!(p[w], src[st]);
        assert_eq!(p[w * h], src[st * h]);
        assert!(repack_nv12(&src, w, h, -(st as i32), h).is_some());
        // padded luma height: chroma starts after 6 rows instead of 4
        let mut src2 = vec![0u8; st * 6 + st * 2];
        for (i, b) in src2.iter_mut().enumerate() {
            *b = (i % 253) as u8;
        }
        let p2 = repack_nv12(&src2, w, h, st as i32, 6).unwrap();
        assert_eq!(p2[w * h], src2[st * 6]);
    }
}

/// Logo overlay, pre-scaled to the frame it will be drawn on.
pub struct Watermark {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct WatermarkCfg {
    pub path: String, // empty = off
    pub corner: u32,  // 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right
    pub size_pct: u32, // logo width as % of the frame width
    pub opacity: u32, // 0..100
}

/// Load a PNG and scale it (box filter) to `size_pct` % of `frame_w`.
pub fn load_watermark(path: &str, frame_w: usize, size_pct: u32) -> Option<Watermark> {
    let f = std::fs::File::open(path).ok()?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(f));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut rd = dec.read_info().ok()?;
    let mut buf = vec![0; rd.output_buffer_size()];
    let info = rd.next_frame(&mut buf).ok()?;
    let (sw, sh) = (info.width as usize, info.height as usize);
    let ch = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        _ => return None,
    };
    if sw == 0 || sh == 0 {
        return None;
    }
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * sw + x) * ch;
        match ch {
            4 => [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]],
            3 => [buf[i], buf[i + 1], buf[i + 2], 255],
            2 => [buf[i], buf[i], buf[i], buf[i + 1]],
            _ => [buf[i], buf[i], buf[i], 255],
        }
    };
    let tw = ((frame_w * size_pct.clamp(2, 60) as usize / 100) & !1).max(2).min(sw.max(2) * 8);
    let th = ((tw * sh / sw) & !1).max(2);
    let mut rgba = vec![0u8; tw * th * 4];
    for y in 0..th {
        let (y0, y1) = (y * sh / th, ((y + 1) * sh / th).max(y * sh / th + 1).min(sh));
        for x in 0..tw {
            let (x0, x1) = (x * sw / tw, ((x + 1) * sw / tw).max(x * sw / tw + 1).min(sw));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = px(xx, yy);
                    r += p[0] as u32 * p[3] as u32;
                    g += p[1] as u32 * p[3] as u32;
                    b += p[2] as u32 * p[3] as u32;
                    a += p[3] as u32;
                    n += 1;
                }
            }
            let o = (y * tw + x) * 4;
            if a > 0 {
                rgba[o] = (r / a) as u8;
                rgba[o + 1] = (g / a) as u8;
                rgba[o + 2] = (b / a) as u8;
            }
            rgba[o + 3] = (a / n.max(1)) as u8;
        }
    }
    Some(Watermark { w: tw, h: th, rgba })
}

/// Blend the logo into an NV12 frame.
pub fn blit_watermark(dst: &mut [u8], w: usize, h: usize, wm: &Watermark, corner: u32, opacity: u32) {
    if dst.len() < nv12_len(w, h) || wm.w >= w || wm.h >= h {
        return;
    }
    let m = (w / 40).max(8) & !1;
    let x0 = if corner % 2 == 0 { m } else { w - wm.w - m } & !1;
    let y0 = if corner < 2 { m } else { h - wm.h - m } & !1;
    let op = opacity.min(100) as i32;
    for y in 0..wm.h {
        for x in 0..wm.w {
            let p = &wm.rgba[(y * wm.w + x) * 4..][..4];
            let a = p[3] as i32 * op / 100;
            if a == 0 {
                continue;
            }
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            let yy = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            let di = (y0 + y) * w + x0 + x;
            dst[di] = ((dst[di] as i32 * (255 - a) + yy * a) / 255) as u8;
            if x % 2 == 0 && y % 2 == 0 {
                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                let ci = w * h + ((y0 + y) / 2) * w + (x0 + x);
                dst[ci] = ((dst[ci] as i32 * (255 - a) + u * a) / 255) as u8;
                dst[ci + 1] = ((dst[ci + 1] as i32 * (255 - a) + v * a) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod wm_tests {
    use super::*;
    #[test]
    fn watermark_blends_white_logo() {
        let (w, h) = (320usize, 180usize);
        let mut f = vec![16u8; nv12_len(w, h)];
        for c in f[w * h..].iter_mut() {
            *c = 128;
        }
        let wm = Watermark { w: 32, h: 16, rgba: vec![255; 32 * 16 * 4] };
        blit_watermark(&mut f, w, h, &wm, 3, 100);
        let (x, y) = (w - 32 - 8 + 4, h - 16 - 8 + 4);
        assert!(f[y * w + x] > 200);
        assert_eq!(f[0], 16);
    }
}
