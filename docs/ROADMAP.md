# Roadmap

## Direction

Reliability comes first, then the feel of aura, then the rest of a desktop.

## Next

In this order:

1. Windows that glide to their place instead of jumping there. Done when that is smooth with ten
   windows, can be turned off, keeps no program busier than one that is dragged, and an answer to a
   key still takes less than 100 ms.
2. The overview: all parts of a workspace at once, with pictures of the windows. Done when a click
   goes to a window, and dragging one there puts it somewhere else.
3. Trying the mouse on a real desktop: dragging and resizing tiles of real programs, also next to
   a window that cannot get small. Done when a tile always ends up where it was dropped, and an
   edge where it was let go or where there is no more room. The same goes for the focus that follows
   the mouse: done when no menu, launcher or dialog has closed because of it.
4. Starting at sign-in on a real computer, with `aura autostart on`. Done when all windows
   are tiles after signing in without anybody doing anything, and no console shows up.
5. Trying sleep, a locked screen, and monitors that are plugged in and out on a real computer. So
   far only tests have shown it. Done when every window is on its workspace again after each of
   them.
6. Daily use. Done after a week without a restart, a lost window or a key that stops working.

To be decided:

- Windows of an administrator, which are left alone. Either those programs run without these
  rights, or aura-win gets them, which [VISION.md](VISION.md) rules out so far.

At any time:

- Smaller files: `shell/mod.rs`, `physics/body.rs` and `layout.rs` have more than 800 lines
  without their tests. Done when none has, in commits that change no behavior.

## Later

- The feel of aura: windows that can be carried, tilt and be thrown, drawn from pictures of them
  on a layer above the desktop.
- Tentative: a launcher, and running without Explorer.

Priorities may change as requirements and evidence change. Move completed
work to [STATUS.md](STATUS.md) rather than keeping a second status ledger here.
