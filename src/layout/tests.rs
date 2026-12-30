use super::room::COMFORT;
use super::*;

const AREA: Rect = Rect::new(10.0, 40.0, 1580.0, 850.0);
const GAP: f64 = 10.0;

impl<Id: Copy + PartialEq> Tree<Id> {
    pub fn contains(&self, id: Id) -> bool {
        self.path_to(id).is_some()
    }
}

fn rect_of(tree: &Tree<u32>, id: u32) -> Rect {
    let windows = tree.arrange(AREA, GAP);
    let slot = windows.iter().find(|(ids, _)| ids.contains(&id));
    slot.unwrap().1
}

const TABS: Tabs<u32> = Tabs {
    height: 28.0,
    offered: None,
    home: None,
    open: None,
};

fn grown(count: u32) -> Tree<u32> {
    let mut tree = Tree::default();
    for id in 0..count {
        let place = tree.place_for_new(id.checked_sub(1), AREA.max(), AREA, GAP);
        tree.insert(id, &place);
    }
    tree
}

fn assert_tiles(tree: &Tree<u32>) {
    let windows = tree.arrange(AREA, GAP);
    for (i, (_, a)) in windows.iter().enumerate() {
        assert!(a.x >= AREA.x && a.y >= AREA.y);
        assert!(a.max().x <= AREA.max().x && a.max().y <= AREA.max().y);
        assert_eq!(*a, a.round(), "tiles are aligned to whole pixels");
        for (_, b) in &windows[i + 1..] {
            let apart_x = (b.x - a.max().x).max(a.x - b.max().x);
            let apart_y = (b.y - a.max().y).max(a.y - b.max().y);
            let roomy = [a, b].iter().all(|r| r.w.min(r.h) >= 2.0 * GAP);
            let expected = if roomy { GAP } else { 0.0 };
            assert!(apart_x.max(apart_y) >= expected, "{a:?} touches {b:?}");
        }
    }
}

fn random(seed: &mut u64) -> f64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 11) as f64 / (1_u64 << 53) as f64
}

#[test]
fn one_window_fills_the_screen_and_more_spiral_inwards() {
    assert_eq!(rect_of(&grown(1), 0), AREA);
    let tree = grown(3);
    assert_eq!(rect_of(&tree, 0), Rect::new(10.0, 40.0, 785.0, 850.0));
    assert_eq!(rect_of(&tree, 1), Rect::new(805.0, 40.0, 785.0, 420.0));
    assert_eq!(rect_of(&tree, 2), Rect::new(805.0, 470.0, 785.0, 420.0));
}

#[test]
fn windows_never_overlap_and_land_under_the_cursor() {
    let mut seed = 42;
    let mut tree = grown(1);
    let mut ids = vec![0];
    for id in 1..400 {
        if ids.len() > 7 {
            let victim = ids.swap_remove((random(&mut seed) * ids.len() as f64) as usize);
            let before = tree.clone();
            let place = tree.remove(victim).unwrap();
            assert!(!tree.contains(victim));
            assert_tiles(&tree);

            let mut undone = tree.clone();
            undone.insert(victim, &place);
            assert_eq!(
                before.arrange(AREA, GAP),
                undone.arrange(AREA, GAP),
                "a window can be put back exactly where it was"
            );
        }
        let point = AREA.at(vec2(random(&mut seed), random(&mut seed)));
        let tabs = (random(&mut seed) < 0.5).then_some(TABS);
        let place = tree.place_at(point, AREA, GAP, tabs);
        assert!(tabs.is_some() || place.companion().is_none());
        tree.insert(id, &place);
        ids.push(id);
        assert_tiles(&tree);
        let miss = rect_of(&tree, id).distance_sq(point).sqrt();
        assert!(miss <= GAP, "dropped at {point:?}, landed {miss}px away");
    }
}

