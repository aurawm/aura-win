//! What the tabs above windows that share a slot look like, and which one is where.

use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, HDC};

use super::lettering::Pen;
use super::panel::{self, DIMMED, FAINT, MARGIN, blend};
use crate::config::{Bar, Color};
use crate::geom::{Rect, Vec2};
use crate::layout::tab_index;
use crate::manager::{Handle, Tab, TabBar, TabLook};

/// How much of its colour the place has where a window would become a tab.
const LANDING: f64 = 0.3;

/// What a click at `x` is for, from the left edge of the bar.
pub fn tab_under(bar: &TabBar, x: f64) -> Option<Handle> {
    let whole = Rect::from_min_size(Vec2::ZERO, bar.place.size());
    let tab = bar.tabs.get(tab_index(whole, bar.tabs.len(), x))?;
    (tab.look != TabLook::Landing).then_some(tab.window)
}

/// What is behind the titles. Nobody can see through that, because there may be other windows.
fn ground(look: &Bar) -> Color {
    look.block.unwrap_or(look.background)
}

pub fn draw(dc: HDC, bar: &TabBar, look: &Bar) {
    let size = bar.place.size();
    let pen = Pen::new(look, size.y);
    panel::fill(dc, Rect::from_min_size(Vec2::ZERO, size), ground(look));
    let share = size.x / bar.tabs.len().max(1) as f64;
    pen.with_letters(dc, || {
        for (index, tab) in bar.tabs.iter().enumerate() {
            let left = (share * index as f64).round();
            let right = (share * (index + 1) as f64).round();
            draw_tab(dc, tab, Rect::new(left, 0.0, right - left, size.y), look);
        }
    });
}

fn draw_tab(dc: HDC, tab: &Tab, place: Rect, look: &Bar) {
    let (ground, text) = (ground(look), look.text);
    let (mark, text) = match tab.look {
        TabLook::Shown => (Some(blend(ground, text, FAINT)), text),
        TabLook::Hidden => (None, blend(ground, text, DIMMED)),
        TabLook::Landing => (Some(blend(ground, look.accent, LANDING)), text),
    };
    if let Some(mark) = mark {
        panel::draw_mark(dc, place.inset((place.h * MARGIN).round()), mark, ground);
    }
    let padding = f64::from(look.padding);
    let room = Rect::new(place.x + padding, place.y, place.w - 2.0 * padding, place.h);
    if room.w >= 1.0 {
        // Programs may have anything in there.
        let title = tab.title.replace(char::is_control, " ");
        panel::write(dc, &title, room, text, DT_CENTER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::vec2;
    use crate::win32::color_ref;

    fn bar(size: Vec2, looks: &[TabLook]) -> TabBar {
        let tab = |(index, look): (usize, &TabLook)| Tab {
            window: Handle(index as isize + 1),
            title: format!("some\ntitle {index}"),
            look: *look,
        };
        TabBar {
            place: Rect::from_min_size(vec2(300.0, 200.0), size),
            window: Handle(1),
            tabs: looks.iter().enumerate().map(tab).collect(),
        }
    }

    const ALL: [TabLook; 3] = [TabLook::Shown, TabLook::Hidden, TabLook::Landing];

    #[test]
    fn a_click_is_for_the_tab_under_it() {
        let bar = bar(vec2(300.0, 26.0), &ALL);
        assert_eq!(tab_under(&bar, 0.0), Some(Handle(1)));
        assert_eq!(tab_under(&bar, 99.0), Some(Handle(1)));
        assert_eq!(tab_under(&bar, 100.0), Some(Handle(2)));
        // That is still in the hand.
        assert_eq!(tab_under(&bar, 299.0), None);
    }

    #[test]
    fn one_can_tell_the_tabs_apart() {
        let size = vec2(600.0, 26.0);
        let bar = bar(size, &ALL);
        let pixels = panel::picture(size, |dc| draw(dc, &bar, &Bar::default()));
        let at = |x: usize, y: usize| pixels[y * 600 + x];
        let Bar {
            text,
            accent,
            background,
            ..
        } = Bar::default();
        let (mark, hidden) = (
            blend(background, text, FAINT),
            blend(background, text, DIMMED),
        );
        let hidden = color_ref(hidden);
        let landing = color_ref(blend(background, accent, LANDING));
        let columns = |from: usize| (from..from + 200).flat_map(|x| (0..26).map(move |y| (x, y)));
        let has = |from: usize, color: u32| columns(from).any(|(x, y)| at(x, y) == color);
        assert_eq!([at(0, 0), at(100, 1)], [color_ref(background); 2]);
        assert_eq!(at(10, 5), color_ref(mark));
        assert_eq!(at(210, 5), color_ref(background));
        assert_eq!(at(410, 5), landing);
        assert!(has(0, color_ref(text)) && has(400, color_ref(text)));
        assert!(has(200, hidden) && !has(200, color_ref(text)));
        // Its corners are round.
        let corner = at(3, 3);
        assert!(corner != color_ref(mark), "{corner:#x}");
    }

    #[test]
    fn windows_without_a_title_have_a_tab_as_well() {
        let size = vec2(600.0, 26.0);
        let mut bar = bar(size, &ALL);
        for tab in &mut bar.tabs {
            tab.title.clear();
        }
        let pixels = panel::picture(size, |dc| draw(dc, &bar, &Bar::default()));
        assert!(pixels[5 * 600 + 10] != pixels[0]);
    }

    #[test]
    fn it_can_draw_bars_that_are_far_too_small() {
        for size in [vec2(1.0, 1.0), vec2(30.0, 26.0), vec2(5.0, 200.0)] {
            let bar = bar(size, &[TabLook::Shown; 9]);
            assert!(!panel::picture(size, |dc| draw(dc, &bar, &Bar::default())).is_empty());
        }
    }
}
