# aura-win

A tiling window manager for Windows with the core of
[aura](https://github.com/aurawm/aura).

![Windows open as tiles, move, get larger, become tabs and float. Then the picture slides to another
workspace and to another screen of the same one, and the overview shows all of them at
once.](docs/trailer.webp)

The film has larger letters than usual and `glide-time = 350`, so that one can see what happens.

aura-win is an alpha: expect rough edges, and the configuration may still change.

## Overview

aura-win arranges the windows of your programs as tiles, on ten workspaces per screen, and
is made to run all day. `dwm.exe`, the compositor of Windows, keeps running underneath: no
program can replace it. See [docs/STATUS.md](docs/STATUS.md) for what works and what has not
been tried yet.

## Getting Started

You need Windows 11. Quit other tiling window managers first, because two of them fight over the
same windows and keys.

Download the zip file from the [latest release](https://github.com/aurawm/aura-win/releases), unpack
it to a folder where it can stay, and open a terminal there:

```sh
.\aura windows   # lists what it would manage, and changes nothing
.\aura run       # manages windows until you press ctrl+c or alt+shift+e
```

Nobody has signed `aura.exe`, so Windows may warn you when you start it for the first time. To build
it yourself instead, you need Rust 1.88 or later. `cargo build --release` puts it into
`target\release`.

`aura start` does the same in the background, and `aura stop` ends it. All windows go
back to where they were. `aura --help` lists all commands.

If it crashes in the background it starts again by itself. If that does not help either, all windows
go back and a message says where the log is. In a console they go back at once.

`aura autostart on` has Windows start it whenever you sign in, and `aura autostart off`
ends that. It starts the program from where it is now, so do that again if you move it.

| Keys | What they do |
| --- | --- |
| alt+h, j, k, l or arrows | go to another window |
| alt+shift+h, j, k, l or arrows | move the window |
| alt+ctrl+h, j, k, l | resize it |
| alt+1 to alt+0 | go to a workspace |
| alt+shift+1 to alt+shift+0 | send the window there; with `take-to` instead of `send-to` you go along |
| alt+ctrl+left, down, up, right | go to another of the nine screens of the workspace |
| alt+scroll, alt+shift+scroll | the same, up and down or left and right |
| alt+o | see all nine at once |
| alt+return | open a terminal |
| alt+ctrl+shift+h, j, k, l | make it a tab of the window on that side |
| alt+n, alt+shift+n | show the next tab, or the previous one |
| alt+q | close the window |
| alt+m, alt+shift+m | minimise the window, or bring back the last one |
| alt+f, alt+shift+f | fullscreen inside the margin, or on the whole screen |
| alt+shift+space | let the window float |
| alt+t | go to the floating windows, or back to the tiles |
| alt+shift+g | give all keys to a game or a remote desktop, or take them back |
| alt+shift+escape, alt+shift+p | lock the screen, or switch all screens off |
| alt+shift+/ | show what all the keys do, until you press any key |
| alt+shift+c | use the changed configuration |
| alt+shift+e | quit |

Windows have no title bar as long as aura-win runs, and no strip is left of it. They get it back when
aura-win ends, also after a crash. What programs such as browsers draw at the top themselves is a
part of their window and stays, and windows of a fixed size keep their title bar. To keep all of
them, set `title-bars = true`, and for one program there is a rule:

```toml
[[rule]]
app-id = "notepad++"
title-bar = true
```

With alt held down you can take a window anywhere: drag with the left button to put it somewhere
else, or with the right one to resize it at the closest corner. The others make room meanwhile. The
program below does not hear of these clicks. If you need them there, turn that off with
`drag-with-modifier = false`.

Where a window still has a title bar or edges, you can drag those as well, and escape puts it back.

Every workspace is three screens wide and three high. With alt held down, each notch of the wheel
goes one screen up or down, and with alt and shift one to the left or right. Programs do not hear of
the wheel then, unless they fill the screen or get all keys. `scroll-with-modifier = false` turns
that off.

alt+o shows all nine at once, with live pictures of their windows. Click a window or an empty screen
to go there, or drag a window to another one. The arrow keys and return choose a screen as well, and
escape or alt+o goes back.

Windows glide to their new place and size when the layout changes. `glide-time` says how long that
takes, also for the overview, and `glide-time = 0` turns it off. They also jump if "Animation
effects" is off in the settings of Windows. If you go to another of the nine screens or to another
workspace, all windows slide past until you are there. Another workspace appears where the last one
fades. `workspaces = "slide"` has it slide past as well, and `curve = "spring"` has everything set off
fast.

The colours of borders turn into each other when the focus moves on. With `opacity-unfocused = 0.9`
all windows but the one with the focus let a bit of what is behind them through.

The bar at the top of each screen shows the workspaces with windows, the title of the focused
window and the time. A click on a number goes to that workspace. `bar-height = 0` turns it off.

What is in it and what it looks like is up to you. It can be at the bottom, show the wallpaper
behind it, have a box around each block, and show the icons of all windows. A click on one of those
goes to its window, minimises it, or brings it back:

```toml
[bar]
position = "bottom"
left = ["workspaces", "windows"]
middle = ["icon + title"]
clock = "%a %d %b %H:%M:%S"
font = "JetBrainsMono NFP"
opacity = 0.0
block = "#232831"
margin = 4
```

Next to the time it can show whatever a command of yours writes, always the last line:

```toml
status-command = 'powershell -NoProfile -ExecutionPolicy Bypass -File "C:\bar.ps1"'
```

```powershell
while ($true) {
    $system = Get-CimInstance Win32_OperatingSystem
    '{0:n1} GB free' -f ($system.FreePhysicalMemory / 1MB)
    Start-Sleep 5
}
```

Tabs divide the line into parts. The command can read what the mouse does with them, one line each:
`2 left` and `2 right` are clicks on the second part, and `2 up` and `2 down` come from the wheel.
Each part can have a place of its own in the bar, such as `"status 2"`, and colours as in a terminal.

aura-win has an icon on the taskbar. A click opens a menu with the overview, the page about the
keys, the configuration, the log, starting at sign-in, and quitting. Windows may first put the icon
behind the arrow next to the others. You can drag it out from there.

aura-win also runs without Explorer. Then it shows the wallpaper from the settings of Windows
itself, and `wallpaper = false` turns that off. Your windows can use the room where the taskbar was,
a few seconds after Explorer has ended. Everything else that belongs to Explorer is gone: the
taskbar with all icons, the start menu, and the icons on the desktop. Other programs draw wallpapers
that move into the window of Explorer, so those do not show either. Explorer also starts whatever is
to start at sign-in. If it does not run then, `aura autostart on` does nothing.

Several windows can share a slot. Then they have tabs above them, and a click on a tab shows its
window. To make a tile a tab, use the key or hold it on the middle of another tile for a moment. To
make a tab a tile again, move it with a key or drag its window away.

A window gets the focus as soon as you point at it, and the cursor goes along when a key takes you
to another one. `focus-follows-mouse = false` and `cursor-follows-focus = false` turn that off.

A program can have a workspace of its own, with a rule in the configuration. With `follow = true`
you go there as well when you start it:

```toml
[[rule]]
app-id = "discord"   # the file of the program without ".exe"
workspace = 2
follow = true
```

Games and remote desktops can have all keys from the start:

```toml
[[rule]]
app-id = "mstsc"
all-keys = true
```

To change any of this, choose "Open configuration" in the menu of the icon. If there is none yet,
that copies [resources/config.toml](resources/config.toml) to
`%USERPROFILE%\.config\aura-win\config.toml`. It describes every option and action. In the
background, aura-win writes its log to `%LOCALAPPDATA%\aura-win\aura-win.log`.

## Development

```sh
cargo test                                      # live tests use desktops nobody sees
cargo test --lib keys_arrive -- --ignored       # presses F24 on your own desktop
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

GitHub checks the format, the lints and the unit tests for every push and pull request. The live
tests need a desktop, so they only run on your own computer, and those that take photos only while
its screen is on. If one of them fails while you use it, run them one after the other with
`cargo test --test live -- --test-threads=1`.

## Documentation

See [docs/INDEX.md](docs/INDEX.md). Release history is in
[CHANGELOG.md](CHANGELOG.md).

## Project Policies

- [Security](SECURITY.md)
- [Contributing](CONTRIBUTING.md)
- [Support](SUPPORT.md)
