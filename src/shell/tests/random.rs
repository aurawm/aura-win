//! Thousands of random things happen, and nothing may be wrong after any of them.

use super::*;
use crate::config::WORKSPACES;

/// Whatever happens in whatever order, no window may get lost or overlap.
/// Cells in which nobody can see what has the focus, because another window is fullscreen
/// and in front of it once both have landed.
fn blind_cells(shell: &Shell) -> Vec<CellId> {
    let place = |id| shell.stack.iter().position(|other| *other == id);
    let is_blind = |index: &CellId| {
        let cell = &shell.cells[*index];
        let (Some(large), Some(focused)) = (cell.fullscreen, cell.focus.last().copied()) else {
            return false;
        };
        let floats = shell.windows[&focused].is_floating();
        large.id != focused && !(floats && place(focused) > place(large.id))
    };
    CellId::all().filter(is_blind).collect()
}

#[test]
fn random_use_keeps_the_shell_consistent() {
    use_at_random(false);
}

#[test]
fn random_use_with_a_preview_keeps_the_shell_consistent() {
    use_at_random(true);
}

fn use_at_random(preview: bool) {
    // What goes wrong takes several things in a row that few of them do.
    let most_tabs = (1..=5).map(|seed| use_with(seed, preview)).max();
    assert!(most_tabs > Some(2), "tabs were hardly tried");
}

