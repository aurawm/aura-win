//! The wallpaper that the user has chosen in the settings of Windows, drawn as they say.
//!
//! Windows itself only draws it as long as Explorer runs, for others as well (`PaintDesktop`). But
//! what the user has chosen can be read without it.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use tracing::warn;
use windows_sys::Win32::Graphics::Gdi::{COLOR_DESKTOP, GetSysColor, HDC};
use windows_sys::Win32::System::Registry::RRF_RT_REG_SZ;
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETDESKWALLPAPER, SystemParametersInfoW};

use super::image::Image;
use super::{narrow, panel, registry};
use crate::config::Color;
use crate::geom::{Rect, Vec2};

const SETTINGS: &str = r"Control Panel\Desktop";
/// What Explorer has made of the picture when the user has chosen it. GDI+ can read that also if
/// it does not know the picture itself, or if that is gone.
const COPY: &str = r"Microsoft\Windows\Themes\TranscodedWallpaper";
/// No path that Windows takes for this is longer.
const LONGEST: usize = 1024;

/// How a picture gets to a screen that has another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// As large as it is, in the middle.
    Centre,
    /// The same again and again, from the corner of the screen.
    Tile,
    /// As large as the screen, whatever becomes of its shape.
    Stretch,
    /// So that all of it is there.
    Fit,
    /// So that it is everywhere.
    Fill,
    /// The same with a single one across all screens.
    Span,
}

impl Style {
    /// Goes by the numbers that Windows has for them.
    fn new(style: &str, tile: &str) -> Self {
        match (style, tile) {
            ("0", "1") => Self::Tile,
            ("0", _) => Self::Centre,
            ("2", _) => Self::Stretch,
            ("6", _) => Self::Fit,
            ("22", _) => Self::Span,
            // This is what Windows does unless somebody has said something else.
            _ => Self::Fill,
        }
    }

    /// Where a picture of this size goes. It may be larger than the screen.
    fn place(self, picture: Vec2, screen: Rect) -> Rect {
        let (x, y) = (screen.w / picture.x, screen.h / picture.y);
        let scale = match self {
            Self::Tile => return Rect::from_min_size(screen.min(), picture),
            Self::Stretch => return screen,
            Self::Centre => 1.0,
            Self::Fit => x.min(y),
            Self::Fill | Self::Span => x.max(y),
        };
        let size = (picture * scale).round();
        // In whole pixels, or one that is as large as the screen would be blurred.
        Rect::from_min_size((screen.center() - size * 0.5).round(), size)
    }
}

#[derive(Debug)]
pub struct Wallpaper {
    /// Any of them will do, but the first one is the best. None if there is only a colour.
    files: Vec<PathBuf>,
    style: Style,
    color: Color,
}

impl Wallpaper {
    /// What the user has chosen by now.
    pub fn chosen() -> Self {
        let copy = std::env::var_os("APPDATA").map(|folder| PathBuf::from(folder).join(COPY));
        let files = chosen_file().map(|file| [file].into_iter().chain(copy).collect());
        // SAFETY: this only takes a number.
        let [r, g, b, _] = unsafe { GetSysColor(COLOR_DESKTOP) }.to_le_bytes();
        Self {
            files: files.unwrap_or_default(),
            style: Style::new(&setting("WallpaperStyle"), &setting("TileWallpaper")),
            color: Color([r, g, b]),
        }
    }

    /// Draws it on each of these screens. If there is no picture, there is still the colour.
    pub fn draw(&self, dc: HDC, screens: &[Rect]) {
        for screen in screens {
            panel::fill(dc, *screen, self.color);
        }
        for file in &self.files {
            match self.draw_file(file, dc, screens) {
                Ok(()) => return,
                Err(err) => warn!("the wallpaper {} does not show: {err:#}", file.display()),
            }
        }
    }

    fn draw_file(&self, file: &Path, dc: HDC, screens: &[Rect]) -> Result<()> {
        let image = Image::open(file)?;
        let whole = screens.iter().copied().reduce(Rect::around);
        let whole = whole.filter(|_| self.style == Style::Span);
        screens.iter().try_for_each(|screen| {
            let place = self.style.place(image.size(), whole.unwrap_or(*screen));
            match self.style {
                Style::Tile => image.tile(dc, place.min(), *screen),
                _ => image.draw(dc, place, *screen),
            }
        })
    }
}

