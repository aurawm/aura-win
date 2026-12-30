//! What keys and programs can have aura-win do.

use anyhow::{Result, bail, ensure};

use super::{Manager, Os};
use crate::config::Action;
use crate::geom::Vec2;
use crate::shell::{KEY_STEP, WindowId};

/// What is left to do for whoever runs the manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Nothing,
    ShowKeys,
    Reload,
    Quit,
}

impl<O: Os> Manager<O> {
    pub fn perform(&mut self, action: &Action, now: f64) -> Result<Request> {
        self.now = now;
        match action {
            Action::ShowKeys => return Ok(Request::ShowKeys),
            Action::Reload => return Ok(Request::Reload),
            Action::Quit => return Ok(Request::Quit),
            Action::Spawn(command) => self.os.run(command),
            Action::Terminal => self.os.run(&self.config.terminal),
            Action::Close => self.close_focused()?,
            Action::TakeKeys => self.take_keys()?,
            Action::Lock => self.os.lock()?,
            Action::ScreensOff => self.os.switch_screens_off()?,
            Action::Minimise => self.minimise_focused()?,
            Action::Restore => self.restore_last()?,
            Action::None => {}
            _ => {
                ensure!(!self.shell.screens().is_empty(), "there is no screen");
                self.arrange(action)?;
            }
        }
        Ok(Request::Nothing)
    }

    fn arrange(&mut self, action: &Action) -> Result<()> {
        let before = self.shell.focused();
        let takes_cursor = self.change(action)?;
        self.settle();
        let is_about_size = matches!(
            action,
            Action::Resize(_) | Action::ToggleSplit | Action::ToggleFullscreen(_)
        );
        if !is_about_size || self.shell.focused() != before {
            self.wish_for_focus(false);
        }
        self.apply();
        if takes_cursor {
            self.bring_cursor();
        }
        Ok(())
    }

    /// Has the shell do it, and says whether the cursor should come along.
    fn change(&mut self, action: &Action) -> Result<bool> {
        if *action == Action::Overview {
            return self.toggle_overview();
        }
        let shell = &mut self.shell;
        let focused = shell.focused();
        match *action {
            Action::ToggleFloating => {
                if let Some(id) = focused {
                    // Whatever has been found out about it may be wrong.
                    shell.set_need(id, Vec2::ZERO);
                    shell.toggle_floating(id);
                }
            }
            Action::ToggleFullscreen(kind) => {
                if let Some(id) = focused {
                    let kind = kind.unwrap_or(self.config.layout.fullscreen);
                    let is_on = shell.fullscreen_kind(id) == Some(kind);
                    shell.set_fullscreen(id, (!is_on).then_some(kind));
                }
            }
            Action::ToggleSplit => shell.toggle_split(),
            Action::NextTab => shell.focus_tab(true),
            Action::PreviousTab => shell.focus_tab(false),
            Action::Resize(side) => shell.resize_side(side, KEY_STEP),
            Action::Scratchpad => {
                shell.toggle_scratchpad();
                return Ok(self.is_cursor_elsewhere());
            }
            Action::Stow => {
                if let Some(id) = focused {
                    shell.stow(id);
                }
            }
            Action::SendTo(index) => shell.send_to(index),
            Action::TakeTo(index) => {
                shell.send_to(index);
                return Ok(focused.is_some_and(|id| shell.show(id)));
            }
            Action::Look(side) => {
                shell.look_side(side);
            }
            Action::Focus(side) => return Ok(shell.focus_side(side)),
            Action::FocusFloating => return Ok(shell.focus_other_layer()),
            Action::Move(side) => return Ok(shell.move_side(side, KEY_STEP)),
            Action::Join(side) => return Ok(shell.join_side(side)),
            Action::Workspace(index) => return Ok(shell.switch_to(index)),
            Action::WorkspaceBeside { back } => {
                let next = shell.workspace_beside(back);
                return Ok(next.is_some_and(|index| shell.switch_to(index)));
            }
            Action::LastWorkspace => {
                let last = shell.last_workspace();
                return Ok(last.is_some_and(|index| shell.switch_to(index)));
            }
            Action::ShowWindow(number) => {
                let id = self.apps.keys().find(|id| id.number() == number);
                let Some(id) = id else {
                    bail!("there is no window {number}");
                };
                shell.show(*id);
                return Ok(focused != Some(*id));
            }
            Action::Overview
            | Action::Terminal
            | Action::Spawn(_)
            | Action::Close
            | Action::Minimise
            | Action::Restore
            | Action::TakeKeys
            | Action::ShowKeys
            | Action::Lock
            | Action::ScreensOff
            | Action::Reload
            | Action::Quit
            | Action::None => {}
        }
        Ok(false)
    }

    fn close_focused(&mut self) -> Result<()> {
        let app = self.meant()?.and_then(|id| self.apps.get(&id));
        if let Some(handle) = app.map(|app| app.handle) {
            self.os.close(handle);
        }
        Ok(())
    }

    /// The window that is to go, which is only one that the user is looking at. If a window has
    /// the focus that aura-win leaves alone, the one that has it in the shell is not what they
    /// mean.
    pub(super) fn meant(&self) -> Result<Option<WindowId>> {
        let focused = self.shell.focused();
        let Some(handle) = focused.and_then(|id| Some(self.apps.get(&id)?.handle)) else {
            return Ok(None);
        };
        let foreground = self.os.foreground();
        let is_meant = foreground.is_none_or(|f| f == handle || self.os.is_desktop(f));
        // There it is the one that is marked.
        let is_meant = is_meant || self.shell.is_overview();
        ensure!(is_meant, "another window has the focus");
        Ok(focused)
    }
}
