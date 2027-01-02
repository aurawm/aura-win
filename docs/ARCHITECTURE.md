# Architecture

## Overview

```text
 keyboard ──┐
 mouse ─────┤
 listener ──┼─ messages ─▶ run (one thread) ─▶ manager ─▶ shell, layout, physics
 pipe ──────┘                                    │
                                                 ▼ trait Os
                                    win32::desktop ─▶ hands, bars, glider, overview (threads)
 feed: a thread that listens to the command for the bar, and rings like the listener
 tray: a thread with the icon on the taskbar and its menu, which sends messages like the keyboard
 background: a thread with the window behind all others, as long as Explorer has none there
 watchdog: a second process that waits for the first one to end, and starts it again after a crash
```

## Components and Ownership

| Part | Responsibility |
| --- | --- |
| `geom`, `layout`, `physics`, `shell` | Aura's core: where windows belong. Knows nothing of Windows. |
| `config`, `rules`, `keys` | What the user can choose. |
| `glide` | The way that a window or a view takes to its place. |
| `curve` | How a number changes over time, as the compositor of Windows wants to hear it. |
| `guide` | What the page about the keys says, and where on it. |
| `manager` | Compares what there is with what should be, and closes the gap. |
| `manager::dress` | What tells the window with the focus from others: borders and opacity. |
| `manager::os` | The trait `Os`: all that the manager can see and do. |
| `win32` | The only place with system calls. |
| `main` | The command line. |

`physics` does exactly the same as in aura, only divided into more files, and `geom` has two more
functions. `layout` and `shell` also know windows that cannot be as small as their tile. `shell`
differs in how it gets its settings as well, and in `float_at` for windows that move by themselves.

## Boundaries

- Only `win32` contains `unsafe` code. Nothing else depends on it, apart from `main`.
- Tests replace `Os` with a desktop that loses events, hangs, refuses and changes monitors.
- Other programs talk to aura-win through a named pipe that only the same user and
  administrators can open. Every session and desktop has its own, and the pipe is also what
  keeps a second aura-win from starting.

## Important Flows

**A look.** `Manager::reconcile` reads every window and monitor, updates the shell, and asks
for the changes that are missing. It runs after an event, after a key, when a request is due
for another try, and at least once a second. While a window is in the hand, `Manager::follow` does
less of that more often. It takes at most a tenth of the time, however many
events there are, unless a single look takes longer than 0.1 s.

**Its turn.** aura-win runs with high priority, so Windows interrupts other programs for it.
Otherwise it would wait in line with all of them, also in the middle of a look. That is fine because
it only works for a moment at a time, and so everything that takes long has to stay out of it.
Programs that it runs start with normal priority. If a look takes long all the same, the log says
how much of that was work.

**Its threads.** Everything with a window, a hook or keys of its own needs a thread that waits for
messages. `win32::queue` has what they share: such a thread only counts as started once it can hear
of messages and has what it needs, or says why it does not get that, and ending it is a message as
well. `win32::panel` has what the windows on them share.

**A request.** All changes to windows are asynchronous, so nothing waits for a program that
hangs. The next looks check whether a change has come true and ask again, less and less often.
A window that keeps moving itself is left in peace for some seconds. Only giving the focus and
taking off title bars have no such call, so those happen on other threads.

**Gliding.** Only pictures glide. The manager asks for that with `Os::glide`, and `win32::glider`
puts a curtain (`win32::curtain`) in front of that part of the screen: a window with live pictures
of everything behind it. Once it is there, the windows themselves go to their place at once, so a
program draws its window once at its new size, however slow it is. In the end the curtain shows what
is behind it, and goes away all at once. If it faded, the live picture of a window of glass would
blur that window itself behind it, and one would see its colours twice. Clicks go through it. A
picture ends where its window really is, since some do not want the size that they were asked for.
All edges of all windows move alike, so tiles stay next to each other, and a bar with tabs goes
along with its window. `win32::trips` only thinks about all of that, and does not need Windows for
its tests.

