//! Pictures from files. GDI+ reads and draws them. It is a part of Windows and knows the usual
//! kinds, whatever the file is called.

use std::path::Path;
use std::ptr::null_mut;

use anyhow::{Result, ensure};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::{
    CombineModeReplace, GdipBitmapSetResolution, GdipCreateBitmapFromFile, GdipCreateFromHDC,
    GdipCreateImageAttributes, GdipCreateTexture, GdipDeleteBrush, GdipDeleteGraphics,
    GdipDisposeImage, GdipDisposeImageAttributes, GdipDrawImageRectRect, GdipFillRectangleI,
    GdipGetDpiX, GdipGetDpiY, GdipGetImageHeight, GdipGetImageWidth, GdipSetClipRectI,
    GdipSetImageAttributesWrapMode, GdipSetInterpolationMode, GdipSetPixelOffsetMode,
    GdipTranslateTextureTransform, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpBitmap,
    GpBrush, GpGraphics, GpImageAttributes, GpTexture, InterpolationModeHighQualityBicubic,
    MatrixOrderPrepend, Ok as DONE, PixelOffsetModeHalf, Status, UnitPixel, WrapModeTile,
    WrapModeTileFlipXY,
};

use super::{to_pixels, wide};
use crate::geom::{Rect, Vec2, vec2};

fn check(status: Status, what: &str) -> Result<()> {
    ensure!(status == DONE, "{what}: GDI+ says {status}");
    Ok(())
}

/// GDI+ wants to know who uses it, and for how long.
struct Library(usize);

impl Library {
    fn new() -> Result<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0;
        // SAFETY: GDI+ writes to a number that is ours, and needs no more room if it may have a
        // thread of its own.
        check(
            unsafe { GdiplusStartup(&raw mut token, &raw const input, null_mut()) },
            "it does not start",
        )?;
        Ok(Self(token))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: all that belongs to it is gone by now.
        unsafe { GdiplusShutdown(self.0) };
    }
}

/// A picture. Its file is in use as long as this is there.
pub struct Image {
    bitmap: *mut GpBitmap,
    size: Vec2,
    // Goes last.
    _library: Library,
}

impl Image {
    pub fn open(path: &Path) -> Result<Self> {
        let library = Library::new()?;
        let (path, mut bitmap) = (wide(path), null_mut());
        // SAFETY: the path ends with a zero, and GDI+ writes to a pointer that is ours.
        let status = unsafe { GdipCreateBitmapFromFile(path.as_ptr(), &raw mut bitmap) };
        check(status, "it is no picture")?;
        // From here on it goes away with this, whatever happens.
        let mut image = Self {
            bitmap,
            size: Vec2::ZERO,
            _library: library,
        };
        let (mut w, mut h) = (0, 0);
        // SAFETY: the picture is there, and both numbers are ours.
        unsafe {
            check(GdipGetImageWidth(bitmap.cast(), &raw mut w), "its width")?;
            check(GdipGetImageHeight(bitmap.cast(), &raw mut h), "its height")?;
        }
        ensure!(w > 0 && h > 0, "it is empty");
        image.size = vec2(w.into(), h.into());
        Ok(image)
    }

    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// As large as `place`, but only what is within `bounds`.
    pub fn draw(&self, dc: HDC, place: Rect, bounds: Rect) -> Result<()> {
        let (canvas, edges) = (Canvas::new(dc, bounds)?, Edges::new()?);
        let [x, y, w, h] = [place.x, place.y, place.w, place.h].map(|value| value as f32);
        let (whole_w, whole_h) = (self.size.x as f32, self.size.y as f32);
        // SAFETY: all of these are there, and the rest are numbers. Nobody has to be called back.
        let status = unsafe {
            GdipDrawImageRectRect(
                canvas.0,
                self.bitmap.cast(),
                x,
                y,
                w,
                h,
                0.0,
                0.0,
                whole_w,
                whole_h,
                UnitPixel,
                edges.0,
                0,
                null_mut(),
            )
        };
        check(status, "it does not draw")
    }