#[test]
fn a_window_gets_the_half_that_the_cursor_is_in() {
    // 0 on the left, 1 above 2 on the right.
    let tree = grown(3);
    for opened in [false, true] {
        // How 9 and the one that was there are arranged then.
        let halves = |id: u32, x: f64, y: f64| {
            let point = rect_of(&tree, id).at(vec2(x, y));
            let place = match opened {
                // The cursor is over some other window, which does not matter.
                true => tree.place_for_new(Some(id), point, AREA, GAP),
                false => tree.place_at(point, AREA, GAP, Some(TABS)),
            };
            let mut tree = tree.clone();
            tree.insert(9, &place);
            assert_tiles(&tree);
            let (new, old) = (rect_of(&tree, 9), rect_of(&tree, id));
            (new.x.total_cmp(&old.x), new.y.total_cmp(&old.y))
        };
        use std::cmp::Ordering::{Equal, Greater, Less};
        // One that is higher than wide is always cut across its height, however
        // close to another edge the cursor is.
        for x in [0.01, 0.5, 0.99] {
            assert_eq!(halves(0, x, 0.05), (Equal, Less));
            assert_eq!(halves(0, x, 0.45), (Equal, Less));
            assert_eq!(halves(0, x, 0.55), (Equal, Greater));
        }
        for y in [0.01, 0.5, 0.99] {
            assert_eq!(halves(1, 0.05, y), (Less, Equal));
            assert_eq!(halves(1, 0.45, y), (Less, Equal));
            assert_eq!(halves(1, 0.55, y), (Greater, Equal));
        }
    }
}

#[test]
fn a_window_without_a_focused_one_opens_where_the_cursor_is() {
    let tree = grown(3);
    for (id, rect) in [0, 1, 2].map(|id| (id, rect_of(&tree, id))) {
        let place = tree.place_for_new(None, rect.at(vec2(0.2, 0.2)), AREA, GAP);
        let mut tree = tree.clone();
        tree.insert(9, &place);
        assert_eq!(rect_of(&tree, 9).min(), rect.min(), "in place of {id}");
    }
    // Next to it if it is somewhere else.
    let place = tree.place_for_new(None, vec2(5000.0, 60.0), AREA, GAP);
    let mut tree = tree;
    tree.insert(9, &place);
    assert_eq!(rect_of(&tree, 9).max().x, AREA.max().x);
    assert_eq!(rect_of(&tree, 9).y, AREA.y);
}

/// The windows from left to right in each row, going by where they start.
fn rows(tree: &Tree<u32>) -> Vec<Vec<u32>> {
    let mut rows = std::collections::BTreeMap::<i64, Vec<(i64, u32)>>::new();
    for (ids, rect) in tree.arrange(AREA, GAP) {
        let row = rows.entry(rect.y as i64).or_default();
        row.push((rect.x as i64, ids[0]));
    }
    let sorted = |mut row: Vec<(i64, u32)>| {
        row.sort_unstable();
        row.into_iter().map(|(_, id)| id).collect()
    };
    rows.into_values().map(sorted).collect()
}

#[test]
fn a_window_moves_past_its_neighbour_or_into_the_next_split() {
    let after = |id: u32, sides: &[Side]| {
        let mut tree = grown(3);
        for side in sides {
            tree.shift(id, *side, AREA, GAP);
            assert_tiles(&tree);
        }
        rows(&tree)
    };
    use Side::{Bottom, Left, Right, Top};
    assert_eq!(after(2, &[]), [vec![0, 1], vec![2]]);
    // What it shares a split with goes the other way.
    assert_eq!(after(2, &[Top]), [vec![0, 2], vec![1]]);
    assert_eq!(after(2, &[Top, Bottom]), [vec![0, 1], vec![2]]);
    // It divides what is next to it, and comes back the same way.
    assert_eq!(after(2, &[Left]), [vec![0, 1], vec![2]]);
    let mut tree = grown(3);
    tree.shift(2, Left, AREA, GAP);
    assert_eq!(rect_of(&tree, 2), Rect::new(10.0, 470.0, 785.0, 420.0));
    assert_eq!(rect_of(&tree, 1).h, AREA.h, "it has the side to itself");
    tree.shift(2, Right, AREA, GAP);
    assert_eq!(tree, grown(3));
    // The others take its room first, and then make way where it has gone.
    assert_eq!(after(0, &[Right]), [vec![1, 0], vec![2]]);
    assert_eq!(after(0, &[Right, Bottom]), [vec![1], vec![2, 0]]);
    // At the edge it goes beside what is above or below it, and then stays there.
    assert_eq!(after(1, &[Right]), [[0, 2, 1]]);
    assert_eq!(after(1, &[Right, Right]), [[0, 2, 1]]);
    assert_eq!(after(2, &[Right]), [[0, 1, 2]]);

    let mut alone = grown(1);
    alone.shift(0, Left, AREA, GAP);
    assert_eq!(alone, grown(1));
}

