//! Raster images and the handful of Pillow operations the dashboard uses (paste, fill
//! through a mask, crop, resize, difference bbox), ported so their output matches Pillow
//! pixel for pixel: the Python renderer is the reference these are tested against.

pub type Rgb = [u8; 3];

/// Pillow's DIV255 rounding: a / 255, rounded, for a in 0..=255*255.
#[inline]
pub fn div255(a: u32) -> u8 {
    let t = a + 128;
    (((t >> 8) + t) >> 8) as u8
}

/// Pillow's BLEND: `out` mixed toward `ink` by mask/255.
#[inline]
pub fn blend_px(mask: u8, out: u8, ink: u8) -> u8 {
    div255(out as u32 * (255 - mask as u32) + ink as u32 * mask as u32)
}

#[inline]
pub fn muldiv255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    ((t >> 8) + t) >> 8
}

/// An 8-bit image with 1 (L), 3 (RGB) or 4 (RGBA) channels, row-major.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub ch: usize,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}x{}x{})", self.w, self.h, self.ch)
    }
}

impl Image {
    pub fn new(w: i32, h: i32, ch: usize, fill: &[u8]) -> Image {
        let (w, h) = (w.max(0), h.max(0));
        let mut data = Vec::with_capacity(w as usize * h as usize * ch);
        for _ in 0..(w as usize * h as usize) {
            data.extend_from_slice(&fill[..ch]);
        }
        Image { w, h, ch, data }
    }

    pub fn rgb(w: i32, h: i32, c: Rgb) -> Image {
        Image::new(w, h, 3, &c)
    }

    pub fn gray(w: i32, h: i32, v: u8) -> Image {
        Image::new(w, h, 1, &[v])
    }

    pub fn rgba(w: i32, h: i32, c: [u8; 4]) -> Image {
        Image::new(w, h, 4, &c)
    }

    #[inline]
    pub fn idx(&self, x: i32, y: i32) -> usize {
        (y as usize * self.w as usize + x as usize) * self.ch
    }