    /// As large as it is, again and again, with one of them at `corner`.
    pub fn tile(&self, dc: HDC, corner: Vec2, bounds: Rect) -> Result<()> {
        let canvas = Canvas::new(dc, bounds)?;
        let tiles = Tiles::new(self, &canvas)?;
        let [x, y, w, h] = to_pixels(bounds);
        // SAFETY: both are there, and the rest are numbers.
        unsafe {
            let (dx, dy) = (corner.x as f32, corner.y as f32);
            let status = GdipTranslateTextureTransform(tiles.0, dx, dy, MatrixOrderPrepend);
            check(status, "it does not move")?;
            let status = GdipFillRectangleI(canvas.0, tiles.0.cast(), x, y, w, h);
            check(status, "it does not draw")
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nobody uses it any more.
        unsafe { GdipDisposeImage(self.bitmap.cast()) };
    }
}

/// Draws on a device context.
struct Canvas(*mut GpGraphics);

impl Canvas {
    /// Only within `bounds`.
    fn new(dc: HDC, bounds: Rect) -> Result<Self> {
        let mut graphics = null_mut();
        // SAFETY: GDI+ checks the device context, and writes to a pointer that is ours.
        let status = unsafe { GdipCreateFromHDC(dc, &raw mut graphics) };
        check(status, "it cannot draw there")?;
        let canvas = Self(graphics);
        let [x, y, w, h] = to_pixels(bounds);
        // SAFETY: it is there, and the rest are numbers.
        unsafe {
            let status = GdipSetClipRectI(graphics, x, y, w, h, CombineModeReplace);
            check(status, "its bounds")?;
            let status = GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            check(status, "how it gets larger and smaller")?;
            // Otherwise everything would be half a pixel too far to the top left.
            let status = GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            check(status, "where its pixels are")?;
        }
        Ok(canvas)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nobody uses it any more.
        unsafe { GdipDeleteGraphics(self.0) };
    }
}

/// Has a picture go on beyond its edges. Otherwise they would be a mixture with nothing at all.
struct Edges(*mut GpImageAttributes);

impl Edges {
    fn new() -> Result<Self> {
        let mut attributes = null_mut();
        // SAFETY: GDI+ writes to a pointer that is ours.
        let status = unsafe { GdipCreateImageAttributes(&raw mut attributes) };
        check(status, "how to draw")?;
        let edges = Self(attributes);
        // SAFETY: it is there, and the rest are numbers.
        let status =
            unsafe { GdipSetImageAttributesWrapMode(attributes, WrapModeTileFlipXY, 0, 0) };
        check(status, "its edges")?;
        Ok(edges)
    }
}

impl Drop for Edges {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nobody uses it any more.
        unsafe { GdipDisposeImageAttributes(self.0) };
    }
}

/// Fills something with copies of a picture.
struct Tiles(*mut GpTexture);

impl Tiles {
    fn new(image: &Image, canvas: &Canvas) -> Result<Self> {
        let (mut x, mut y, mut texture) = (0.0, 0.0, null_mut());
        // SAFETY: both are there, and GDI+ writes to numbers and a pointer that are ours.
        unsafe {
            // Pictures say how many pixels an inch has, and GDI+ would have them larger or smaller.
            check(GdipGetDpiX(canvas.0, &raw mut x), "its scale")?;
            check(GdipGetDpiY(canvas.0, &raw mut y), "its scale")?;
            check(GdipBitmapSetResolution(image.bitmap, x, y), "its scale")?;
            let status = GdipCreateTexture(image.bitmap.cast(), WrapModeTile, &raw mut texture);
            check(status, "there are no copies of it")?;
        }
        Ok(Self(texture))
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nobody uses it any more.
        unsafe { GdipDeleteBrush(self.0.cast::<GpBrush>()) };
    }
}