#[test]
fn a_window_goes_above_or_below_the_one_beside_it() {
    use Side::{Bottom, Left, Right, Top};
    for (id, side, expected) in [
        (0, Top, [[0], [1]]),
        (0, Bottom, [[1], [0]]),
        (1, Top, [[1], [0]]),
        (1, Bottom, [[0], [1]]),
    ] {
        let mut tree = grown(2);
        tree.shift(id, side, AREA, GAP);
        assert_tiles(&tree);
        assert_eq!(rows(&tree), expected, "{id} to {side:?}");
        let stacked = tree.clone();
        tree.shift(id, side, AREA, GAP);
        assert_eq!(tree, stacked, "there is nothing beyond the edge");
        // The other two sides put them next to each other again.
        tree.shift(id, Left, AREA, GAP);
        assert_eq!(rows(&tree), [[id, 1 - id]]);
        tree.shift(id, Right, AREA, GAP);
        assert_eq!(rows(&tree), [[1 - id, id]]);
    }

    // Only the split around the window turns.
    let mut tree = grown(3);
    tree.turn(2);
    assert_eq!(rows(&tree), [[0, 1, 2]]);
    tree.shift(1, Bottom, AREA, GAP);
    assert_eq!(rows(&tree), [vec![0, 2], vec![1]]);
    assert_eq!(rect_of(&tree, 0).h, AREA.h);
}

#[test]
fn a_window_at_the_end_of_a_stack_goes_past_what_is_beside_it() {
    use Side::{Bottom, Left, Right, Top};
    // 0 on the left, 1 above 2 on the right.
    for (id, side, expected) in [
        (1, Top, [vec![1], vec![0, 2]]),
        (2, Bottom, [vec![0, 1], vec![2]]),
    ] {
        let mut tree = grown(3);
        tree.shift(id, side, AREA, GAP);
        assert_tiles(&tree);
        assert_eq!(rows(&tree), expected, "{id} to {side:?}");
        assert_eq!(rect_of(&tree, id).w, AREA.w);
        // Now there is nothing left to go past, and it keeps the size it has.
        tree.set_ratio(&Path::new(), 0.3);
        let done = tree.clone();
        tree.shift(id, side, AREA, GAP);
        assert_eq!(tree, done);
    }

    // One row at a time: 2 and 3 are next to each other below 1.
    let mut tree = grown(4);
    assert_eq!(rows(&tree), [vec![0, 1], vec![2, 3]]);
    tree.shift(3, Bottom, AREA, GAP);
    assert_eq!(rect_of(&tree, 3).w, rect_of(&tree, 1).w);
    tree.shift(3, Bottom, AREA, GAP);
    assert_eq!(rect_of(&tree, 3).w, AREA.w);
    assert_eq!(rect_of(&tree, 3).max(), AREA.max());

    // The same to the left and right: 2 next to 0 above, and 1 below.
    let mut start = grown(2);
    start.turn(0);
    let place = start.place_at(AREA.min(), AREA, GAP, None);
    start.insert(2, &place);
    assert_eq!(rows(&start), [vec![2, 0], vec![1]]);
    for (id, side, expected) in [
        (2, Left, [vec![2, 0], vec![1]]),
        (0, Right, [vec![2, 0], vec![1]]),
    ] {
        let mut tree = start.clone();
        tree.shift(id, side, AREA, GAP);
        assert_tiles(&tree);
        assert_eq!(rows(&tree), expected, "{id} to {side:?}");
        assert_eq!(rect_of(&tree, id).h, AREA.h);
        assert_eq!(rect_of(&tree, 1).w, rect_of(&tree, 2 - id).w);
        let done = tree.clone();
        tree.shift(id, side, AREA, GAP);
        assert_eq!(tree, done);
    }
}

