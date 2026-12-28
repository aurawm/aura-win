# ADR-0001: Look at windows instead of trusting events

- Status: Accepted
- Date: 2026-12-28

## Context

aura-win has to run all day. Measured on Windows 11 build 26200:

- A listener that falls behind silently loses events beyond 10,000.
- `SetWindowPos`, `ShowWindow` and `DeferWindowPos` waited about 1.9 s for a window that hangs.
  With `SWP_ASYNCWINDOWPOS` or `ShowWindowAsync` it was below 0.1 ms.
- `SetForegroundWindow` took 110 ms for such a window, and has no asynchronous form.
- Windows denies cloaking the windows of other programs.
- On the machine this was written on, 23 of 25 tried combinations with the Windows key were
  taken, and none with alt alone.

## Decision

- An event only triggers a look at everything, and there is one every second in any case.
- Windows are only changed with asynchronous calls, and later looks check the result.
- Windows of other workspaces are moved off the screen, not hidden.
- Each window carries a note about where it was, as a window property.
- Keys use `RegisterHotKey`, with a hook only for what that refuses. The modifier is alt.

## Consequences

- A lost event costs up to a second and nothing else.
- After a crash no file is needed to bring windows back.
- Windows of other workspaces still show in alt+tab and the taskbar.
- Tiles do not move as smoothly as in aura. That needs pictures of windows on a layer above
  them, see the roadmap.

## Alternatives

- Tracking state from events, as most others do: every lost event is a lasting mistake.
- Hiding windows with `SW_HIDE`: after a crash they are gone for their user.
- A keyboard hook for everything: Windows removes one that is slow, without saying so.
- Building on GlazeWM, LeopardWM or komorebi: their licences do not fit the MIT licence here.
