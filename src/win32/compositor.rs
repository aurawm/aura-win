//! What the compositor of Windows can do on its own.
//!
//! It puts the pictures of the screen together, and it knows how things move: it only has to hear
//! once where they go, and then it moves them in every single picture, whatever this program and
//! all others do meanwhile. Nothing of what one tells it can be seen before the next
//! [`Compositor::commit`], and then there is all of it at once.

use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::HWND as Window;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCOMPOSITION_BORDER_MODE_SOFT,
    DCompositionCreateDevice3, IDCompositionAnimation, IDCompositionClip,
    IDCompositionDesktopDevice, IDCompositionScaleTransform, IDCompositionTarget,
    IDCompositionVisual, IDCompositionVisual3,
};
use windows::core::{IUnknown, Interface, Result as WindowsResult};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmUnregisterThumbnail,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
use windows_sys::core::w;

use super::canvas::OPAQUE;
use super::clock::ticks;
use crate::curve::Curve;
use crate::geom::{Rect, Vec2};

/// `DwmpCreateSharedThumbnailVisual` has no name in the library, only this number.
const SHARED_PICTURE: usize = 147;
/// The kind of picture that Windows itself uses for Alt+Tab.
const KIND: u32 = 2;

type MakePicture = unsafe extern "system" fn(
    on: HWND,
    of: HWND,
    kind: u32,
    how: *const DWM_THUMBNAIL_PROPERTIES,
    device: *mut c_void,
    visual: *mut *mut c_void,
    id: *mut isize,
) -> i32;

/// Asks Windows for it, because it is not in the list of what programs can count on.
fn picture_maker() -> Option<MakePicture> {
    // SAFETY: the name ends with a zero, and this part of Windows never goes away. The function
    // has had this form since Windows 10. Other programs use it as well.
    unsafe {
        let library = GetModuleHandleW(w!("dwmapi.dll"));
        let function = GetProcAddress(library, SHARED_PICTURE as *const u8)?;
        Some(transmute::<unsafe extern "system" fn() -> isize, MakePicture>(function))
    }
}

/// The number of the process that is the compositor now. If that ends, Windows starts another one.
/// 0 where nobody can tell, such as on a desktop that nobody sees.
pub fn current_process() -> u32 {
    let mut process = 0;
    // SAFETY: the name ends with a zero, and Windows checks the handle and writes to a number that
    // is ours.
    unsafe { GetWindowThreadProcessId(FindWindowW(w!("Dwm"), null()), &raw mut process) };
    process
}

pub struct Compositor {
    device: IDCompositionDesktopDevice,
    make_picture: MakePicture,
    process: u32,
}

impl Compositor {
    pub fn new() -> Result<Self> {
        let make_picture = picture_maker().context("Windows has no shared pictures")?;
        // SAFETY: nothing is to be drawn, so there is no need for a graphics card.
        let device = unsafe { DCompositionCreateDevice3(None::<&IUnknown>) };
        Ok(Self {
            device: device.context("there is no compositor")?,
            make_picture,
            process: current_process(),
        })
    }

    /// Whether it still is the one that puts the pictures of the screen together.
    pub fn is_current(&self) -> bool {
        self.process == current_process()
    }

    /// Has the compositor show everything as it has been told, from its next picture on.
    pub fn commit(&self) -> Result<()> {
        // SAFETY: all objects belong to this thread.
        unsafe { self.device.Commit() }.context("the compositor does not take it")
    }

    pub fn visual(&self) -> Result<Visual> {
        // SAFETY: as above.
        let visual = unsafe { self.device.CreateVisual()?.cast()? };
        Ok(Visual {
            visual,
            scale: None,
        })
    }

    /// Everything on a window that belongs to this thread. It goes away with this.
    pub fn root(&self, window: HWND) -> Result<Root> {
        let visual = self.visual()?;
        // SAFETY: as above, and Windows checks the handle.
        let target = unsafe {
            let target = self.device.CreateTargetForHwnd(Window(window), true)?;
            target.SetRoot(&visual.visual)?;
            // Everything that is on its way is between two pixels most of the time.
            let all = &visual.visual;
            all.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            all.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            target
        };
        Ok(Root {
            _target: target,
            visual,
        })
    }

