//! A picture whose pixels one can read and change, and what shines through it.

use std::mem::zeroed;
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiAlphaBlend,
    GdiFlush, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
};

use super::to_pixels;
use crate::config::Color;
use crate::geom::{Rect, Vec2};

/// How a picture with 32 bits for each pixel is stored, with the first line at the top.
pub fn info(w: i32, h: i32) -> BITMAPINFO {
    // SAFETY: a structure of numbers may be all zeros.
    let mut info: BITMAPINFO = unsafe { zeroed() };
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
    (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
    info
}

/// Its pixels have blue first and how opaque they are last. The colours are only as bright as that.
pub struct Sheet {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    pixels: *mut u32,
    size: [i32; 2],
}

impl Sheet {
    /// Nothing if Windows has no room for it.
    pub fn new(like: HDC, size: Vec2) -> Option<Self> {
        let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
        if w < 1 || h < 1 {
            return None;
        }
        let (info, mut pixels) = (info(w, h), null_mut());
        // SAFETY: Windows reads the structure, and writes to a pointer that is ours.
        let bitmap = unsafe {
            CreateDIBSection(
                like,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut pixels,
                null_mut(),
                0,
            )
        };
        if bitmap.is_null() || pixels.is_null() {
            return None;
        }
        // SAFETY: both are ours, and go away together with this.
        let (dc, before) = unsafe {
            let dc = CreateCompatibleDC(like);
            (dc, SelectObject(dc, bitmap))
        };
        Some(Self {
            dc,
            bitmap,
            before,
            pixels: pixels.cast(),
            size: [w, h],
        })
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        let [w, h] = self.size;
        // SAFETY: there are as many as that for as long as the bitmap is there, and nobody else
        // has them. Windows has finished everything that it is to draw.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, (w * h) as usize)
        }
    }

    /// Puts it in place of what is there, with how opaque it is.
    fn copy_to(&self, dc: HDC) {
        let [w, h] = self.size;
        // SAFETY: both are there, and the rest are numbers.
        unsafe { BitBlt(dc, 0, 0, w, h, self.dc, 0, 0, SRCCOPY) };
    }

    /// Puts it in front of what is there.
    pub fn lay_on(&self, dc: HDC, corner: Vec2) {
        let [x, y, w, h] = to_pixels(Rect::new(
            corner.x,
            corner.y,
            self.size[0].into(),
            self.size[1].into(),
        ));
        let how = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: u8::MAX,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: as above.
        unsafe { GdiAlphaBlend(dc, x, y, w, h, self.dc, 0, 0, w, h, how) };
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: all of these are ours, and go away in the right order.
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

const BLACK: Color = Color([0; 3]);
const WHITE: Color = Color([u8::MAX; 3]);

/// Paints something that one can see through. GDI does not know how opaque anything is, so it draws
/// it twice, in front of black and in front of white. Whatever is the same both times is opaque.
pub fn paint_glass(dc: HDC, size: Vec2, draw: impl Fn(HDC, Color)) {
    let sheets = (Sheet::new(dc, size), Sheet::new(dc, size));
    let (Some(mut dark), Some(mut light)) = sheets else {
        return;
    };
    draw(dark.dc(), BLACK);
    draw(light.dc(), WHITE);
    let pairs = dark.pixels().iter_mut().zip(light.pixels());
    pairs.for_each(|(dark, light)| *dark = glass(*dark, *light));
    dark.copy_to(dc);
}

/// The pixel that looks like this in front of black and like that in front of white.
fn glass(on_black: u32, on_white: u32) -> u32 {
    let (dark, light) = (on_black.to_le_bytes(), on_white.to_le_bytes());
    let shines_through = (0..3).map(|i| light[i].saturating_sub(dark[i])).min();
    let opacity = u8::MAX - shines_through.unwrap_or(0);
    let [b, g, r, _] = dark;
    u32::from_le_bytes([b, g, r, opacity])
}

#[cfg(test)]
mod tests {
    use super::super::panel;
    use super::*;
    use crate::geom::vec2;
    use crate::win32::color_ref;

    #[test]
    fn a_pixel_is_as_opaque_as_it_hides_what_is_behind_it() {
        assert_eq!(glass(0x00_12_34_56, 0x00_12_34_56), 0xff_12_34_56);
        assert_eq!(glass(0x00_00_00_00, 0x00_ff_ff_ff), 0x00_00_00_00);
        // Half of a red one.
        assert_eq!(glass(0x00_80_00_00, 0x00_ff_7f_7f), 0x80_80_00_00);
    }

    #[test]
    fn one_picture_lies_on_another_one() {
        let size = vec2(3.0, 1.0);
        let pixels = panel::picture(size, |dc| {
            panel::fill(dc, Rect::from_min_size(Vec2::ZERO, size), WHITE);
            let mut sheet = Sheet::new(dc, size).unwrap();
            sheet
                .pixels()
                .copy_from_slice(&[0, 0xff_ff_00_00, 0x80_00_00_00]);
            sheet.lay_on(dc, Vec2::ZERO);
        });
        let expected = [WHITE, Color([255, 0, 0]), Color([127; 3])];
        assert_eq!(pixels, expected.map(color_ref));
        // One without any pixels is none.
        panel::picture(size, |dc| {
            assert!(Sheet::new(dc, Vec2::ZERO).is_none());
        });
    }

    #[test]
    fn what_is_painted_as_glass_knows_how_opaque_it_is() {
        let size = vec2(4.0, 1.0);
        panel::picture(size, |dc| {
            let mut target = Sheet::new(dc, size).unwrap();
            paint_glass(target.dc(), size, |dc, behind| {
                panel::fill(dc, Rect::from_min_size(Vec2::ZERO, size), behind);
                panel::fill(dc, Rect::new(1.0, 0.0, 2.0, 1.0), BLACK);
            });
            assert_eq!(target.pixels(), [0, 0xff_00_00_00, 0xff_00_00_00, 0]);
        });
    }
}