#[test]
fn every_side_leads_to_the_edge_of_the_screen_without_detours() {
    /// Every way to divide the screen among `ids`, in this order.
    fn trees(ids: &[u32], ratio: f64) -> Vec<Node<u32>> {
        if let [id] = ids {
            return vec![Node::Slot(vec![*id])];
        }
        let mut out = Vec::new();
        for cut in 1..ids.len() {
            for first in trees(&ids[..cut], ratio) {
                for second in trees(&ids[cut..], ratio) {
                    for axis in [Axis::X, Axis::Y] {
                        let children = [first.clone(), second.clone()];
                        out.push(Node::Split(Box::new(Split {
                            axis,
                            ratio,
                            children,
                        })));
                    }
                }
            }
        }
        out
    }

    let ids = [0, 1, 2, 3, 4];
    for ratio in [0.5, 0.3, 0.7] {
        for root in (2..=ids.len()).flat_map(|count| trees(&ids[..count], ratio)) {
            let start = Tree {
                root: Some(root),
                ..Tree::default()
            };
            let count = start.arrange(AREA, GAP).len();
            let sides = [Side::Left, Side::Right, Side::Top, Side::Bottom];
            for (id, side) in (ids[..count].iter()).flat_map(|id| sides.map(|side| (*id, side))) {
                // Where it is along the way it goes, and how large the other way.
                let measure = |rect: Rect| match side.axis() {
                    Axis::X => ((rect.x, rect.max().x), rect.h),
                    Axis::Y => ((rect.y, rect.max().y), rect.w),
                };
                let mut tree = start.clone();
                for press in 0.. {
                    let (before, was) = (tree.clone(), measure(rect_of(&tree, id)));
                    tree.shift(id, side, AREA, GAP);
                    assert_tiles(&tree);
                    if tree == before {
                        break;
                    }
                    let is = measure(rect_of(&tree, id));
                    assert!(
                        is.0 != was.0 || is.1 > was.1,
                        "{id} to {side:?} in {before:?}"
                    );
                    // It divides each of the others at most once, and then passes it.
                    assert!(press < 2 * count, "{id} to {side:?} in {start:?}");
                }
                let (is, all) = (measure(rect_of(&tree, id)), measure(AREA));
                let at_edge = match side.child() {
                    0 => is.0.0 == all.0.0,
                    _ => is.0.1 == all.0.1,
                };
                assert!(at_edge && is.1 == all.1, "{id} to {side:?} in {start:?}");
            }
        }
    }
}

#[test]
fn a_split_keeps_the_direction_it_was_given() {
    let mut tree = grown(2);
    tree.turn(0);
    assert_eq!(rect_of(&tree, 0), Rect::new(10.0, 40.0, 1580.0, 420.0));
    assert_eq!(rect_of(&tree, 1), Rect::new(10.0, 470.0, 1580.0, 420.0));
    // Also when the two change places.
    tree.shift(0, Side::Bottom, AREA, GAP);
    assert_eq!(rows(&tree), [[1], [0]]);

    // Only the split around the window turns.
    let mut tree = grown(3);
    tree.turn(2);
    assert_eq!(rows(&tree), [[0, 1, 2]]);
    tree.remove(0);
    assert_eq!(rows(&tree), [[1, 2]]);
    tree.turn(2);
    assert_eq!(rows(&tree), [[1], [2]], "though the screen is wide");

    let mut alone = grown(1);
    alone.turn(0);
    assert_eq!(alone, grown(1));
}

