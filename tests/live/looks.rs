//! What somebody can have in the bar of a screen, and what it looks like.

use std::time::Instant;

use aura_win::geom::vec2;
use aura_win::manager::{Handle, Os};

use crate::photo::Photo;
use crate::stage::{Stage, click, until, wait};

/// Only icons, from the left edge on: 16 px large, with 10 px around them.
const ICONS: &str = "[bar]\nposition = \"bottom\"\nleft = [\"windows\"]\nmiddle = []\nright = []";
const STEP: f64 = 26.0;

impl Stage {
    fn bar(&self) -> Handle {
        until("there is a bar", || !self.screen_bars().is_empty());
        self.screen_bars()[0]
    }

    fn click_icon(&self, index: usize) {
        click(self.bar(), STEP * (index as f64 + 0.5));
    }

    fn shown_workspace(&self) -> u64 {
        self.state()["screens"][0]["workspace"].as_u64().unwrap()
    }
}

#[test]
fn a_bar_at_the_bottom_leaves_the_rest_to_the_windows() {
    let stage = Stage::with(ICONS, 1);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    let bar = stage.os.look(stage.bar()).unwrap().outer;
    let window = stage.os.look(stage.window("app 0")).unwrap().frame;
    let usable = stage.os.monitors()[0].usable;
    assert_eq!(bar.max(), usable.max());
    assert_eq!((window.y, window.max().y), (usable.y + 10.0, bar.y - 10.0));
}

#[test]
fn a_click_on_an_icon_brings_its_window() {
    let stage = Stage::with(ICONS, 2);
    until("they are tiles", || stage.is_settled(&["app 0", "app 1"]));
    stage.act("workspace 3");
    wait(0.2);
    stage.click_icon(0);
    until("it is there again", || stage.shown_workspace() == 1);
    // Beside the last icon there is nothing.
    stage.act("workspace 3");
    wait(0.2);
    stage.click_icon(2);
    wait(0.3);
    assert_eq!(stage.shown_workspace(), 3);
}

/// Nobody else could bring it back without a taskbar.
#[test]
fn a_minimised_window_comes_back_with_its_icon() {
    let stage = Stage::with(ICONS, 1);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    let window = stage.window("app 0");
    let is_minimised = || stage.os.look(window).unwrap().is_minimised;
    stage.act("minimise");
    until("it is minimised", is_minimised);
    // The bar hears of that with the next look.
    wait(0.3);
    stage.click_icon(0);
    until("it is back", || !is_minimised());
    until("it is a tile again", || stage.is_settled(&["app 0"]));
}

/// How many pixels of a bar have this colour.
fn count(stage: &Stage, color: u32) -> usize {
    let bar = stage.bar();
    let place = stage.os.look(bar).unwrap().outer;
    let photo = Photo::of(stage, bar).unwrap();
    let rows = (0..place.h as usize).map(|y| place.y + y as f64);
    let all = rows.flat_map(|y| (0..300).map(move |x| vec2(place.x + f64::from(x), y)));
    all.filter(|point| photo.at(*point) == color).count()
}

#[test]
fn icons_show_up_once_their_window_has_said_which_one_it_has() {
    let stage = Stage::with(&format!("{ICONS}\nbackground = \"#ff00ff\""), 1);
    let whole = 300 * 26;
    until("there is an icon", || {
        let ground = count(&stage, 0xff_00_ff);
        (whole - 256..whole - 80).contains(&ground)
    });
    stage.open("app", 1);
    until("there are two", || count(&stage, 0xff_00_ff) < whole - 160);
}

#[test]
fn a_clock_goes_on_by_itself() {
    let config = "[bar]\nleft = [\"clock\"]\nmiddle = []\nright = []\nclock = \"%S\"";
    let stage = Stage::with(config, 0);
    let look = || {
        let photo = Photo::of(&stage, stage.bar()).unwrap();
        let place = stage.os.look(stage.bar()).unwrap().outer;
        let all = (0..60 * 26).map(|i| vec2(f64::from(i % 60), f64::from(i / 60)));
        all.map(|point| photo.at(place.min() + point))
            .collect::<Vec<_>>()
    };
    let mut seen = vec![look()];
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < 3.0 {
        wait(0.05);
        let now = look();
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    // It may have been about to change at the beginning and at the end.
    assert!((3..=5).contains(&seen.len()), "{}", seen.len());
}

/// A box stays as it is, and beside it one sees what is behind the bar.
#[test]
fn one_can_see_through_a_bar() {
    let config = "[layout]\nglide-time = 1000\nbar-height = 30\n\
        [bar]\nleft = [\"workspaces\"]\nmiddle = []\nright = []\nmark = \"line\"\n\
        opacity = 0.0\nblock = \"#123456\"\nmargin = 5";
    let stage = Stage::with(config, 2);
    until("they are tiles", || stage.is_settled(&["app 0", "app 1"]));
    let corner = stage.os.look(stage.bar()).unwrap().outer.min();
    // This shows everything that is on the screen, with a colour that is not black behind that.
    stage.act("toggle-split");
    until("there is a curtain", || !stage.curtains().is_empty());
    wait(0.3);
    let photo = Photo::of(&stage, stage.curtains()[0]).unwrap();
    let inside = photo.at(corner + vec2(6.0, 6.0));
    let beside = photo.at(corner + vec2(300.0, 15.0));
    let ground = photo.at(stage.usable().min() + vec2(3.0, 300.0));
    assert_eq!(inside, 0x12_34_56, "{inside:06x}");
    assert_ne!(ground, 0);
    assert_eq!(beside, ground, "{beside:06x} {ground:06x}");
}
