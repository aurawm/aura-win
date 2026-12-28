# Vision

## Purpose

To have aura on Windows: tiles, workspaces, and windows that feel like things one can pick up.

## Problem

Window managers for Windows depend on hooks and events that Windows drops, delays or removes
without saying so. After some hours windows are lost, stuck or in the wrong place, and one
program that hangs can hold up everything.

## Goals

- It can run all day, through sleep, locked screens, changing monitors and programs that hang.
- No window is ever lost, not even if aura-win crashes.
- It feels like aura.

## Non-goals

- Replacing `dwm.exe`. Windows does not allow that, and everything on the screen needs it.
- Changing Windows or other programs: no injected code, no patched system files, no
  administrator rights.

## Principles

- What Windows shows now is the truth. Events only say when to look.
- Never wait for another program.
- Whatever aura-win does to a window can be undone without aura-win.
- An option that does nothing is a mistake.

## Success Criteria

- A week of daily use without a restart, a lost window or a key that stops working.
- An answer to a key within 100 ms, whatever other programs do.