A curtain lies behind everything that is always on top, such as menus and the taskbar, but in front
of every window that is on its way. Windows does not let it go behind a window of a program with
more rights, and does nothing at all then, so it takes the next place in front of that one
(`canvas::put_behind`). The thread hears of the first window before the others have set out, so it
looks again until it knows all of them, and only then anything moves (`Shared::get_ready`).
The curtain also stays behind the window that somebody carries: `Os::hold` says which
one that is, and one sees that window itself, because a picture would always be a bit late. It shows
all that is behind it. Nobody puts a window on top meanwhile: `Os::is_on_its_way` tells the manager
when that is over. Pictures do not know how opaque their window is, and what is blurred behind a
window is sharp there. Windows only glide on the screen where they are already, and not while
somebody holds an edge or that window, or while monitors change. Nor does one that has just opened
or come back: Windows shows that in front of everything, so one would see it twice. If anything
about this does not work, they jump. A window that has not heard of its place after 1 s hears of it
anyway, and one that never rests does not keep the curtain for longer than that. The thread of the
glider cannot promise that, because the compositor may keep it waiting for a minute while a lot of
windows open. So the manager sees to it whenever it asks whether a window has heard. Whether one can
see a picture yet is something that only `DwmFlush` says, and it takes seconds now and then. So it
has a thread of its own (`win32::clock`), and the glider goes on after 100 ms without an answer.

One can see through a curtain where it has no picture, and the windows themselves are at their new
place already. Usually the picture of the desktop is behind all others. If there is no such window,
a plain colour takes its place (`win32::swatch`). Windows does not say which one the
screen has then, so aura-win looks at a pixel that no window covers.

**What is on top.** Windows that float are always on top, so Windows itself keeps tiles behind them,
whatever somebody clicks. `manager::top` asks for that with `Os::set_on_top`, and takes it away from
tiles. It also takes it away from windows that float while the overview is open, behind a fullscreen
window, and on a screen that is filled by a window that aura-win leaves alone, such as a game. Only
among those that float or fill the screen it has to put windows in order (`Os::put_below`). A second
note on each window says whether it was always on top before, and it is so again when it goes home.
An overview that closes is still to be seen for a moment, and its pictures are on their way to their
places. A window on top would be there twice then, so `Os::is_overview_there` has it wait until the
overview is gone.

**Title bars.** `manager::title_bar` has windows lose the title bar that Windows draws
(`Os::set_title_bar`), and only then sends them to their place, because that depends on their edges.
The edges have to go as well: with them alone, Windows leaves a strip where the title bar was. What
is left has no frame at all, so `win32::title_bar` has the compositor draw the usual border and
shadow. Many programs draw their own title bar and still say that they have one of Windows. One can
only tell by where the inside of their window begins. Windows asks a program before it changes the
style of a window, and waits for it. So each change has a thread of its own, which rings the bell
when it is done. A third note on the window says what was taken off. `Look` goes by that, so the
window is still a usual one to the rules. If its program has made another kind of window of it, for
example to fill the screen, or has given it a title bar again, the note does not count. A window that
fills the screen without that is only known by its place.

**The compositor.** aura-win does not move these pictures step by step. It says once which curve
each of them follows (`curve`, `win32::compositor`), and the compositor of Windows plays that in
every picture of the screen, also while aura-win or a program is busy. Whoever moves pictures step
by step and waits with `DwmFlush` only gets every other picture of the screen, which is what
aura-win did at first. The overview still moves its own step by step, but waits for the clock of the
compositor (`win32::clock`). `DwmpCreateSharedThumbnailVisual`, which gives the compositor a live
picture of a window, is not documented, but Windows has it since version 10, and other programs use
it as well. Two things to know about it: a picture is only sharp if it was made as large as its
window, so there is a new one when a window gets another size. And a new one may be empty in the
first picture of the screen. So nobody sees them before the second one.

**Sliding.** When a screen goes to another part of its workspace, or to another workspace,
`manager::slide` says where the view was and where it goes, and with `Os::slide` which windows come
along: those that leave, those that come, and those that the view passes by. Their pictures stay
where they are, and only the view moves (`win32::views`). So they keep together, whoever turns back
on the way does so without a jump, and a window that somebody takes along glides from its old place
to the new one. From one workspace it is one step to any other, to the right if that has a higher
number. So they cannot all lie side by side. If something still slides where the next one has to go,
that is over at once (`Os::end_slide`), and one only sees the last step. The windows themselves go
to their place or below the screens at once, as when they glide. Pictures end at the edge of the
usable part of the screen, so they do not cover bars or another monitor. Bars with tabs wait next to
their windows, wherever those are, so they are there when these come.