#[test]
fn a_small_window_gets_past_a_large_one() {
    let mut tree = grown(2);
    tree.set_ratio(&Path::new(), 0.2);
    tree.shift(0, Side::Right, AREA, GAP);
    assert_eq!(rows(&tree), [[1, 0]]);
    assert_eq!(rect_of(&tree, 0).w, rect_of(&tree, 1).w);
}

#[test]
fn a_stale_place_still_inserts_the_window() {
    let mut tree = grown(5);
    let place = tree.remove(4).unwrap();
    tree.remove(3);
    tree.remove(2);
    tree.insert(4, &place);
    assert!(tree.contains(4));
    assert_tiles(&tree);
}

#[test]
fn neighbors_are_found_by_what_is_on_screen() {
    let tree = grown(3);
    let slots = tree.arrange(AREA, GAP);
    let windows: Vec<_> = slots.iter().map(|(ids, rect)| (ids[0], *rect)).collect();
    assert_eq!(neighbor(&windows, 2, Side::Left), Some(0));
    assert_eq!(neighbor(&windows, 2, Side::Top), Some(1));
    assert_eq!(neighbor(&windows, 1, Side::Bottom), Some(2));
    assert_eq!(neighbor(&windows, 1, Side::Right), None);
    assert_eq!(neighbor(&windows, 0, Side::Top), None);
}

#[test]
fn a_boundary_can_be_dragged_from_either_side() {
    let tree = grown(3);
    assert!(tree.edge(0, Side::Top, AREA, GAP).is_none());
    // On the right there is only the screen, so the left one stands in.
    for (id, side) in [(0, Side::Right), (2, Side::Left), (1, Side::Right)] {
        let mut tree = tree.clone();
        let edge = tree.edge(id, side, AREA, GAP).unwrap();
        for by in [-300.0, 40.0, 100.0] {
            tree.move_edge(&edge, by, AREA, GAP);
            assert_eq!(rect_of(&tree, 0).w, 785.0 + by);
            assert_eq!(rect_of(&tree, 2).w, 785.0 - by);
        }
    }
}

#[test]
fn only_the_edge_in_the_hand_moves() {
    // 0 and 1 share the left side, next to each other, and 2 has the right one.
    let mut tree = grown(2);
    let place = tree.place_at(vec2(20.0, 50.0), AREA, GAP, None);
    tree.insert(2, &place);
    tree.turn(2);
    assert_eq!(rows(&tree), [[2, 0, 1]]);
    let before = [2, 0, 1].map(|id| rect_of(&tree, id));

    let edge = tree.edge(0, Side::Right, AREA, GAP).unwrap();
    for by in [120.0, -90.0, 33.0] {
        tree.move_edge(&edge, by, AREA, GAP);
        assert_eq!(rect_of(&tree, 2), before[0], "it is behind the window");
        assert_eq!(rect_of(&tree, 0).x, before[1].x);
        assert_eq!(rect_of(&tree, 0).w, before[1].w + by);
        assert_eq!(rect_of(&tree, 1).max(), before[2].max());
        assert_tiles(&tree);
    }
    // Far beyond what there is room for.
    for by in [-5000.0, 5000.0] {
        tree.move_edge(&edge, by, AREA, GAP);
        assert_tiles(&tree);
    }
    tree.move_edge(&edge, 0.0, AREA, GAP);
    assert_eq!([2, 0, 1].map(|id| rect_of(&tree, id)), before);
}

/// 0 on the left, and on the right 1 with two more as tabs.
fn with_tabs() -> Tree<u32> {
    let mut tree = grown(2);
    for id in [2, 3] {
        let place = tree.place_among(id - 1).unwrap();
        tree.insert(id, &place);
    }
    tree
}

