//! Text layout and rendering with FreeType and libraqm, following Pillow's
//! `_imagingft.c` step for step (layout through raqm/HarfBuzz, 26.6 pen positions,
//! hinted glyphs at whole-pixel origins), so text lands on the same pixels as the
//! Python renderer did.

use std::ffi::CString;
use std::os::raw::{c_int, c_void};
use std::sync::{Mutex, OnceLock};

use freetype_sys as ft;

use crate::img::Image;

#[repr(C)]
#[derive(Clone, Copy)]
struct RaqmGlyph {
    index: u32,
    x_advance: c_int,
    y_advance: c_int,
    x_offset: c_int,
    y_offset: c_int,
    cluster: u32,
    ftface: ft::FT_Face,
}

#[link(name = "raqm")]
unsafe extern "C" {
    fn raqm_create() -> *mut c_void;
    fn raqm_destroy(rq: *mut c_void);
    fn raqm_set_text(rq: *mut c_void, text: *const u32, len: usize) -> bool;
    fn raqm_set_par_direction(rq: *mut c_void, dir: c_int) -> bool;
    fn raqm_set_freetype_face(rq: *mut c_void, face: ft::FT_Face) -> bool;
    fn raqm_layout(rq: *mut c_void) -> bool;
    fn raqm_get_glyphs(rq: *mut c_void, length: *mut usize) -> *mut RaqmGlyph;
}

struct Library(ft::FT_Library);
unsafe impl Send for Library {}

/// FreeType faces are not thread-safe; every text operation holds this lock.
static FT: OnceLock<Mutex<Library>> = OnceLock::new();

fn ft_lock() -> std::sync::MutexGuard<'static, Library> {
    FT.get_or_init(|| {
        let mut lib = std::ptr::null_mut();
        let err = unsafe { ft::FT_Init_FreeType(&mut lib) };
        assert!(err == 0, "FreeType init failed ({err})");
        Mutex::new(Library(lib))
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug)]
struct Glyph {
    index: u32,
    x_advance: i64,
    x_offset: i64,
    y_offset: i64,
}

#[inline]
fn pixel(x: i64) -> i64 {
    ((x + 32) & -64) >> 6
}

/// A font file at one pixel size. `layout_size` is the size layouts asked for, before
/// the font scale (see theme::font).
pub struct Font {
    face: ft::FT_Face,
    pub size: i32,
    pub layout_size: f64,
}

unsafe impl Send for Font {}
unsafe impl Sync for Font {}

impl Drop for Font {
    fn drop(&mut self) {
        if !self.face.is_null() {
            let _lock = ft_lock();
            unsafe {
                ft::FT_Done_Face(self.face);
            }
            self.face = std::ptr::null_mut();
        }
    }
}

impl Font {
    pub fn open(path: &str, size: i32, layout_size: f64) -> Result<Font, String> {
        let _lock = ft_lock();
        let lib = _lock.0;
        let cpath = CString::new(path).map_err(|e| e.to_string())?;
        let mut face = std::ptr::null_mut();
        let err = unsafe { ft::FT_New_Face(lib, cpath.as_ptr(), 0, &mut face) };
        if err != 0 {
            return Err(format!("cannot open font {path} (FreeType error {err})"));
        }
        // FT_Request_Size with a nominal request, as Pillow's getfont does
        let width = (size as f32 * 64.0) as ft::FT_Long;
        let mut req = ft::FT_Size_RequestRec {
            size_request_type: ft::FT_SIZE_REQUEST_TYPE_NOMINAL,
            width,
            height: width,
            horiResolution: 0,
            vertResolution: 0,
        };
        let err = unsafe { ft::FT_Request_Size(face, &mut req) };
        if err != 0 {
            unsafe { ft::FT_Done_Face(face) };
            return Err(format!(
                "cannot size font {path} to {size} px (FreeType error {err})"
            ));
        }
        Ok(Font {
            face,
            size,
            layout_size,
        })
    }

    fn ascender(&self) -> i64 {
        unsafe { (*(*self.face).size).metrics.ascender }
    }

    /// Glyphs and positions from raqm (HarfBuzz shaping, bidi), in 26.6 units.
    fn layout(&self, text: &str) -> Vec<Glyph> {
        let chars: Vec<u32> = text.chars().map(|c| c as u32).collect();
        if chars.is_empty() {
            return Vec::new();
        }
        unsafe {
            let rq = raqm_create();
            if rq.is_null() {
                return Vec::new();
            }
            let mut out = Vec::new();
            if raqm_set_text(rq, chars.as_ptr(), chars.len())
                && raqm_set_par_direction(rq, 0)
                && raqm_set_freetype_face(rq, self.face)
                && raqm_layout(rq)
            {
                let mut count = 0usize;
                let glyphs = raqm_get_glyphs(rq, &mut count);
                if !glyphs.is_null() {
                    for g in std::slice::from_raw_parts(glyphs, count) {
                        out.push(Glyph {
                            index: g.index,
                            x_advance: g.x_advance as i64,
                            x_offset: g.x_offset as i64,
                            y_offset: g.y_offset as i64,
                        });
                    }
                }
            }
            raqm_destroy(rq);
            out
        }
    }

    /// Advance width in pixels, with 1/64 precision (Pillow getlength).
    pub fn length(&self, text: &str) -> f64 {
        let _lock = ft_lock();
        self.layout(text).iter().map(|g| g.x_advance).sum::<i64>() as f64 / 64.0
    }