A window that floats may hang over the edge of the screen. Its program has not drawn what is out
there, so that is black, and it would lie over what is in the next part of the workspace. So
pictures also end where the screen does while it shows the part that their window is in
(`Shell::screen_of_cell`). That moves along with the view, and it is the same in the overview. One
that goes from one part to another itself is whole on the way, as is one in the hand.

**Turning into each other.** From one workspace to another the view does not move, unless the user
wants that (`Slide::dissolves`). What leaves and what comes are both where they belong, and
`win32::dissolve` says how much there is to be seen of each picture. Everything else is as when they
slide. If something still slides, that is over at once, because it would have to do both.

**Borders and opacity.** `manager::dress` tells `Os` only what is new about a window. Windows can only
change both at once, so `win32::tint` has a thread that says the next step for every picture of the
screen, and sleeps while nothing changes. Nobody can see through a window without the style
`WS_EX_LAYERED`. Windows asks the program before it changes a style, so `win32::opacity` does that on a
thread for each window, leaves a note on it as with title bars, and takes the style away again in the
end. A window whose program has that style already is left alone. When windows open, aura-win does not
fade them in: Windows does so itself, and a style that comes and goes would have them flicker.

**Stills.** Explorer and many others that draw with the processor begin with an empty window when
its size changes, and then draw piece by piece. A live picture shows all of that. So a window that
gets another size first gets a still (`win32::still`) in front of its live picture. That is a live
picture as well, on a window of its own that is cloaked, and Windows freezes that one without
copying anything. The program only hears of its new size after that. The still fades at the end of
the way, but not before the program has had 0.1 s to draw. Making one takes some milliseconds, so
there is one for each window for as long as that is open. A bar with tabs has one as well, because
Windows shows a live picture with its old size for a moment. Both pictures of a window that one can
see through would hide more than one of them, so while the still fades, both get lighter such that
they hide as much as before (`win32::fade`). `SetWindowCompositionAttribute`, which freezes a
window, is not documented. If it is missing or says no, windows glide without stills.

**The overview.** The shell knows where everything is seen in it, and `manager::overview` says that
with `Os::show_overview` whenever something is new, and hears what somebody does there. `win32` has
a window for it on a thread of its own, which covers all screens behind the taskbar. It has the
focus, so keys and clicks come to it like to any other window, without a hook. All one sees there
are live pictures that the graphics card draws, even plain colours: those are pictures of cloaked
windows. The nine parts of a workspace have a cloaked window of their own (`Canvas::hidden`), so
there is one picture of all of them, which only appears. The windows glide one by one.
`win32::scenery` only thinks about all of that, and does not need Windows for its tests.

Behind the overview the windows stay where they are. If somebody drags one to another part, tiles
get another size, and the pictures should show that. But Windows has no program draw what is on no
screen. So those tiles wait on the screen, behind the overview, until it closes. While a picture is
in the hand no window moves at all. Whoever takes a real window into the hand, or gives the focus to
another one, leaves the overview. Keys that do something with a window mean the one with the frame,
also if it is the mouse that points at that one (`Manager::pick_marked`).

Two things that Windows does not say: a picture that it has to enlarge a lot vanishes far from the
corner of its window, so a colour is as large as what it is for. And what is on a cloaked window and
off the screen stays cut off for a moment when the picture of that window gets smaller. So the parts
of a workspace do not change their size.

**Patience.** The manager asks a window again that does not go where it belongs. A window that
glides only hears of its place once the curtain and the still are there, and that takes much longer
while a game keeps the graphics card busy. So its time only starts once `Os::has_heard` says so.

