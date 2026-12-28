//! What the bar at the top of a screen looks like: the workspaces on the left, the title in the
//! middle, and the clock on the right.

use std::ptr::null;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, HDC};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use super::narrow;
use super::panel::{self, BACKGROUND, DIMMED, Font, LETTERS, MARGIN, MARK, PADDING, TEXT};
use crate::config::ACCENT;
use crate::geom::{Rect, Vec2};
use crate::manager::{ScreenBar, WorkspaceMark};

/// How wide the place for a number is, as a part of the height.
const NUMBER: f64 = 1.1;
/// No date and no time is that long.
const LONGEST: usize = 80;

/// The date and the time, as this user likes them.
pub fn clock() -> String {
    let (mut date, mut time) = ([0; LONGEST], [0; LONGEST]);
    let length = LONGEST as i32;
    // SAFETY: Windows fills in the structure, and gets the length of both buffers. Without a
    // locale it takes that of the user.
    unsafe {
        let mut now: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&raw mut now);
        let (now, date) = (&raw const now, date.as_mut_ptr());
        GetDateFormatEx(null(), DATE_SHORTDATE, now, null(), date, length, null());
        GetTimeFormatEx(
            null(),
            TIME_NOSECONDS,
            now,
            null(),
            time.as_mut_ptr(),
            length,
        );
    }
    format!("{}  {}", narrow(&date), narrow(&time))
}

fn width_of_number(bar: &ScreenBar) -> f64 {
    (bar.place.h * NUMBER).round()
}

/// The number of the workspace at `x`, from the left edge of the bar.
pub fn workspace_at(bar: &ScreenBar, x: f64) -> Option<usize> {
    let index = (x / width_of_number(bar)).floor();
    let mark = (index >= 0.0).then(|| bar.workspaces.get(index as usize));
    mark.flatten().map(|mark| mark.number)
}

pub fn draw(dc: HDC, bar: &ScreenBar, clock: &str) {
    let size = bar.place.size();
    let whole = Rect::from_min_size(Vec2::ZERO, size);
    let font = Font::new(size.y * LETTERS);
    let padding = (size.y * PADDING).round();
    panel::fill(dc, whole, BACKGROUND);
    font.using(dc, || {
        let number = width_of_number(bar);
        for (index, mark) in bar.workspaces.iter().enumerate() {
            let place = Rect::new(number * index as f64, 0.0, number, size.y);
            draw_number(dc, mark, bar.is_active, place);
        }
        let left = number * bar.workspaces.len() as f64;
        let right = (panel::width_of(dc, clock) + 2.0 * padding).min(size.x);
        let place = Rect::new(size.x - right, 0.0, right, size.y);
        panel::write(dc, clock, place, TEXT, DT_CENTER);
        // In the middle of the bar, and not of what is left of it.
        let title = whole.inset_across(left.max(right) + padding);
        if title.w >= 1.0 {
            let color = if bar.is_active { TEXT } else { DIMMED };
            panel::write(dc, &bar.title, title, color, DT_CENTER);
        }
    });
}

fn draw_number(dc: HDC, mark: &WorkspaceMark, is_active: bool, place: Rect) {
    let (behind, text) = match (mark.is_shown, is_active) {
        (true, true) => (Some(ACCENT), BACKGROUND),
        (true, false) => (Some(MARK), TEXT),
        (false, _) => (None, DIMMED),
    };
    if let Some(color) = behind {
        panel::draw_mark(dc, place.inset((place.h * MARGIN).round()), color);
    }
    panel::write(dc, &mark.number.to_string(), place, text, DT_CENTER);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::vec2;
    use crate::win32::color_ref;

    fn bar(width: f64, is_active: bool) -> ScreenBar {
        let mark = |number| WorkspaceMark {
            number,
            is_shown: number == 3,
        };
        ScreenBar {
            place: Rect::new(1920.0, 40.0, width, 26.0),
            workspaces: [1, 3, 10].map(mark).into(),
            title: "a title".into(),
            is_active,
        }
    }

    #[test]
    fn a_click_is_for_the_number_under_it() {
        let bar = bar(1920.0, true);
        let numbers = [0.0, 28.0, 29.0, 86.0, 87.0, 1900.0, -1.0].map(|x| workspace_at(&bar, x));
        assert_eq!(
            numbers,
            [Some(1), Some(1), Some(3), Some(10), None, None, None]
        );
    }

    #[test]
    fn one_can_see_where_one_is_and_what_time_it_is() {
        let count = |is_active: bool, from: usize, to: usize, color| {
            let size = vec2(900.0, 26.0);
            let pixels = panel::picture(size, |dc| draw(dc, &bar(900.0, is_active), "12:34"));
            let columns = pixels.chunks(900).flat_map(|row| &row[from..to]);
            columns.filter(|pixel| **pixel == color_ref(color)).count()
        };
        // The number, the title in the middle, and the clock.
        assert!(count(true, 29, 58, ACCENT) > 200 && count(true, 0, 29, ACCENT) == 0);
        assert!(count(false, 29, 58, MARK) > 200 && count(false, 0, 900, ACCENT) == 0);
        assert!(count(true, 400, 500, TEXT) > 10 && count(true, 100, 400, TEXT) == 0);
        assert!(count(false, 400, 500, TEXT) == 0 && count(false, 400, 500, DIMMED) > 10);
        assert!(count(true, 840, 900, TEXT) > 10 && count(true, 500, 800, TEXT) == 0);
    }

    #[test]
    fn it_can_draw_bars_that_are_far_too_small() {
        for width in [1.0, 30.0, 100.0] {
            let size = vec2(width, 26.0);
            let picture = panel::picture(size, |dc| draw(dc, &bar(width, true), "12:34"));
            assert!(!picture.is_empty());
        }
    }

    #[test]
    fn the_clock_has_a_date_and_a_time() {
        let clock = clock();
        let (date, time) = clock.split_once("  ").unwrap();
        let digits = |text: &str| text.chars().filter(|c| c.is_numeric()).count();
        assert!(digits(date) >= 3 && digits(time) >= 3, "{clock}");
    }
}