#[test]
fn a_window_dropped_on_the_middle_of_tabs_becomes_one_of_them() {
    let tree = with_tabs();
    let slot = rect_of(&tree, 1);
    let tabs = |tree: &Tree<u32>, point: Vec2, tabs| {
        let mut tree = tree.clone();
        let place = tree.place_at(point, AREA, GAP, tabs);
        tree.insert(9, &place);
        assert_tiles(&tree);
        tree.tabs(9).to_vec()
    };
    assert_eq!(tabs(&tree, slot.center(), Some(TABS)), [1, 2, 3, 9]);
    assert_eq!(
        tabs(&tree, slot.center(), None),
        [9],
        "only if that was wanted"
    );
    assert_eq!(tabs(&tree, slot.at(vec2(0.2, 0.5)), Some(TABS)), [9]);

    // A window without tabs is divided, unless they all came from there.
    let alone = rect_of(&tree, 0).center();
    assert_eq!(tabs(&tree, alone, Some(TABS)), [9]);
    let home = Some(0);
    assert_eq!(tabs(&tree, alone, Some(Tabs { home, ..TABS })), [0, 9]);
    // Or somebody has waited for it.
    let open = Some(Tabs { open: home, ..TABS });
    assert_eq!(tabs(&tree, alone, open), [0, 9]);
    let edge = rect_of(&tree, 0).at(vec2(0.5, 0.2));
    assert_eq!(tabs(&tree, edge, open), [9]);
    let found = |point| tree.alone_at(point, AREA, GAP, TABS);
    assert_eq!(found(alone), Some(0));
    assert_eq!([found(edge), found(slot.center())], [None; 2]);
}

#[test]
fn a_tab_goes_where_the_cursor_is_among_the_others() {
    let tree = with_tabs();
    let slot = rect_of(&tree, 1);
    let at = |x: f64, y: f64| {
        let point = vec2(slot.x + slot.w * x, slot.y + y);
        let place = tree.place_among_tabs_at(point, AREA, GAP, TABS)?;
        let mut tree = tree.clone();
        tree.insert(9, &place);
        Some(tree.tabs(9).to_vec())
    };
    assert_eq!(at(0.1, 5.0), Some(vec![9, 1, 2, 3]));
    assert_eq!(at(0.6, 5.0), Some(vec![1, 2, 9, 3]));
    assert_eq!(at(0.99, 5.0), Some(vec![1, 2, 3, 9]));
    assert_eq!(at(0.6, 40.0), None, "below the tabs");

    // A window has no tabs, unless one is being offered.
    let point = rect_of(&tree, 0).at(vec2(0.1, 0.01));
    let offered = Tabs {
        offered: Some(0),
        ..TABS
    };
    let place = |tabs| tree.place_among_tabs_at(point, AREA, GAP, tabs);
    assert_eq!(place(TABS), None);
    assert_eq!(place(offered).unwrap().tab, Some((0, 0)));
}

#[test]
fn new_windows_join_tabs_but_never_start_them() {
    let mut tree = with_tabs();
    let slots = tree.arrange(AREA, GAP).len();
    let place = tree.place_for_new(Some(2), AREA.min(), AREA, GAP);
    tree.insert(4, &place);
    assert_eq!(tree.tabs(4), [1, 2, 4, 3], "right after the one in use");
    assert_eq!(tree.arrange(AREA, GAP).len(), slots);

    // 9 is in somebody's hand.
    let place = tree.place_for_new(Some(9), rect_of(&tree, 1).center(), AREA, GAP);
    let mut changed = tree.clone();
    changed.insert(5, &place);
    assert_eq!(changed.tabs(5), [1, 2, 4, 3, 5]);

    let place = tree.place_for_new(Some(0), AREA.min(), AREA, GAP);
    tree.insert(5, &place);
    assert_eq!(tree.tabs(5), [5]);
}