/// Does all kinds of things. Returns how many tabs there were in a slot at most.
fn use_with(mut seed: u64, preview: bool) -> usize {
    let mut random = move |max: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % max
    };
    let sides = [Side::Left, Side::Right, Side::Top, Side::Bottom];
    let mut desk = Desk::with_preview(preview, 3);
    let mut most_tabs = 0;
    for step in 0..6000 {
        let ids: Vec<_> = desk
            .shell
            .windows
            .iter()
            .filter(|(_, w)| w.closing.is_none())
            .map(|(id, _)| *id)
            .collect();
        let any = ids.get(random(ids.len().max(1))).copied();
        let point = vec2(random(3000) as f64 - 200.0, random(1100) as f64 - 100.0);
        match (random(32), any) {
            (0 | 1, _) if ids.len() < 9 => {
                let size = vec2(300.0, 200.0 + random(400) as f64);
                let position = vec2(random(2) as f64, random(2) as f64);
                let floating = (random(3) == 0).then_some(Floating {
                    size,
                    spot: Spot::Share(position),
                });
                let cell = match random(3) {
                    0 => desk.shell.active_cell(),
                    1 => desk.shell.view(random(4)),
                    _ => CellId::of(random(4)).nth(random(CELLS)).unwrap(),
                };
                desk.shell.open(cell, floating);
            }
            (2, Some(id)) if ids.len() > 4 => desk.shell.close(id),
            (3, Some(id)) => desk.shell.toggle_floating(id),
            (4, Some(id)) => {
                let kind = [None, Some(Pseudo), Some(Real)][random(3)];
                match random(2) {
                    0 => desk.shell.set_fullscreen(id, kind),
                    _ => desk.shell.request_fullscreen(id, kind),
                }
            }
            (5, _) if random(3) == 0 => {
                desk.shell.show_workspace(random(4));
            }
            (5, _) if random(4) == 0 => {
                let back = random(2) == 0;
                let to = match random(2) {
                    0 => desk.shell.workspace_beside(back),
                    _ => desk.shell.last_workspace(),
                };
                if let Some(index) = to {
                    desk.shell.switch_to(index);
                }
            }
            (5, _) => {
                desk.shell.switch_to(random(4));
            }
            (6, _) => desk.shell.send_to(random(4)),
            (7, _) => {
                desk.shell.move_side(sides[random(4)], KEY_STEP);
            }
            (8, _) => {
                desk.shell.focus_side(sides[random(4)]);
            }
            (9, _) => desk.shell.resize_side(sides[random(4)], KEY_STEP),
            (10 | 11, Some(id)) => {
                desk.shell.end_resize();
                desk.shell
                    .begin_drag(id, desk.slot(id.0).center(), desk.now);
            }
            (12 | 13, _) => desk.move_to(point, 0.05 * random(8) as f64),
            (14, _) => desk.shell.end_drag(desk.now),
            // Much can happen until it is let go.
            (15, Some(id)) => {
                let across = [None, Some(Side::Left), Some(Side::Right)][random(3)];
                let down = [None, Some(Side::Top), Some(Side::Bottom)][random(3)];
                desk.shell.begin_resize(id, point, [across, down]);
            }
            (22 | 23, _) => desk
                .shell
                .resize_to(point + vec2(random(300) as f64 - 150.0, 40.0)),
            (24, _) => desk.shell.end_resize(),
            (16, _) if desk.shell.screens.len() == 1 => {
                let area = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
                desk.shell.add_screen("B".into(), area);
            }
            (17, _) if random(3) == 0 => desk.shell.remove_screen("B"),
            (18, _) => desk.shell.focus_tab(random(2) == 0),
            (19, _) => {
                desk.shell.join_side(sides[random(4)]);
            }
            (20, Some(id)) if random(2) == 0 => desk.shell.hover(id),
            (20, Some(id)) => {
                desk.shell.show(id);
            }
            (21, _) => desk.shell.toggle_split(),
            (25, _) => {
                desk.shell.look_side(sides[random(4)]);
            }
            (26, _) if random(3) == 0 => desk.shell.toggle_overview(),
            (26, _) => desk.shell.point_out(point),
            (27, _) => {
                let by = vec2(random(900) as f64 - 450.0, random(500) as f64 - 250.0);
                desk.shell.scroll(by * PULL, desk.now);
            }
            (28, _) => desk.shell.end_scroll(desk.now),
            (29, _) => desk.shell.toggle_scratchpad(),
            (30, Some(id)) => desk.shell.stow(id),
            _ => desk.wait(0.05),
        }

        let shell = &desk.shell;
        for (id, window) in &shell.windows {
            let trees = CellId::all().filter(|cell| shell.cells[*cell].tree.contains(*id));
            let trees = trees.count();
            let carried = shell
                .drag
                .as_ref()
                .is_some_and(|drag| drag.id == *id && drag.is_out());
            let expected = window.floating.is_none() && window.closing.is_none() && !carried;
            assert_eq!(trees, usize::from(expected), "step {step}: {id:?}");
            assert!(shell.body(*id).is_some(), "step {step}: {id:?}");
            let focusable = CellId::all()
                .filter(|cell| shell.cells[*cell].focus.contains(id))
                .count();
            assert_eq!(
                focusable,
                usize::from(window.closing.is_none()),
                "step {step}"
            );
        }
        for (i, screen) in shell.screens.iter().enumerate() {
            assert_eq!(shell.workspaces[screen.workspace].screen, i, "step {step}");
        }
        assert_eq!(
            blind_cells(shell),
            [],
            "step {step}: the focus cannot be seen"
        );
        let active = &shell.screens[shell.active_screen];
        let middle = shell.middle().expect("there is a screen");
        assert!(active.area.contains(middle), "step {step}: {middle:?}");
        for index in CellId::all() {
            let (cell, workspace) = (&shell.cells[index], &shell.workspaces[index.workspace]);
            let on_screen = workspace.screen < shell.screens.len()
                && shell.screens[workspace.screen].workspace == index.workspace
                && (shell.is_overview || workspace.view == index);
            for (ids, _) in cell.tree.arrange(SCREEN, 0.0) {
                let shown = cell.shown(ids);
                most_tabs = most_tabs.max(ids.len());
                for id in ids.iter().filter(|id| !shell.is_dragging(**id)) {
                    let window = &shell.windows[id];
                    assert_eq!(window.covered, *id != shown, "step {step}: {id:?}");
                    let expected = on_screen && *id == shown;
                    assert_eq!(window.visible, expected, "step {step}: {id:?}");
                    let mut tabs = window.tabs.clone();
                    tabs.retain(|id| *id != LANDING_SPOT);
                    let offered = window.tabs.len() > tabs.len();
                    let expected = if ids.len() > 1 || offered { ids } else { &[] };
                    assert_eq!(tabs, expected, "step {step}: {id:?}");
                }
            }
            if let Some(Fullscreen { id, .. }) = cell.fullscreen {
                let covered = shell.windows[&id].covered;
                assert!(!covered, "step {step}: {id:?} is fullscreen");
            }
        }
        for index in 0..WORKSPACES {
            let used = (shell.windows.values())
                .any(|window| window.cell.workspace == index && window.closing.is_none());
            assert_eq!(shell.workspace(index).is_empty, !used, "step {step}");
        }
    }
    desk.shell.end_drag(desk.now);
    desk.shell.end_resize();
    desk.shell.end_scroll(desk.now);
    if desk.shell.is_overview() {
        desk.shell.toggle_overview();
    }
    desk.wait(8.0);
    desk.assert_at_rest();
    for workspace in 0..WORKSPACES {
        assert!(desk.shell.camera(workspace).is_plain());
    }
    for (id, window) in &desk.shell.windows {
        let area = desk.shell.area_around(window.cell.workspace);
        let is_there = window.slot.overlaps(area);
        assert!(is_there || !window.visible, "{id:?} is not on its screen");
        // One that floats may stick out, but not from a cell further away.
        let is_tile = window.floating.is_none();
        assert!(
            !is_there || window.visible || window.covered || !is_tile,
            "{id:?}"
        );
    }
    most_tabs
}