**The hand.** Windows itself moves a window that somebody drags. Meanwhile aura-win looks about 60
times a second, but only at the windows that it knows, and leaves that one alone. `manager::hand`
tells the shell where it is, so the others are always where they would stay if it was let go. What
counts is where the window is and not the cursor, which may have gone on. A slow program is only
asked again once it has done something about the last request. Windows says that nobody holds a
window any more shortly before it puts it back or snaps it to an edge, so aura-win waits 15 ms.

**A key and a button.** With the modifier held, a button takes hold of a window anywhere on it, and
no program may hear of that click. Only a hook can see to that, but it holds up every movement of
the mouse until it is done with it. So `win32::buttons` only has one while the key is held, on a
thread that does nothing else. To know when that is, it gets a copy of what the keyboard sends and
looks for that key alone. The hook is new each time, and once a second meanwhile, because Windows
quietly removes those that take too long. It keeps a click if the window has the note of aura-win,
which takes no answer from anybody else. `manager::grasp` then has the window follow the cursor, at
most about 140 times a second, and the shell does the rest as with any window in the hand. If the
screen is locked meanwhile, or Windows asks whether a program may change something, nobody hears
that the button comes up. So once a second aura-win asks whether it would hear of that, and lets go
by itself if not.

Windows asks the window below the pointer what that looks like, and here that belongs to a program
that knows of nothing. So meanwhile `win32::arrows` has an empty window in front of all others, on
all screens, which answers with the arrows that `manager::grasp` has chosen. It also gets every
click, so the manager takes it away before anything else, even while monitors come and go. When
Windows itself moves a window, it sees to the pointer as well, and aura-win does nothing.

**A key and the wheel.** The same hook keeps the wheel from programs while the modifier is held, with
or without shift. Each whole notch does what the keys for the nine screens do (`Action::Look`), so it
goes on from the screen that the user is working on, wherever the cursor is.

**Pointing.** `win32::mouse` asks Windows for a copy of what the mouse sends (raw input). That takes
no hook that could hold up the cursor. As with events, a message only says that somebody should
look, at most about 60 times a second. `manager::pointing` gives the focus to the window under the
cursor if that has moved since. It does nothing while a button is held or a menu is open, while a
window that aura-win leaves alone has the focus, such as the start menu, and for a window that is
still on its way to another place. When aura-win itself moves the cursor, that does not count.

**Room for windows.** Programs do not say how small their windows can get, and asking them would
mean to wait. So `manager::sizes` learns it from windows that stay larger than they were asked to
be. That only counts if the window has gone to another corner because of the last request. Otherwise
a slow program may still be busy with an earlier one. When it is not clear, one request is a test
that tells such a window from a terminal, which only comes in whole characters, and from a program
that is slow. The layout then moves the boundaries around the window, but leaves the others 240 by
160 px if they had that. If there is not enough room, the window that is furthest from fitting
floats until there is. A user who makes it a tile again gets one that covers its neighbours. Whoever
resizes a tile starts from where the boundaries are, not from where they would be without such
windows, and gets no further than there is room.

**Sign-in.** `win32::autostart` puts `aura start` into the list `Run` of the user in the
registry. What the settings of Windows have turned off there stays off. aura-win is a program for
the console, and would get one with a window at sign-in. Its manifest, which `build.rs` puts in,
says that it wants none unless it is started from one.

**Workspaces.** Windows of other workspaces are moved below all screens and are not hidden, so
the taskbar still knows them.

**Upheaval.** When a monitor goes, Windows moves windows, makes them smaller or minimises them, and
passes on the focus. Some of that comes seconds later, or while nobody can look because the screen
is locked. `manager::upheaval` says how long this may go on: until 3 s after the monitors last
changed, and 1 s after somebody is back. Whatever happens to a window until then was not up to its
user. So one that gets minimised keeps its place and is asked to come back for 5 s, a floating one
goes back to where it was, and the focus does not lead to another workspace. Whoever minimises a
window with the mouse in that time gets it back. With a key it is clear who wants that.

`win32::away` finds out whether somebody was away by looking, like everything else: Windows says
whether the session is locked, and of two clocks only one goes on while the computer sleeps. A
monitor that was gone between two looks has another handle.