    /// A live picture of a window. It always has this size, whatever size the window has.
    pub fn picture(&self, on: HWND, of: HWND, size: Vec2) -> Result<Picture> {
        let how = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_OPACITY
                | DWM_TNP_VISIBLE
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: size.x.round() as i32,
                bottom: size.y.round() as i32,
            },
            opacity: OPAQUE,
            fVisible: 1,
            ..Default::default()
        };
        let (mut visual, mut id) = (null_mut(), 0);
        let device = self.device.as_raw();
        // SAFETY: Windows checks both handles, and writes to a pointer and a number that are ours.
        // What it writes there is an object that belongs to whoever has asked for it.
        let visual = unsafe {
            let make = self.make_picture;
            let result = make(
                on,
                of,
                KIND,
                &raw const how,
                device,
                &raw mut visual,
                &raw mut id,
            );
            if result != 0 || visual.is_null() {
                bail!("Windows does not show this window: {result:#x}");
            }
            IUnknown::from_raw(visual)
        };
        // From here on it goes away with this, whatever happens.
        let mut picture = Picture { visual: None, id };
        picture.visual = Some(visual.cast()?);
        Ok(picture)
    }

    /// Has the compositor follow a curve, or says once what it is.
    fn follow(
        &self,
        curve: &Curve,
        follow: impl FnOnce(&IDCompositionAnimation) -> WindowsResult<()>,
        rest: impl FnOnce(f32) -> WindowsResult<()>,
    ) -> Result<()> {
        if curve.is_resting() {
            return Ok(rest(curve.last as f32)?);
        }
        // SAFETY: as above.
        unsafe {
            let animation = self.device.CreateAnimation()?;
            animation.SetAbsoluteBeginTime(ticks(curve.since))?;
            for piece in &curve.pieces {
                let [a, b, c, d] = piece.factors.map(|factor| factor as f32);
                animation.AddCubic(piece.start, a, b, c, d)?;
            }
            animation.End(curve.time, curve.last as f32)?;
            Ok(follow(&animation)?)
        }
    }
}

/// A live picture, for as long as this is there.
pub struct Picture {
    visual: Option<IDCompositionVisual>,
    id: isize,
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.visual = None;
        // SAFETY: nobody uses it after this.
        unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

pub struct Root {
    _target: IDCompositionTarget,
    pub visual: Visual,
}

/// Something that has a place, a size and others on it. All of that goes along with it.
pub struct Visual {
    visual: IDCompositionVisual3,
    scale: Option<IDCompositionScaleTransform>,
}

impl Visual {
    /// Puts something in front of everything that is on this already.
    pub fn add(&self, other: &Self) -> Result<()> {
        self.put(&other.visual)
    }

    pub fn add_picture(&self, picture: &Picture) -> Result<()> {
        picture
            .visual
            .as_ref()
            .map_or(Ok(()), |visual| self.put(visual))
    }

    fn put(&self, other: &IDCompositionVisual) -> Result<()> {
        // SAFETY: all objects belong to this thread. Behind none of them means in front of all.
        unsafe {
            self.visual
                .AddVisual(other, false, None::<&IDCompositionVisual>)?;
        }
        Ok(())
    }

    /// Takes everything off that is on this.
    pub fn clear(&self) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.visual.RemoveAllVisuals()? };
        Ok(())
    }

    pub fn place(&self, by: &Compositor, x: &Curve, y: &Curve) -> Result<()> {
        let visual = &self.visual;
        // SAFETY: as above.
        unsafe {
            by.follow(x, |it| visual.SetOffsetX(it), |it| visual.SetOffsetX2(it))?;
            by.follow(y, |it| visual.SetOffsetY(it), |it| visual.SetOffsetY2(it))
        }
    }

    /// How many times as large it is to be.
    pub fn stretch(&mut self, by: &Compositor, x: &Curve, y: &Curve) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            if self.scale.is_none() {
                let scale = by.device.CreateScaleTransform()?;
                let visual: &IDCompositionVisual = &self.visual;
                visual.SetTransform(&scale)?;
                self.scale = Some(scale);
            }
            let Some(scale) = &self.scale else {
                return Ok(());
            };
            by.follow(x, |it| scale.SetScaleX(it), |it| scale.SetScaleX2(it))?;
            by.follow(y, |it| scale.SetScaleY(it), |it| scale.SetScaleY2(it))
        }
    }

    pub fn fade(&self, by: &Compositor, opacity: &Curve) -> Result<()> {
        let visual = &self.visual;
        // SAFETY: as above.
        unsafe {
            by.follow(
                opacity,
                |it| visual.SetOpacity(it),
                |it| visual.SetOpacity2(it),
            )
        }
    }

    /// From now on there is nothing to be seen outside of `part`, seen from its own corner.
    pub fn cut(&self, part: Option<Rect>) -> Result<()> {
        // SAFETY: as above, and Windows only reads the rectangle.
        unsafe {
            let Some(part) = part else {
                return Ok(self.visual.SetClip(None::<&IDCompositionClip>)?);
            };
            let (min, max) = (part.min(), part.max());
            let edges = D2D_RECT_F {
                left: min.x as f32,
                top: min.y as f32,
                right: max.x as f32,
                bottom: max.y as f32,
            };
            Ok(self.visual.SetClip2(&raw const edges)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_notices_when_there_is_another_one() {
        let mut compositor = Compositor::new().unwrap();
        assert!(compositor.is_current());
        compositor.process += 1;
        assert!(!compositor.is_current());
    }
}