#[test]
fn a_tab_can_leave_and_come_back() {
    let tree = with_tabs();
    for id in 1..=3 {
        let mut changed = tree.clone();
        let place = changed.remove(id).unwrap();
        assert!(changed.tabs(id).is_empty());
        let mut next_to_it = changed.clone();
        changed.insert(id, &place);
        assert_eq!(changed, tree);

        next_to_it.insert(id, &place.outside(Side::Left));
        assert_eq!(next_to_it.tabs(id), [id]);
        assert_eq!(rect_of(&next_to_it, id).x, rect_of(&tree, id).x);
        assert_tiles(&next_to_it);
    }

    // Nobody is left to share a slot with.
    let mut tree = grown(2);
    let place = tree.place_among(1).unwrap();
    tree.remove(1);
    tree.insert(2, &place);
    assert_eq!(tree.tabs(2), [2]);
}

#[test]
fn a_window_gets_the_room_it_needs() {
    let mut tree = grown(2);
    tree.set_need(0, vec2(1000.0, 0.0));
    assert_eq!(rect_of(&tree, 0), Rect::new(10.0, 40.0, 1000.0, 850.0));
    assert_eq!(rect_of(&tree, 1), Rect::new(1020.0, 40.0, 570.0, 850.0));
    // It has more than that anyway.
    tree.set_need(0, vec2(500.0, 300.0));
    assert_eq!(rect_of(&tree, 0).w, 785.0);
    tree.set_need(0, Vec2::ZERO);
    assert_eq!(tree, grown(2));
}

#[test]
fn those_further_away_make_room_before_a_neighbour_gets_too_small() {
    // 0 | 1 above 2 | 3, with 2 and 3 a quarter of the screen wide.
    let mut tree = grown(4);
    assert_eq!(rect_of(&tree, 3).w, 387.0);
    tree.set_need(3, vec2(600.0, 0.0));
    assert_eq!(rect_of(&tree, 3).w, 600.0);
    assert_eq!(rect_of(&tree, 2).w, COMFORT.x);
    assert_eq!(rect_of(&tree, 0).w, 1580.0 - 600.0 - COMFORT.x - 2.0 * GAP);
    assert_eq!(tree.misfit(AREA, GAP), None);
    assert_tiles(&tree);
}

#[test]
fn the_one_that_is_furthest_from_fitting_does_not_fit() {
    let mut tree = grown(4);
    tree.set_need(0, vec2(800.0, 0.0));
    tree.set_need(3, vec2(1000.0, 400.0));
    assert_eq!(tree.misfit(AREA, GAP), Some(3));
    tree.remove(3);
    assert_eq!(tree.misfit(AREA, GAP), None);
    assert_eq!(rect_of(&tree, 0).w, 800.0);
}

#[test]
fn what_a_window_needs_is_what_its_tabs_leave() {
    let mut tree = Tree::default();
    tree.set_tab_height(26.0);
    tree.set_need(0, vec2(0.0, 700.0));
    assert_eq!(tree.need(&[0]), vec2(0.0, 700.0));
    assert_eq!(tree.need(&[1, 0]), vec2(0.0, 726.0));
    // Whoever is content with any height does not need more for that.
    tree.set_need(0, vec2(500.0, 0.0));
    assert_eq!(tree.need(&[1, 0]), vec2(500.0, 0.0));
}

#[test]
fn whatever_windows_need_they_have_it_or_do_not_fit() {
    let mut seed = 7;
    for _ in 0..2000 {
        let mut tree = grown(1);
        for id in 1..2 + (random(&mut seed) * 6.0) as u32 {
            let point = AREA.min() + AREA.size().scale(vec2(random(&mut seed), 0.5));
            tree.insert(id, &tree.place_at(point, AREA, GAP, None));
            // Somebody leaves next to nothing to one of them.
            if let Some(edge) = tree.edge(id, Side::Left, AREA, GAP) {
                let by = (random(&mut seed) - 0.5) * 4.0 * AREA.w;
                tree.move_edge(&edge, by.round(), AREA, GAP);
            }
            if random(&mut seed) < 0.4 {
                let need = vec2(random(&mut seed) * 1200.0, random(&mut seed) * 600.0);
                tree.set_need(id, need.round());
            }
        }
        while let Some(id) = tree.misfit(AREA, GAP) {
            assert!(tree.need(&[id]) != Vec2::ZERO);
            tree.remove(id);
        }
        assert_tiles(&tree);
        let mut content = tree.clone();
        content.needs.clear();
        let plain = content.arrange(AREA, GAP);
        for ((ids, slot), (_, plain)) in tree.arrange(AREA, GAP).into_iter().zip(plain) {
            let least = plain.size().min(COMFORT).max(tree.need(ids));
            assert!(slot.w >= least.x && slot.h >= least.y, "{slot:?} {least:?}");
        }
    }
}