**Minimising.** A minimised window is not part of the layout. `manager::minimise` only remembers in
which order they went, and asks Windows to bring back the last one. Once a look finds that window,
it is opened like a new one, and gets the focus if it has not taken longer than 1.5 s. Whether it
floats and where comes from the note that `manager::memory` has made when it went, because nothing
about the window says what its user has made of it. Windows on another virtual desktop have such a
note as well.

Without a taskbar Windows leaves the title of a minimised window at the bottom of the screen, in
front of the wallpaper. aura-win could say that it is the taskbar, but then Explorer could not. So
`win32::stubs` moves these titles to where Windows has them otherwise, and has Windows put them back
into their rows when aura-win ends, because nothing else might bring those windows back.

**Maximising.** Windows does not say that somebody maximises a window, only that something has moved,
and it says so for every move of the cursor as well. `win32::listener` sorts that out by itself, and
only rings for windows that are large or were so a moment ago. So the bar is covered for some
milliseconds, and not until the next regular look. Aura-win never maximises anything, so
`manager::hand` takes it for the will of somebody, wherever the window was about to go. A usual
window that does not do as it is told is left alone for good, but not a maximised one
(`Errand::forgive`): others move that as well.

**Coming back.** Before aura-win first moves a window it attaches a note to it that says where
it was. When aura-win ends for any reason, whoever is left reads the notes: aura-win itself, the
watchdog, or `aura rescue`. A window is only home once it has its title bar again. Somebody has to
wait for its program to put that back, so the window is asked to go home before that as well.

**A crash.** aura-win does not go on without one of its threads, because somebody would only notice
that keys or windows do nothing any more. So a mistake in any of them ends the whole process, after
a line in the log. The watchdog knows from the exit code whether it was a crash. If aura-win was in
the background, the watchdog starts it again, and it finds its windows by their notes. If that one
crashes as well within a minute, the watchdog brings all windows back and says so. All of it is in
`win32::crash`. Closing one of the windows of aura-win, as `taskkill` does without `/f`, ends it in
good order.

**Signing out.** Windows only tells the windows of aura-win that its user signs out or shuts the
computer down, and ends it once one of them has answered. So `panel::answer` waits until all windows
are back. aura-win asks to be the first one to hear of it, because many programs write down where
their windows are when they end.

**Another compositor.** If `dwm.exe` crashes, Windows starts a new one, and all that the old one was
to show for aura-win is gone. `win32::compositor` notices that before the next change, and `glider`
makes a new curtain.

**Keys.** Windows tells aura-win about registered combinations. Only those that it refuses to
register need a keyboard hook, which is put in place again every 30 seconds. While a window has the
focus that is to get all keys, aura-win gives back all of them but the one for `take-keys`.
`manager::keys` knows these windows, and `run` compares that with the focus after every look.

**The page about the keys.** `guide` makes it from the configuration and says where on it everything
goes, without knowing Windows. `win32::guide` draws it, on a thread of its own. The page never has
the focus, so that does not have to go back anywhere. It closes with any key and any click, because
while it is open, and only then, that thread asks Windows every 15 ms what is held down. Escape is
registered meanwhile, so that the window with the focus does not hear it.

**Bars.** After every look `manager::bars` says which bars there are to be: one at the edge of each
screen, and one above every slot with several windows, which comes from `manager::tabs`. Slots that
nobody sees have one as well, below the screens with their window. Each says where it is and what is
in it. `win32::bars` shows them, on a thread of its own, and only does something about what has
changed. `win32::status` and `win32::tabs` draw them, and know what a click is for. That arrives as
a message, like a key does. No bar ever has the focus.

The bar of a screen lies behind all windows, so whatever fills the screen covers it. The
room for it comes from what Windows says is usable, before the shell hears of that. It is not
registered with Windows, which could leave a gap after a crash. So Windows makes a window that
somebody maximises too large, and the manager has it end at the bar (`Os::place_maximised`).
Browsers would put it back if Windows asked them first, so it does not. Windows remembers where such
a window was moved, and has it begin there the next time, larger by as much. So the manager only
trusts the width of its edges, and `win32::home` has Windows forget the place when aura-win ends.

A bar with tabs comes right behind the window that it belongs to, so whatever covers that covers the
bar as well. Windows puts a window on top when somebody clicks it, but not its bar, so that thread
also compares the order each time. Pointing at such a bar counts as pointing at its window.