/// Nothing if the user only wants a colour.
fn chosen_file() -> Option<PathBuf> {
    let mut path = [0_u16; LONGEST];
    // SAFETY: Windows gets the length of the buffer.
    let is_known = unsafe {
        let to = path.as_mut_ptr().cast();
        SystemParametersInfoW(SPI_GETDESKWALLPAPER, LONGEST as u32, to, 0) != 0
    };
    let length = path.iter().position(|unit| *unit == 0).unwrap_or(LONGEST);
    (is_known && length > 0).then(|| OsString::from_wide(&path[..length]).into())
}

/// Empty if there is no such setting.
fn setting(name: &str) -> String {
    let value = registry::read(SETTINGS, name, RRF_RT_REG_SZ);
    let value = value.inspect_err(|err| warn!("{err:#}")).ok().flatten();
    value.map(|value| narrow(&value)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::vec2;

    const SCREEN: Rect = Rect::new(1920.0, 0.0, 1600.0, 900.0);
    const COLOR: Color = Color([0x10, 0x20, 0x30]);
    /// As Windows writes them, with blue first.
    const RED: u32 = 0x0000_00ff;
    const BLUE: u32 = 0x00ff_0000;
    const GROUND: u32 = 0x0030_2010;

    /// A picture in a file that goes away with this. The left half is red, and the right one blue.
    struct File(PathBuf);

    impl File {
        /// Says that it has so many pixels per metre, as pictures do.
        fn new(name: &str, w: i32, h: i32, density: i32) -> Self {
            // Every row is a multiple of four bytes long, and the last one comes first.
            let row = |_| {
                let pixels = (0..w).map(|x| if x < w / 2 { [0, 0, 255] } else { [255, 0, 0] });
                let mut row: Vec<u8> = pixels.flatten().collect();
                row.resize(row.len().next_multiple_of(4), 0);
                row
            };
            let rows: Vec<u8> = (0..h).flat_map(row).collect();
            let mut file = b"BM".to_vec();
            let size = 54 + rows.len() as i32;
            for number in [size, 0, 54, 40, w, h] {
                file.extend(number.to_le_bytes());
            }
            file.extend([1, 0, 24, 0]);
            for number in [0, rows.len() as i32, density, density, 0, 0] {
                file.extend(number.to_le_bytes());
            }
            file.extend(rows);
            let name = format!("aura-win-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, file).unwrap();
            Self(path)
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn wallpaper(files: &[&File], style: Style) -> Wallpaper {
        Wallpaper {
            files: files.iter().map(|file| file.0.clone()).collect(),
            style,
            color: COLOR,
        }
    }

    /// What one sees on these screens at some points.
    fn seen<const N: usize>(
        wallpaper: &Wallpaper,
        screens: &[Rect],
        at: [(usize, usize); N],
    ) -> [u32; N] {
        let whole = screens.iter().copied().reduce(Rect::around).unwrap();
        let pixels = panel::picture(whole.max(), |dc| wallpaper.draw(dc, screens));
        at.map(|(x, y)| pixels[y * whole.max().x as usize + x])
    }

    #[test]
    fn it_goes_by_the_settings_of_windows() {
        let all = [
            ("0", "0", Style::Centre),
            ("0", "1", Style::Tile),
            ("2", "0", Style::Stretch),
            ("6", "0", Style::Fit),
            ("10", "0", Style::Fill),
            ("22", "0", Style::Span),
            ("", "", Style::Fill),
        ];
        for (style, tile, expected) in all {
            assert_eq!(Style::new(style, tile), expected, "{style:?} {tile:?}");
        }
    }

    #[test]
    fn a_picture_gets_to_its_place_as_the_user_has_chosen() {
        // Half as wide and half as high as the screen, but not of the same shape.
        let place = |style: Style| style.place(vec2(800.0, 600.0), SCREEN);
        let centre = Rect::new(2320.0, 150.0, 800.0, 600.0);
        assert_eq!(place(Style::Centre), centre);
        assert_eq!(place(Style::Stretch), SCREEN);
        assert_eq!(place(Style::Fit), Rect::new(2120.0, 0.0, 1200.0, 900.0));
        let fill = Rect::new(1920.0, -150.0, 1600.0, 1200.0);
        assert_eq!([Style::Fill, Style::Span].map(place), [fill; 2]);
        assert_eq!(place(Style::Tile), Rect::new(1920.0, 0.0, 800.0, 600.0));
    }

    #[test]
    fn a_picture_fills_the_screen_up_to_its_edges() {
        let file = File::new("fill", 40, 10, 0);
        let screens = [Rect::new(0.0, 0.0, 200.0, 100.0)];
        let at = [(0, 0), (0, 99), (90, 50), (110, 50), (199, 0), (199, 99)];
        let expected = [RED, RED, RED, BLUE, BLUE, BLUE];
        assert_eq!(
            seen(&wallpaper(&[&file], Style::Fill), &screens, at),
            expected
        );
        assert_eq!(
            seen(&wallpaper(&[&file], Style::Stretch), &screens, at),
            expected
        );
    }

    #[test]
    fn one_sees_the_colour_where_the_picture_is_not() {
        let file = File::new("fit", 40, 10, 0);
        let screens = [Rect::new(0.0, 0.0, 200.0, 100.0)];
        let fit = seen(
            &wallpaper(&[&file], Style::Fit),
            &screens,
            [(5, 24), (5, 25), (195, 74), (195, 75)],
        );
        assert_eq!(fit, [GROUND, RED, BLUE, GROUND]);
        let centre = seen(
            &wallpaper(&[&file], Style::Centre),
            &screens,
            [
                (79, 50),
                (80, 50),
                (119, 50),
                (120, 50),
                (100, 44),
                (100, 45),
            ],
        );
        assert_eq!(centre, [GROUND, RED, BLUE, GROUND, GROUND, BLUE]);
    }

    /// Whatever the picture says about how large it would be on paper.
    #[test]
    fn copies_begin_at_the_corner_of_each_screen() {
        for density in [0, 1000, 11811] {
            let file = File::new(&format!("tile-{density}"), 40, 10, density);
            let screens = [
                Rect::new(0.0, 0.0, 90.0, 50.0),
                Rect::new(90.0, 0.0, 90.0, 50.0),
            ];
            let at = [0, 19, 20, 39, 40, 60, 80, 89, 90, 109, 110, 130].map(|x| (x, 25));
            let first = [RED, RED, BLUE, BLUE, RED, BLUE, RED, RED];
            let second = [RED, RED, BLUE, RED];
            let seen = seen(&wallpaper(&[&file], Style::Tile), &screens, at);
            assert_eq!([&first[..], &second].concat(), seen, "{density}");
        }
    }

    #[test]
    fn every_screen_has_one_of_its_own_unless_it_spans_all() {
        let file = File::new("span", 40, 10, 0);
        let screens = [
            Rect::new(0.0, 0.0, 100.0, 50.0),
            Rect::new(100.0, 0.0, 100.0, 50.0),
        ];
        let at = [(5, 25), (95, 25), (105, 25), (195, 25)];
        let each = seen(&wallpaper(&[&file], Style::Fill), &screens, at);
        assert_eq!(each, [RED, BLUE, RED, BLUE]);
        let all = seen(&wallpaper(&[&file], Style::Span), &screens, at);
        assert_eq!(all, [RED, RED, BLUE, BLUE]);
    }

    #[test]
    fn a_picture_that_nobody_can_read_makes_way_for_the_next_one_or_the_colour() {
        let screens = [Rect::new(0.0, 0.0, 20.0, 20.0)];
        let (broken, gone) = (File::new("broken", 8, 8, 0), File::new("gone", 8, 8, 0));
        std::fs::write(&broken.0, "no picture").unwrap();
        std::fs::remove_file(&gone.0).unwrap();
        let good = File::new("good", 8, 8, 0);
        let last = wallpaper(&[&broken, &gone, &good], Style::Fill);
        assert_eq!(seen(&last, &screens, [(2, 2), (17, 17)]), [RED, BLUE]);
        let none = wallpaper(&[&broken, &gone], Style::Fill);
        assert_eq!(seen(&none, &screens, [(2, 2), (17, 17)]), [GROUND; 2]);
    }
}