/// Some windows, of which some need room. All of them fit.
fn crowd(seed: &mut u64) -> Tree<u32> {
    let mut tree = grown(1);
    for id in 1..2 + (random(seed) * 6.0) as u32 {
        let point = AREA.min() + AREA.size().scale(vec2(random(seed), random(seed)));
        tree.insert(id, &tree.place_at(point, AREA, GAP, None));
        if random(seed) < 0.4 {
            let need = vec2(random(seed) * 1200.0, random(seed) * 600.0);
            tree.set_need(id, need.round());
        }
    }
    while let Some(id) = tree.misfit(AREA, GAP) {
        tree.remove(id);
    }
    tree
}

#[test]
fn a_window_that_is_made_larger_does_not_get_smaller() {
    let mut seed = 11;
    for _ in 0..2000 {
        let tree = crowd(&mut seed);
        let slots: Vec<_> = (tree.arrange(AREA, GAP).into_iter())
            .map(|(ids, slot)| (ids[0], slot))
            .collect();
        let (id, before) = slots[(random(&mut seed) * slots.len() as f64) as usize];
        let side =
            [Side::Left, Side::Right, Side::Top, Side::Bottom][(random(&mut seed) * 4.0) as usize];
        let Some(edge) = tree.edge(id, side, AREA, GAP) else {
            continue;
        };
        let size = |tree: &Tree<u32>, id| match side.axis() {
            Axis::X => rect_of(tree, id).w,
            Axis::Y => rect_of(tree, id).h,
        };
        let (is_first, is) = (
            tree.path_to(id).unwrap()[edge.path.len()] == 0,
            size(&tree, id),
        );
        let mut moved = tree.clone();
        for by in [48.0, -48.0, 300.0, -300.0, 0.0] {
            moved.move_edge(&edge, by, AREA, GAP);
            let (now, outward) = (size(&moved, id), if is_first { by } else { -by });
            let what = format!("{id} at {side:?} by {by}: {is} to {now}, {tree:?}");
            assert!((now - is) * outward >= 0.0, "{what}");
            assert!((now - is).abs() <= by.abs() + 2.0, "{what}");
            assert_tiles(&moved);
            for (other, _) in &slots {
                let (slot, need) = (rect_of(&moved, *other), moved.need(&[*other]));
                assert!(slot.w >= need.x && slot.h >= need.y, "{other} of {what}");
            }
        }
        // Back where it was, everything is as before.
        assert_eq!(rect_of(&moved, id), before);
        for (other, slot) in &slots {
            assert_eq!(rect_of(&moved, *other), *slot, "{tree:?}");
        }
    }
}

#[test]
fn a_boundary_that_was_held_up_moves_back_at_once() {
    let mut tree = grown(2);
    tree.set_need(1, vec2(700.0, 0.0));
    for _ in 0..10 {
        let edge = tree.edge(0, Side::Right, AREA, GAP).unwrap();
        tree.move_edge(&edge, 40.0, AREA, GAP);
    }
    assert_eq!(rect_of(&tree, 1).w, 700.0);
    let edge = tree.edge(0, Side::Right, AREA, GAP).unwrap();
    tree.move_edge(&edge, -40.0, AREA, GAP);
    assert_eq!(rect_of(&tree, 1).w, 740.0);
}