    /// Pillow crop: pixels outside the image come out zero.
    pub fn crop(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Image {
        let mut out = Image::new(x1 - x0, y1 - y0, self.ch, &[0, 0, 0, 0]);
        self.crop_into(&mut out, x0, y0, x1, y1);
        out
    }

    /// Crop `[x0..x1, y0..y1]` into an existing image buffer, reusing its heap allocation.
    pub fn crop_into(&self, out: &mut Image, x0: i32, y0: i32, x1: i32, y1: i32) {
        let w = (x1 - x0).max(0);
        let h = (y1 - y0).max(0);
        let len = w as usize * h as usize * self.ch;
        out.w = w;
        out.h = h;
        out.ch = self.ch;
        out.data.clear();
        out.data.resize(len, 0);
        for y in 0..out.h {
            let sy = y + y0;
            if sy < 0 || sy >= self.h {
                continue;
            }
            let lo = (-x0).max(0);
            let hi = out.w.min(self.w - x0);
            if lo >= hi {
                continue;
            }
            let s = self.idx(lo + x0, sy);
            let d = out.idx(lo, y);
            let n = (hi - lo) as usize * self.ch;
            out.data[d..d + n].copy_from_slice(&self.data[s..s + n]);
        }
    }

    /// Fill an existing RGB image in place without reallocating.
    pub fn fill_rgb(&mut self, w: i32, h: i32, c: Rgb) {
        let (w, h) = (w.max(0), h.max(0));
        let pixels = w as usize * h as usize;
        self.w = w;
        self.h = h;
        self.ch = 3;
        self.data.resize(pixels * 3, 0);
        for px in self.data.as_chunks_mut::<3>().0 {
            px.copy_from_slice(&c);
        }
    }

    /// Clip a paste of a w×h source at (dx, dy): (dx, dy, sx, sy, w, h) or None.
    fn clip(&self, dx: i32, dy: i32, w: i32, h: i32) -> Option<(i32, i32, i32, i32, i32, i32)> {
        let (mut dx, mut dy, mut w, mut h) = (dx, dy, w, h);
        let (mut sx, mut sy) = (0, 0);
        if dx < 0 {
            w += dx;
            sx = -dx;
            dx = 0;
        }
        if dx + w > self.w {
            w = self.w - dx;
        }
        if dy < 0 {
            h += dy;
            sy = -dy;
            dy = 0;
        }
        if dy + h > self.h {
            h = self.h - dy;
        }
        if w <= 0 || h <= 0 {
            return None;
        }
        Some((dx, dy, sx, sy, w, h))
    }

    /// Image.paste(src, (x, y)): plain copy. Source channels must match (an RGBA source
    /// pasted onto RGB keeps only its color channels, as Pillow's 4-byte RGB does).
    pub fn paste(&mut self, src: &Image, x: i32, y: i32) {
        let Some((dx, dy, sx, sy, w, h)) = self.clip(x, y, src.w, src.h) else {
            return;
        };
        let n = self.ch.min(src.ch);
        for row in 0..h {
            for col in 0..w {
                let d = self.idx(dx + col, dy + row);
                let s = src.idx(sx + col, sy + row);
                self.data[d..d + n].copy_from_slice(&src.data[s..s + n]);
            }
        }
    }

    /// Image.paste(src, (x, y), mask): blend through an L mask, or an RGBA mask's alpha.
    pub fn paste_masked(&mut self, src: &Image, x: i32, y: i32, mask: &Image) {
        let Some((dx, dy, sx, sy, w, h)) = self.clip(x, y, src.w.min(mask.w), src.h.min(mask.h))
        else {
            return;
        };
        let n = self.ch.min(src.ch);
        let a_off = if mask.ch == 4 { 3 } else { 0 };
        for row in 0..h {
            for col in 0..w {
                let a = mask.data[mask.idx(sx + col, sy + row) + a_off];
                let d = self.idx(dx + col, dy + row);
                let s = src.idx(sx + col, sy + row);
                for c in 0..n {
                    self.data[d + c] = blend_px(a, self.data[d + c], src.data[s + c]);
                }
            }
        }
    }

    /// Image.paste(color, (x, y), mask) for an L mask: ImagingFill2 / fill_mask_L.
    pub fn fill_masked(&mut self, ink: &[u8], x: i32, y: i32, mask: &Image) {
        // ImagingFill2 clips like paste but bails early on fully negative offsets
        if x < 0 && mask.w + x <= 0 || y < 0 && mask.h + y <= 0 {
            return;
        }
        let Some((dx, dy, sx, sy, w, h)) = self.clip(x, y, mask.w, mask.h) else {
            return;
        };
        let alpha_channel = self.ch == 4;
        for row in 0..h {
            for col in 0..w {
                let m = mask.data[mask.idx(sx + col, sy + row)];
                let d = self.idx(dx + col, dy + row);
                if self.ch == 1 {
                    self.data[d] = blend_px(m, self.data[d], ink[0]);
                    continue;
                }
                let out_a = if alpha_channel { self.data[d + 3] } else { 0 };
                for c in 0..self.ch {
                    let mut cm = m;
                    if alpha_channel && c != 3 && cm != 0 {
                        // 255 - (255 - m) * (1 - (255 - a) / 255), in integers
                        let k = 1 - (255 - out_a as i32) / 255;
                        cm = (255 - (255 - cm as i32) * k) as u8;
                    }
                    self.data[d + c] = blend_px(cm, self.data[d + c], ink[c]);
                }
            }
        }
    }

    /// Image.paste(color, box): fill a rectangle (x0, y0, x1, y1) exclusive.
    pub fn fill_rect(&mut self, ink: &[u8], x0: i32, y0: i32, x1: i32, y1: i32) {
        let Some((dx, dy, _, _, w, h)) = self.clip(x0, y0, x1 - x0, y1 - y0) else {
            return;
        };
        for row in dy..dy + h {
            for col in dx..dx + w {
                let d = self.idx(col, row);
                self.data[d..d + self.ch].copy_from_slice(&ink[..self.ch]);
            }
        }
    }

    /// Bounding box (x0, y0, x1, y1) of the pixels that differ from `other`, or None.
    pub fn diff_bbox(&self, other: &Image) -> Option<(i32, i32, i32, i32)> {
        if self.w != other.w || self.h != other.h || self.ch != other.ch {
            let w = self.w.max(other.w);
            let h = self.h.max(other.h);
            return (w > 0 && h > 0).then_some((0, 0, w, h));
        }
        let (mut x0, mut y0, mut x1, mut y1) = (self.w, self.h, 0, 0);
        for y in 0..self.h {
            let row = y as usize * self.w as usize * self.ch;
            let len = self.w as usize * self.ch;
            let a = &self.data[row..row + len];
            let b = &other.data[row..row + len];
            if a == b {
                continue;
            }
            for x in 0..self.w {
                let i = x as usize * self.ch;
                if a[i..i + self.ch] != b[i..i + self.ch] {
                    x0 = x0.min(x);
                    x1 = x1.max(x + 1);
                }
            }
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
        }
        (x1 > x0).then_some((x0, y0, x1, y1))
    }

    /// Nearest-neighbour upscale by an integer factor (Pillow NEAREST for exact multiples).
    pub fn upscale(&self, k: i32) -> Image {
        if k <= 0 || self.w <= 0 || self.h <= 0 {
            return Image::new(0, 0, self.ch, &[0, 0, 0, 0]);
        }
        let mut out = Image::new(self.w * k, self.h * k, self.ch, &[0, 0, 0, 0]);
        for y in 0..out.h {
            for x in 0..out.w {
                let s = self.idx(x / k, y / k);
                let d = out.idx(x, y);
                out.data[d..d + self.ch].copy_from_slice(&self.data[s..s + self.ch]);
            }
        }
        out
    }

    pub fn resize(&self, w: i32, h: i32, filter: Filter) -> Image {
        if self.ch == 4 {
            // Pillow resizes RGBA premultiplied (RGBa), then converts back
            let pre = self.map_rgba(|p| {
                let a = p[3] as u32;
                [
                    muldiv255(p[0] as u32, a) as u8,
                    muldiv255(p[1] as u32, a) as u8,
                    muldiv255(p[2] as u32, a) as u8,
                    p[3],
                ]
            });
            let out = resample(&pre, w, h, filter);
            return out.map_rgba(|p| {
                let a = p[3] as u32;
                if a == 255 || a == 0 {
                    p
                } else {
                    let un = |v: u8| ((255 * v as u32) / a).min(255) as u8;
                    [un(p[0]), un(p[1]), un(p[2]), p[3]]
                }
            });
        }
        resample(self, w, h, filter)
    }

    fn map_rgba(&self, f: impl Fn([u8; 4]) -> [u8; 4]) -> Image {
        let mut out = self.clone();
        for p in out.data.as_chunks_mut::<4>().0 {
            let q = f([p[0], p[1], p[2], p[3]]);
            p.copy_from_slice(&q);
        }
        out
    }

    pub fn rotate180(&self) -> Image {
        let mut out = self.clone();
        let n = (self.w * self.h) as usize;
        for i in 0..n {
            let j = n - 1 - i;
            out.data[j * self.ch..(j + 1) * self.ch]
                .copy_from_slice(&self.data[i * self.ch..(i + 1) * self.ch]);
        }
        out
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let mut enc =
            png::Encoder::new(std::io::BufWriter::new(file), self.w as u32, self.h as u32);
        enc.set_color(match self.ch {
            1 => png::ColorType::Grayscale,
            3 => png::ColorType::Rgb,
            _ => png::ColorType::Rgba,
        });
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().map_err(std::io::Error::other)?;
        writer
            .write_image_data(&self.data)
            .map_err(std::io::Error::other)?;
        writer.finish().map_err(std::io::Error::other)?;
        Ok(())
    }

    pub fn from_png_bytes(bytes: &[u8]) -> std::io::Result<Image> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info().map_err(std::io::Error::other)?;
        let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
        buf.truncate(info.buffer_size());
        let (w, h) = (info.width as i32, info.height as i32);
        let data: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf
                .as_chunks::<3>().0.iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buf
                .as_chunks::<2>().0.iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => buf.iter().flat_map(|&v| [v, v, v, 255]).collect(),
            png::ColorType::Indexed => {
                return Err(std::io::Error::other("indexed PNG not expanded"));
            }
        };
        Ok(Image { w, h, ch: 4, data })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Box,
    Lanczos,
}

