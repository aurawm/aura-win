//! Programs that aura-win has rules for without anybody writing them.

use super::*;

impl Room {
    /// Opens a window with these names somewhere in the middle, where its program wants it.
    fn open_known(&mut self, app_id: &str, class: &str, title: &str) -> Handle {
        let handle = {
            let mut desktop = self.desktop();
            let handle = desktop.open(app_id);
            let window = desktop.window(handle);
            window.names.class = class.into();
            window.names.title = title.into();
            window.set_frame(MIDDLE);
            handle
        };
        self.wait(0.5);
        handle
    }
}

const MIDDLE: Rect = Rect::new(600.0, 300.0, 700.0, 400.0);
const WIN_UI: &str = "WinUIDesktopWin32WindowClass";

#[test]
fn a_launcher_moves_nothing_and_is_not_moved() {
    for (app_id, class) in [
        ("Microsoft.CmdPal.UI", WIN_UI),
        ("PowerToys.PowerLauncher", "HwndWrapper[PowerToys]"),
        ("PowerToys.Peek.UI", WIN_UI),
    ] {
        let mut room = Room::with("", |_| {});
        let a = room.open("a");
        for _ in 0..3 {
            let launcher = room.open_known(app_id, class, "Command Palette");
            assert_eq!(room.frame(a), WHOLE, "{app_id}");
            assert_eq!(room.frame(launcher), MIDDLE, "{app_id}");
            // It has the focus for as long as it is there.
            assert_eq!(room.desktop().foreground, Some(launcher));
            room.desktop().close(launcher);
            room.wait(0.5);
            assert_eq!(room.frame(a), WHOLE, "{app_id}");
        }
    }
}

#[test]
fn the_settings_of_such_a_tool_are_a_usual_window() {
    let mut room = Room::with("", |_| {});
    let a = room.open("a");
    let settings = room.open_known("PowerToys.Settings", WIN_UI, "PowerToys Settings");
    assert_ne!(room.frame(a), WHOLE);
    assert!(!room.window(settings).is_floating());
}

#[test]
fn small_windows_of_browsers_are_no_tiles() {
    let mut room = Room::with("", |_| {});
    let a = room.open("a");
    let dialog = room.open_known("waterfox", "MozillaDialogClass", "Open file");
    assert!(room.window(dialog).is_floating());
    for (app_id, class, title) in [
        ("firefox", "MozillaDialogClass", "Picture-in-Picture"),
        ("chrome", "Chrome_WidgetWin_1", "Picture in picture"),
    ] {
        let video = room.open_known(app_id, class, title);
        assert_eq!(room.frame(video), MIDDLE);
        // It goes on wherever one goes.
        room.act("workspace 2");
        assert!(room.is_on_screen(video));
        room.act("workspace 1");
    }
    assert_eq!(room.frame(a), WHOLE);
    let page = "Picture in picture - Google Chrome";
    let page = room.open_known("chrome", "Chrome_WidgetWin_1", page);
    assert!(!room.window(page).is_floating());
}

#[test]
fn the_user_has_the_last_word_about_known_programs() {
    let own = "[[rule]]\napp-id = \"Microsoft.CmdPal.UI\"\nignore = false";
    let mut room = Room::with(own, |_| {});
    let a = room.open("a");
    let launcher = room.open_known("Microsoft.CmdPal.UI", WIN_UI, "Command Palette");
    assert!(!room.window(launcher).is_floating());
    assert_ne!(room.frame(a), WHOLE);
    // Another rule for the same program does not bring it back by accident.
    let own = "[[rule]]\napp-id = \"Microsoft.CmdPal.UI\"\nworkspace = 2";
    let mut room = Room::with(own, |_| {});
    let launcher = room.open_known("Microsoft.CmdPal.UI", WIN_UI, "Command Palette");
    assert_eq!(room.frame(launcher), MIDDLE);
}