    /// (width, height, x_offset, y_offset) for anchor "la" (bounding_box_and_anchors).
    fn bounds(&self, glyphs: &[Glyph]) -> (i64, i64, i64, i64) {
        let (mut position, mut x_min, mut x_max, mut y_min, mut y_max) =
            (0i64, 0i64, 0i64, 0i64, 0i64);
        for g in glyphs {
            let px = pixel(position + g.x_offset);
            let py = pixel(g.y_offset);
            position += g.x_advance;
            let advanced = pixel(position);
            if advanced > x_max {
                x_max = advanced;
            }
            unsafe {
                if ft::FT_Load_Glyph(self.face, g.index, ft::FT_LOAD_DEFAULT) != 0 {
                    continue;
                }
                let mut glyph = std::ptr::null_mut();
                if ft::FT_Get_Glyph((*self.face).glyph, &mut glyph) != 0 {
                    continue;
                }
                let mut bbox = ft::FT_BBox {
                    xMin: 0,
                    yMin: 0,
                    xMax: 0,
                    yMax: 0,
                };
                ft::FT_Glyph_Get_CBox(glyph, ft::FT_GLYPH_BBOX_PIXELS as _, &mut bbox);
                ft::FT_Done_Glyph(glyph);
                x_max = x_max.max(bbox.xMax + px);
                x_min = x_min.min(bbox.xMin + px);
                y_max = y_max.max(bbox.yMax + py);
                y_min = y_min.min(bbox.yMin + py);
            }
        }
        let y_anchor = if glyphs.is_empty() {
            0
        } else {
            pixel(self.ascender())
        };
        (x_max - x_min, y_max - y_min, x_min, y_anchor - y_max)
    }

    /// Ink box (left, top, right, bottom) relative to the drawing origin (Pillow getbbox).
    pub fn bbox(&self, text: &str) -> (f64, f64, f64, f64) {
        let _lock = ft_lock();
        let glyphs = self.layout(text);
        let (w, h, xo, yo) = self.bounds(&glyphs);
        (xo as f64, yo as f64, (xo + w) as f64, (yo + h) as f64)
    }

    /// The text's coverage mask and its offset from the drawing origin (Pillow getmask2
    /// with a fractional `start`).
    pub fn render(&self, text: &str, start: (f32, f32)) -> (Image, (i32, i32)) {
        let _lock = ft_lock();
        let glyphs = self.layout(text);
        let (mut width, mut height, x_offset, y_offset) = self.bounds(&glyphs);
        width += (0.0f32 * 2.0 + start.0).ceil() as i64;
        height += (0.0f32 * 2.0 + start.1).ceil() as i64;
        let mut im = Image::gray(width as i32, height as i32, 0);
        let offset = (x_offset as i32, y_offset as i32);
        if glyphs.is_empty() || width == 0 || height == 0 {
            return (im, offset);
        }
        unsafe {
            let face = self.face;
            // x_min / y_max of the rendered bitmaps, to place the pen
            let (mut x, mut y, mut x_min, mut y_max) = (0i64, 0i64, 0i64, 0i64);
            for g in &glyphs {
                let px = pixel(x + g.x_offset);
                let py = pixel(y + g.y_offset);
                if ft::FT_Load_Glyph(face, g.index, ft::FT_LOAD_DEFAULT | ft::FT_LOAD_RENDER) != 0 {
                    return (im, offset);
                }
                let slot = (*face).glyph;
                y_max = y_max.max((*slot).bitmap_top as i64 + py);
                x_min = x_min.min((*slot).bitmap_left as i64 + px);
                x += g.x_advance;
            }
            let _ = &mut y;
            x = ((-(x_min as f32) + 0.0 + start.0) * 64.0).round() as i64;
            y = ((-(y_max as f32) + (-0.0) - start.1) * 64.0).round() as i64;
            for g in &glyphs {
                let px = pixel(x + g.x_offset);
                let py = pixel(y + g.y_offset);
                if ft::FT_Load_Glyph(face, g.index, ft::FT_LOAD_DEFAULT | ft::FT_LOAD_RENDER) != 0 {
                    break;
                }
                let slot = (*face).glyph;
                let bitmap = &(*slot).bitmap;
                let xx = px + (*slot).bitmap_left as i64;
                let mut yy = -(py + (*slot).bitmap_top as i64);
                if !bitmap.buffer.is_null()
                    && bitmap.pixel_mode as u32 == ft::FT_PIXEL_MODE_GRAY
                {
                    let mut x0 = 0i64;
                    let mut x1 = bitmap.width as i64;
                    if xx < 0 {
                        x0 = -xx;
                    }
                    if xx + x1 > im.w as i64 {
                        x1 = im.w as i64 - xx;
                    }
                    let mut source = bitmap.buffer as *const u8;
                    for _ in 0..bitmap.rows {
                        if yy >= 0 && yy < im.h as i64 {
                            let row = (yy as usize) * im.w as usize;
                            for k in x0..x1 {
                                let src = *source.offset(k as isize) as u32;
                                if src > 0 {
                                    let t = &mut im.data[row + (xx + k) as usize];
                                    *t = if *t > 0 {
                                        (src + crate::img::muldiv255(*t as u32, 255 - src)).min(255)
                                            as u8
                                    } else {
                                        src as u8
                                    };
                                }
                            }
                        }
                        source = source.offset(bitmap.pitch as isize);
                        yy += 1;
                    }
                }
                x += g.x_advance;
            }
        }
        (im, offset)
    }
}
