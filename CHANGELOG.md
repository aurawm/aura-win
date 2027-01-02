# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Record user-visible behavior changes here; omit internal refactors, chores, and
documentation fixes that users cannot observe. Add new entries under
`Unreleased`, describe the outcome rather than the implementation, and move
entries into a dated version section when a release is tagged. Remove section
headings that have no entries for a release.

## [Unreleased]

### Added

- One workspace turns into another one where it is. `workspaces = "slide"` in the new section
  `[animation]` has both slide past as before. The nine screens of a workspace always slide.
- Windows glide as slowly at the beginning as in the end. `curve = "spring"` has them set off fast as
  before.
- When the focus moves to another window, the colours of both borders turn into each other.
  `border-time` says how long that takes.
- All other windows have a border as well, in the colour `border-unfocused`. `""` leaves it to Windows.
- `opacity-unfocused` lets one see through windows without the focus. They get there bit by bit, in
  `opacity-time`. It is off at first, and windows are as before once aura-win ends, also after a crash.
- With `mod` held down the wheel goes to the screen of the workspace above or below, and with shift
  as well to the one on the left or right. The program does not hear of the wheel then, unless it
  fills the screen or gets all keys. `scroll-with-modifier` turns that off.
- While you hold a window with `mod` and a button, the mouse pointer shows which way it goes: arrows
  to all sides when you move it, and along the edges that follow the mouse when you resize it.

## [0.1.0-alpha.1] - 2026-12-31

The first release.

### Added

- Tiles, ten workspaces per screen, floating windows, fullscreen and a scratchpad for the
  windows of all programs, with keys, rules and a configuration that can be reloaded.
- Tiles can be dragged and resized with the mouse. The others make room or follow the edge
  meanwhile, and a tile lands exactly where that room was.
- With `mod` held down a window can be taken anywhere, tiles as well as those that float: the left
  button moves it, and the right one resizes it at the closest corner. The program does not hear of
  these clicks, unless it fills the screen or gets all keys. `drag-with-modifier` turns that off.
- Windows have no title bar while aura-win runs, and no strip is left of it. They get it back when
  aura-win ends, also after a crash. Title bars that programs draw themselves stay, and so do those
  of windows with a fixed size. `title-bars = true` keeps all of them, and `title-bar` in a rule
  decides for one program.
- Windows glide to their new place and size when tiles change places, make room, turn from side by
  side to one above the other, or get larger with a key. The compositor of Windows moves them as
  often as the screen shows a new picture, however busy the programs are. Those draw their window
  only once, and one does not see them do it. A window that has just opened or come back is at its
  place at once, and one that you carry stays in front. `glide-time` in the configuration says how
  long it takes. 0 turns it off, and so does the setting "Animation effects" of Windows.
- Floating windows are always on top, whatever you click or point at, except in the overview,
  also while it closes, and where a window fills the screen. Tiles never are, even if their program
  is set to be, as some terminals are. So they glide like the others and hide no floating window. All
  windows are as they were when aura-win stops.
- Going to another of the nine screens of a workspace has everything slide past, together with what
  lies in between. So does going to another workspace: one with a higher number comes from the
  right. Whoever turns back on the way does so without a jump. That also takes as long as
  `glide-time` says.
- `overview` shows all nine screens of a workspace at once, with live pictures of the windows. A
  click goes to a window or to an empty screen, and a window can be dragged to another one. The
  arrow keys, return and escape work there as well. It is on `mod+o`.
- A window gets the focus when the mouse points at it, and the cursor goes along when a key takes
  you to another window or screen. `focus-follows-mouse` and `cursor-follows-focus` turn that off.
- A bar at the top of each screen shows the workspaces that have windows, which one you are on, the
  title of the focused window, the date and the time. A click on a number goes to that workspace.
  It stays in sight when you maximise a window.
  `bar-height` in the configuration says how high it is, and 0 turns it off.
- The bar can show the last line that a command of yours has written, next to the time.
  `status-command` in the configuration says which command. It ends together with aura-win, and
  hears of clicks and of the wheel on its text. The text can have colours, columns that show how loud
  something is, and larger icons.
- `[bar]` in the configuration says what is in the bar and what it looks like: at the top or at the
  bottom, in which order, with which font and colours, how much of the wallpaper one sees behind it,
  whether there is a box around each block, and how the clock writes the time, also with seconds.
- The bar can show the icons of all windows on its screen. A click goes to a window, minimises it if
  it has the focus already, and brings it back if somebody has minimised it.
- Without Explorer aura-win shows the wallpaper itself, as it is set in Windows, and an empty
  workspace can have the focus there. It makes way as soon as Explorer is back. `wallpaper = false`
  turns that off.
- Without Explorer all windows can use the room that its taskbar and other bars have left behind, and
  minimised windows leave no title behind at the bottom of the screen.
- An icon on the taskbar, with a menu for the overview, the page about the keys, the configuration,
  the log, starting at sign-in, and quitting. "Open configuration" writes down the defaults first
  if there is no file yet.
- Windows that share a slot have tabs with their titles above them. A click on a tab shows its
  window, and a tile that you hold on the middle of another one becomes a tab. `tab-height` in the
  configuration says how high the tabs are, and 0 turns them off.
- A rule can send the windows of a program to a workspace, and with `follow = true` it takes you
  there as well when you start the program.
- Launchers and small tools are left alone without a rule of your own: the Command Palette and the
  other tools of PowerToys, and videos that a browser keeps on top. Dialogs of Firefox and its
  relatives float. A rule with `ignore = false` or `floating = false` changes that.
- `take-to` sends a window to a workspace as `send-to` does, and takes you there as well. No key
  does that until you bind one.
- `minimise` minimises a window, and `restore` brings back the one that was minimised last, also if
  that was with the mouse. They are on `mod+m` and `mod+shift+m`. A window that floats still does
  when it comes back, and is where it was.
- `focus floating` goes to the floating window that was used last, or back to the tiles. It is on
  `mod+t`.
- `take-keys` gives all keys to a game or a remote desktop while it has the focus, and takes them
  back. A rule with `all-keys = true` gives them to every window of a program.
- `show-keys` shows what all the keys do, just as they are configured, until you press any key.
- `lock` locks the screen, and `screens-off` switches all screens off until you touch a key or the
  mouse.
- `aura autostart on` and `off`: whether it starts when the user signs in.
- Windows that cannot be as small as their tile get more room from the others. If there is not
  enough, they float until there is.
- Windows stay on their workspace when a monitor is switched off or unplugged, the screen is locked
  or the computer sleeps, even if Windows minimises or moves them.
- Windows go back to where they were when aura-win stops, also if that is because you sign out.
- If aura-win crashes in the background it starts again by itself, and a message says so if that
  does not help. Windows go back to where they were then, and after a crash in a console.
- Keys and new windows do not have to wait while other programs keep the processor busy, for example
  while a game loads.
- The program `aura` with the commands `start`, `run`, `stop`, `do`, `state`, `windows` and
  `rescue`.

[Unreleased]: https://github.com/aurawm/aura-win/compare/v0.1.0-alpha.1...HEAD
[0.1.0-alpha.1]: https://github.com/aurawm/aura-win/releases/tag/v0.1.0-alpha.1