`config::bar` says what is in the bar of a screen and what it looks like, and the manager only hands
that on. `win32::status` finds a place for everything, and does so again for a click, so both always
agree. `win32::lettering` writes texts with colours, icons and columns. If the clock has seconds,
the thread of the bars has a timer of its own, and the main thread does nothing for that.

GDI knows nothing of transparency. So `win32::sheet` has a bar that one can see through drawn twice,
on black and on white: what differs is how much comes through. The compositor would also blur what
is behind such a bar, but the live pictures of a gliding window would not, so nobody asks for that.

Whoever asks a window for its icon waits for its program. So `win32::icons` has a thread for that,
and a place stays empty until there is something to show in it. Programs change their icon and
nobody hears of it, so that thread asks again every 2 s. `win32::emblem` knows where icons come
from. If neither the window nor its class has one, the shell has a picture of the program, also
without Explorer. That takes some milliseconds and always stays the same, so it only happens once.

**The command for the bar.** `win32::feed` runs it and keeps the last line that it has written. A
new one only sends a message, and `run` reads the line then. The bars show it without a look at all
windows, so one can also see the music move. The main thread never waits for the command, and one
that writes all the time is read at most 20 times a second. The
command belongs to a job of Windows with all that it starts. It begins suspended and is in there
before it does anything, and Windows ends the job once aura-win is gone, however that happens.

Tabs divide the line into parts. `win32::status` knows which one a click is for. The command gets a
line about it, from a thread that does nothing else, because the command may not listen. aura-win
itself does nothing with the text, so a title from the web that ends up in there cannot run
anything.

**Without Explorer.** The window behind all others belongs to Explorer. Without it nobody draws the
wallpaper, and there is nothing that could have the focus on an empty workspace. So
`win32::background` has a window there, on a thread of its own, as long as Windows knows of no shell.
Every look compares that. `is_desktop` counts it as the desktop, so the manager and the pictures of
gliding windows need to know nothing else. aura-win does not tell Windows that this window is the
shell, because Explorer would not take its place again then. The price is that Windows does not keep
it behind all others: it never lets itself be put in front, and goes to the back again when a look
finds something behind it. `win32::wallpaper` reads which picture the user has chosen and how it
gets to the size of a screen, and `win32::image` draws it with GDI+. The picture may be on another
computer that does not answer, so another thread does that, and the window can always make way.
`PaintDesktop` and `IDesktopWallpaper` know the wallpaper as well, but neither works without
Explorer.

Explorer also says how much of each screen its taskbar and other bars take, and nobody takes that
back when it ends. So `win32::leftover` has Windows count all of every screen as usable again. That
concerns all programs, not only aura-win. It waits for 5 s, because an Explorer that has crashed is
back by then and says it again, and it does so only once, because another bar may want some room
later. All desktops share this, so aura-win only does it on the one that has the input. Otherwise
the tests would take the room of the taskbar from whoever runs them.

**The icon.** Whoever says something about an icon waits for the taskbar, and a menu keeps its
thread until it is closed. So `win32::tray` has a thread of its own. Explorer forgets all icons when
it ends, and tells all windows when there is a taskbar again. If the taskbar is only busy, the
thread asks it again after 5 s. A menu needs the focus, or it would stay open after a click
somewhere else. Afterwards an invisible window would have it, so `Manager::take_focus_back` gives it
back, unless the choice has opened something that wants it. A program that crashes leaves its icon
behind, so the watchdog takes that away.

**Dark screens.** Any input switches the screens on again, also when a program makes it up. So
`screens-off` waits until nobody holds a key any more. And before it gives the focus to a window,
aura-win makes up a movement of the mouse by nothing, because Windows only listens to the program
that had the last input. It does without that while the screens are off. `win32::screens` has
Windows say whether they are, whoever has switched them off.

## Constraints

- Windows of an administrator cannot be moved by a program without those rights.
- Windows gives neither the focus nor keys to a desktop that is not on the screen, so tests
  cannot cover those there.

Keep this document aligned with the implemented system. Record consequential
changes in `adr/` rather than turning this page into a decision history.