impl Filter {
    fn support(self) -> f64 {
        match self {
            Filter::Box => 0.5,
            Filter::Lanczos => 3.0,
        }
    }

    fn eval(self, x: f64) -> f64 {
        match self {
            Filter::Box => {
                if x > -0.5 && x <= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Filter::Lanczos => {
                fn sinc(x: f64) -> f64 {
                    if x == 0.0 {
                        return 1.0;
                    }
                    let x = x * std::f64::consts::PI;
                    x.sin() / x
                }
                if (-3.0..3.0).contains(&x) {
                    sinc(x) * sinc(x / 3.0)
                } else {
                    0.0
                }
            }
        }
    }
}

const PRECISION_BITS: i32 = 32 - 8 - 2;

/// Pillow precompute_coeffs + normalize_coeffs_8bpc: (bounds, fixed-point kernels, ksize).
fn coeffs(in_size: i32, out_size: i32, filter: Filter) -> (Vec<(i32, i32)>, Vec<i32>, usize) {
    let in0 = 0.0f32;
    let in1 = in_size as f32;
    let scale = (in1 - in0) as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = filter.support() * filterscale;
    let ksize = support.ceil() as usize * 2 + 1;
    let mut bounds = Vec::with_capacity(out_size as usize);
    let mut kk = vec![0i32; out_size as usize * ksize];
    let inv = 1.0 / filterscale;
    for xx in 0..out_size {
        let center = in0 as f64 + (xx as f64 + 0.5) * scale;
        let mut xmin = (center - support + 0.5) as i32;
        if xmin < 0 {
            xmin = 0;
        }
        let mut xmax = (center + support + 0.5) as i32;
        if xmax > in_size {
            xmax = in_size;
        }
        xmax -= xmin;
        let mut k = vec![0f64; ksize];
        let mut ww = 0.0;
        for (x, slot) in k.iter_mut().take(xmax as usize).enumerate() {
            let w = filter.eval((x as f64 + xmin as f64 - center + 0.5) * inv);
            *slot = w;
            ww += w;
        }
        if ww != 0.0 {
            for v in k.iter_mut().take(xmax as usize) {
                *v /= ww;
            }
        }
        for (i, v) in k.iter().enumerate() {
            let scaled = v * (1 << PRECISION_BITS) as f64;
            kk[xx as usize * ksize + i] = if *v < 0.0 {
                (-0.5 + scaled) as i32
            } else {
                (0.5 + scaled) as i32
            };
        }
        bounds.push((xmin, xmax));
    }
    (bounds, kk, ksize)
}

#[inline]
fn clip8(v: i32) -> u8 {
    (v >> PRECISION_BITS).clamp(0, 255) as u8
}

/// Pillow ImagingResample (two passes: horizontal, then vertical).
fn resample(src: &Image, w: i32, h: i32, filter: Filter) -> Image {
    if w <= 0 || h <= 0 || src.w <= 0 || src.h <= 0 {
        return Image::new(w.max(1), h.max(1), src.ch, &[0, 0, 0, 0]);
    }
    if w == src.w && h == src.h {
        return src.clone();
    }
    let ch = src.ch;
    let (vb, vk, vks) = coeffs(src.h, h, filter);
    let ybox_first = vb[0].0;
    let ybox_last = vb[h as usize - 1].0 + vb[h as usize - 1].1;
    let mut cur;
    let mut vbounds = vb.clone();
    let need_h = w != src.w;
    let need_v = h != src.h;
    if need_h {
        let (hb, hk, hks) = coeffs(src.w, w, filter);
        for b in vbounds.iter_mut() {
            b.0 -= ybox_first;
        }
        let rows = ybox_last - ybox_first;
        let mut tmp = Image::new(w, rows, ch, &[0, 0, 0, 0]);
        for yy in 0..rows {
            for xx in 0..w {
                let (xmin, xmax) = hb[xx as usize];
                let k = &hk[xx as usize * hks..];
                for c in 0..ch {
                    let mut ss = 1i32 << (PRECISION_BITS - 1);
                    for x in 0..xmax {
                        ss = ss.wrapping_add(
                            src.data[src.idx(x + xmin, yy + ybox_first) + c] as i32 * k[x as usize],
                        );
                    }
                    let d = tmp.idx(xx, yy);
                    tmp.data[d + c] = clip8(ss);
                }
            }
        }
        cur = tmp;
    } else {
        cur = src.clone();
    }
    if need_v {
        let mut out = Image::new(cur.w, h, ch, &[0, 0, 0, 0]);
        for yy in 0..h {
            let (ymin, ymax) = vbounds[yy as usize];
            let k = &vk[yy as usize * vks..];
            for xx in 0..cur.w {
                for c in 0..ch {
                    let mut ss = 1i32 << (PRECISION_BITS - 1);
                    for y in 0..ymax {
                        ss = ss.wrapping_add(
                            cur.data[cur.idx(xx, y + ymin) + c] as i32 * k[y as usize],
                        );
                    }
                    let d = out.idx(xx, yy);
                    out.data[d + c] = clip8(ss);
                }
            }
        }
        cur = out;
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn div255_muldiv255_and_blend_px_are_exact_across_all_byte_pairs() {
        for a in 0..=255u32 {
            for b in 0..=255u32 {
                let p = a * b;
                let expected = (p + 127) / 255;
                assert_eq!(div255(p) as u32, expected);
                assert_eq!(muldiv255(a, b), expected);
            }
        }
        assert_eq!(blend_px(0, 10, 200), 10);
        assert_eq!(blend_px(255, 10, 200), 200);
        assert_eq!(blend_px(128, 0, 255), 128);
    }

    #[test]
    fn crop_paste_fill_and_diff_bbox_handle_out_of_bounds_and_mismatched_sizes() {
        let mut a = Image::rgb(6, 6, [10, 20, 30]);
        let b = a.clone();
        assert_eq!(a.diff_bbox(&b), None);

        a.fill_rect(&[90, 80, 70], -1, 1, 3, 4);
        assert_eq!(a.diff_bbox(&b), Some((0, 1, 3, 4)));

        let mut cropped = Image::rgb(1, 1, [0, 0, 0]);
        a.crop_into(&mut cropped, -1, -1, 3, 3);
        assert_eq!((cropped.w, cropped.h), (4, 4));
        assert_eq!(&cropped.data[..3], &[0, 0, 0]);
        assert_eq!(&cropped.data[(2 * 4 + 1) * 3..(2 * 4 + 2) * 3], &[90, 80, 70]);

        let small = Image::rgb(4, 4, [0, 0, 0]);
        assert_eq!(a.diff_bbox(&small), Some((0, 0, 6, 6)));

        let src = Image::rgb(5, 5, [50, 60, 70]);
        let mask = Image::gray(2, 2, 255);
        a.paste_masked(&src, 4, 4, &mask);

        // RGBA-on-RGBA paste_masked blends alpha once rather than double-blending channel 3.
        let mut dst_rgba = Image::rgba(2, 2, [0, 0, 0, 0]);
        let src_rgba = Image::rgba(2, 2, [100, 100, 100, 200]);
        let half_mask = Image::gray(2, 2, 128);
        dst_rgba.paste_masked(&src_rgba, 0, 0, &half_mask);
        assert_eq!(dst_rgba.data[3], blend_px(128, 0, 200));

        assert_eq!(a.upscale(0).w, 0);
        assert_eq!(a.upscale(2).w, 12);
    }

    #[test]
    fn resize_rotate180_and_png_roundtrip() {
        let mut im = Image::rgba(4, 4, [12, 34, 56, 200]);
        im.fill_rect(&[200, 100, 50, 255], 0, 0, 2, 2);
        assert_eq!(im.rotate180().rotate180().data, im.data);

        for filter in [Filter::Box, Filter::Lanczos] {
            let uniform = Image::rgba(8, 8, [40, 80, 120, 180]).resize(3, 5, filter);
            assert_eq!((uniform.w, uniform.h), (3, 5));
            assert_eq!(uniform.data[3], 180);
            for (got, want) in uniform.data[..3].iter().zip([40, 80, 120]) {
                assert!((*got as i32 - want).abs() <= 1, "got={got} want={want}");
            }
            let up = Image::rgb(2, 2, [77, 88, 99]).resize(6, 6, filter);
            assert_eq!(&up.data[..3], &[77, 88, 99]);
        }

        let dir = std::env::temp_dir().join(format!("turzx_img_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (sample, expected_rgba) in [
            (
                Image::gray(3, 2, 123),
                [123, 123, 123, 255].repeat(6),
            ),
            (
                Image::rgb(3, 2, [10, 20, 30]),
                [10, 20, 30, 255].repeat(6),
            ),
            (im.clone(), im.data),
        ] {
            let p = dir.join("out.png");
            sample.save_png(&p).unwrap();
            let raw = std::fs::read(&p).unwrap();
            let decoded = Image::from_png_bytes(&raw).unwrap();
            assert_eq!((decoded.w, decoded.h, decoded.ch), (sample.w, sample.h, 4));
            assert_eq!(decoded.data, expected_rgba);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
