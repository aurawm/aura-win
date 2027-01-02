# Project Status

Last reviewed: 2026-12-31

## Current State

The first step, reliable tiling, is implemented, and 0.1.0-alpha.1 is the first release. It is in use
on a real desktop, so far for up to twelve hours at a time. For eight of those the screens were off.

## Verified

With real windows of a test program, on desktops that nobody sees (`cargo test --test live`):

- Tiles, workspaces, dialogs, and windows that are hidden, minimised, maximised or without a
  title bar.
- Title bars: what a program draws fills all of its tile, without a strip at any side. After
  `aura stop` and after a crash every window is exactly as before, with its style, its place, the
  size of its inside and its corners, also one that was minimised or hangs meanwhile. Programs that
  draw their own title bar, fill the screen or make a new frame get along with it. A window that
  hangs for 2.5 s keeps its title bar until then, and no action took longer than 2 ms to be
  answered. A new window was in its place after 27 ms, instead of 11 ms with its title bar (the
  median of 30 windows). Two windows of Alacritty and one of a console, tried once by hand on such a
  desktop, had neither a title bar nor a strip, whatever happened to them, and got it back.
- Without Explorer all of a real screen was usable again, where 30 px at the top had stayed
  reserved (`cargo test --lib -- --ignored all_of_every_screen`). On a desktop that nobody sees,
  aura-win leaves that alone.
- The wallpaper without Explorer: it is as large as all screens and behind all windows and bars,
  also after a window has gone behind everything. It makes way as soon as there is another shell,
  comes back without it, and goes with aura-win, also after a crash. Pictures of gliding windows
  have it behind them. What one saw was the same as the picture in the settings, pixel by pixel
  (compared once, for a picture that is higher than the screen). Drawing it took 0.14 s. With a
  picture that took 5 s to read (tried once) it made way for another shell at once all the same.
- Windows that were minimised come back to where they are sent, and maximised ones maximised. With
  a key they come back one after the other, the last one first.
- Windows that cannot get small: they get more room from the others, or float until there is
  enough. A program that is busy for 3 s is not mistaken for one of them.
- Dragging and resizing in the loop in which Windows does that, but without a real mouse: the other
  tiles make room and follow an edge meanwhile, a tile lands in that room, an edge goes back to
  where there is no more room, and escape puts everything back. With 12 windows this took 1.1 % of
  one processor core.
- Windows that glide: photos of the curtain show them on their way, and their programs have heard of
  it once, also when one hangs for 150 ms. Nobody sees a program that takes 60 ms to draw what is
  new. They go on evenly while aura-win itself is stopped. They set off 5 to 18 ms after an action,
  and an answer to that took 1 to 2 ms. With four tiles the compositor made a picture every 16.7 ms
  and left out none in 32 changes, also when programs were slow to draw. A bar with tabs stays
  above its window. After 20 changes in a row everything was in place, and 600 windows that came
  and went left nothing behind. One never sees the windows themselves next to their pictures,
  although Explorer does not run on these desktops.
- Going to another part of a workspace: photos show both parts slide past in all four directions,
  always as far from each other, with nothing over the bars at the edges and never an empty picture.
  Tabs come along. A window that floats over the edge of the screen covers nothing in the next part,
  neither then nor in the overview. After going back and forth 40 times, as fast as possible and slower, everything
  was in place and as large as before. A program that hangs for 250 ms does not hold it up. The same
  goes for another workspace, which comes from the left or the right.
- Going to another workspace that is to fade: photos show one colour turn into the other in the same
  place. Going back and forth as fast as possible ends in the right place as well.
- Windows that get less opaque without the focus: Windows itself says that they get there bit by bit.
  They are as before after a reload, after aura-win has ended and after a crash, and a program that
  hangs does not hold up the others.
- A window that Windows has maximised begins where the bar at the top ends, also if its program
  insists on the place that Windows has chosen, as browsers do. It stays maximised. The same goes
  for the next times, and once aura-win has stopped it fills the whole screen again.
- The overview: photos show how all windows get small and large again, that nothing is cut off, and
  that they look right after somebody has dragged one of them to another part. A click goes to a
  window or to an empty part, keys choose one, and the bar at the top hears of the mouse as always.
  A program that hangs does not hold it up. It leaves nothing behind, and at rest it used at most
  0.016 s of processor time in 5 s. With 8 windows it began after 66 ms the first time and after 30
  to 45 ms from then on. On the way there was a new picture every 16.7 ms, apart from one of 320.
  A window that floats stays behind it until it is gone, and is on top again less than 0.2 s later.
- A window that hangs for 7 s: no action took longer than 100 ms to be answered.
- With four threads as urgent as those of games on the only processor core that aura-win may use,
  the longest answer took 7 ms. With normal priority it was 1.3 s.
- A flood of 5,000 windows: at most 250 ms for an answer, and all windows in place afterwards.
- After aura-win is killed, all windows go back. One that hangs meanwhile goes back later.
- After a crash in the background it starts again, and its windows are tiles again. If that one
  crashes right away as well, all windows go back and a message says so. Whoever ends the process
  does not get it back. If somebody closes its windows, it ends as with `aura stop`.
- When Windows says that the user signs out, all windows are back before aura-win answers. It does
  not hold on to the folder that somebody has started it in, and starts without a new log if it
  cannot have one. `aura rescue` leaves windows alone that a running aura-win has.
- Opening and closing 200 windows leaves no additional windows, handles or memory behind.
- With 30 windows and nothing to do, it used no measurable processor time in 10 s. Nor did a bar
  with tabs in 8 s.
- What `autostart on` has Windows run starts aura-win, and no console shows up.
- `start`, `stop`, `do`, `state`, reloading, and mistakes in the configuration.
- The bar of a screen takes room from the tiles and lies behind them, at the top and at the bottom.
  A click on a number goes to that workspace. It comes and goes with the configuration, and is gone
  after a crash.
- A click on the icon of a window in the bar goes to its workspace, and brings a minimised one back.
  A clock with seconds goes on by itself. One can see through a bar that is to be like that, but not
  through its boxes.
- With nine windows, their icons and the time without seconds in the bar, aura-win used 0.23 % of a
  processor core, as much as with the usual bar. With seconds it was 0.55 %, and about 6 % with 20
  lines a second from a command.
- What a command writes is in the bar at once. The command ends with all that it has started when
  the configuration changes, when aura-win ends and after a crash. With a new line from PowerShell
  every 2 s, aura-win used 0.03 s of processor time in 20 s.
- The command hears of left and right clicks and of the wheel on each part of its text. One that
  does not listen holds up nobody.
- The bar with tabs is right above its window and comes right behind it in the order of windows,
  also when that covers other tiles. A click on a tab shows its window. The bar is gone with its
  workspace, above a window that has the whole screen, once its window is alone, and after a crash,
  and leaves nothing behind.
- The page about the keys shows up in the middle of the screen, takes no room from the tiles, stays
  until it is asked to go or clicked, and leaves nothing behind.
- The icon, on a taskbar that is only one for the test: both buttons and the keyboard open its menu,
  "Overview" and "Quit" do what they say, it comes back with a new taskbar, and it goes away when
  aura-win ends, also if somebody ends it by force.

On a real desktop:

- A window without its title bar has the usual thin border, also in another colour, and looks as
  before once it has its title bar again. A script made the same calls there as aura-win does.
- With six windows on one screen, the focus was where aura-win said after every change, by command
  and by key. Going to an empty workspace took less than 10 ms.
- After 12 s without a change no window had moved, and it had used 0.5 % of one processor core.
- Apple Music (1082 by 421 px) and LM Studio (500 px wide), which cannot get small, did not cover
  a tile. Apple Music floated for lack of room, was a tile on an empty workspace, and floated
  again when it came back.
- After it had stopped, every window that it had managed was where it had been.
- Keys arrive both ways, registered and with the hook (F24).
- The taskbar shows the icon, and it is gone right after aura-win takes it away (`cargo test --lib
  -- --ignored the_real_taskbar`).
- The focus follows a real mouse, and the cursor goes along with a key.
- A click with alt takes hold of a window, and that window hears nothing of it. It hears of clicks
  without alt, also right after alt came up (`cargo test --lib -- --ignored only_a_click`, which
  moves the mouse of whoever runs it for a second).
- With Alacritty, Explorer and a browser, filmed at 60 pictures per second: about 40 actions such as
  changing the layout, tabs, floating, filling the screen, minimising, opening and closing, going to
  other screens and workspaces, and the overview. Every window was where aura-win said afterwards,
  and no curtain was left. That was also so with windows of programs with more rights on top.
- The same three, maximised with the button in their title bar: the bar stays in sight, also after
  going to another workspace and back and after giving the focus to another window. One that another
  program maximises without giving it the focus goes back to its tile. Once aura-win had stopped,
  all three filled the whole screen when they were maximised.
- A window that a script maximises and restores again and again (on a desktop that nobody sees): it
  ends at the bar after 2 to 21 ms each time. Before it took up to 0.9 s.
- Without Explorer nothing is left on the screen of minimised windows, and their titles are back at
  the bottom of it once aura-win has stopped.
- Windows that somebody takes with alt and a button, with a mouse that a script moved: they stay in
  front of everything that glides, the others make room, and they land there.
- `aura windows` recognises Alacritty, Apple Music, Discord, LM Studio, Thunderbird, Waterfox
  and WezTerm as tiles.

With a desktop that only exists in tests:

- Monitors that come and go, lost events, windows that refuse to move, to get smaller or to stay,
  windows that are dragged and resized, focus that is stolen or denied, and random mixtures of
  these.
- Every screen has one bar with its own workspaces, also while monitors come and go.
- Taking a window anywhere with a key and a button: it follows the cursor, the others make room, and
  it stays where it was let go. It may hang, disappear or fill the screen, and the screen may be
  locked meanwhile. A mouse that moves 1,000 times a second does not make it move more often than
  about 140 times.
- The pointer has the arrows for the way that a held window can go, and none once nobody holds it,
  also if it disappears, the screen is locked, or monitors change.
- A gliding window that turns, is slow, hangs, wants another size, or that somebody takes meanwhile.
- Going to another part of a workspace and turning back at once, past others, with a window that
  comes along, with tabs, and with one that fills the screen.
- The overview together with all of the above: windows that come and go, monitors that change, a
  focus that comes too late or not at all, and somebody who takes a real window into the hand.
- Tabs, also for a window that cannot get small, and a tile that becomes a tab by dragging it. Every
  slot with several windows has one bar, and no bar covers a tile.
- The focus follows the mouse, and the cursor follows the focus, also together with all of the
  above.
- Rules with `follow = true` take the user to a window that opens with the focus or gets it within
  1.5 s, and to no other.
- A monitor that is off for a moment or for long, a screen that is locked meanwhile, and a smaller
  one that Windows makes do with. Windows minimises or moves all windows then, some of them only
  seconds later. Afterwards every window is where it was, on the same workspace.

## Partial or Missing

- Title bars that programs draw themselves stay, and so do those of windows with a fixed size. A
  window that is maximised when somebody changes `title-bars` follows once it is restored.
- A program that fills the screen while aura-win ends, and only makes its old frame again afterwards,
  may come back without a title bar until it is opened again.
- A window that hangs for more than a minute after aura-win has ended goes back to its place, but
  without its title bar. `aura rescue` puts that back.
- Programs that keep the title bar of Windows but have its glass reach into their window may lose
  that glass, also after aura-win has ended, until they are opened again. A rule with
  `title-bar = true` leaves them alone.
- A program that restores a window and maximises it again within some milliseconds, six times in a
  row, may end up with one that reaches over the bottom of the screen for some seconds. aura-win
  never sees it restored, and takes it for a window that fights back.
- A bar of another program that has reserved room while Explorer did not run, before aura-win
  started, loses it. Windows then lie below that bar.
- Without Explorer the wallpaper is the same on all monitors, does not change by itself, and does not
  move. A window that goes behind everything is out of sight for up to a second.
- A floating window that somebody puts there covers the bar of the screen. The bar does not show
  which part of a workspace one sees, and has no place for what other programs have to say.
- A bar that one can see through does not blur what is behind it. The colours, the font and the
  opacity are the same on all screens.
- The bar has no icons of windows that aura-win leaves alone.
- Windows that aura-win leaves alone do not know of the bar, because it is not registered with
  Windows. They may open on top of it.
- A tab gets the new title of its window up to a second later, does not say that a window wants to
  be looked at, and cannot be dragged. Dragging the window itself takes it out of the slot.
- The overview only shows the workspaces that are on the screens. One cannot drag tabs there, and a
  window that somebody has minimised is not in it.
- Nothing glides from one monitor to another. Whoever goes to a third workspace before the second
  one has arrived may see the first one disappear at once, if there is no room for it to leave.
- A window that somebody takes while others glide is behind their pictures until those are there.
- A window that opens or comes back does not glide itself, only the others do. Windows shows its own
  animation then.
- Tools that give windows a glass of another colour while they have no focus, such as DWMBlurGlass:
  windows look a bit darker while a curtain covers them, since live pictures always show the glass
  of a window with the focus. Where such a window is mostly glass and gets another size, it also
  gets brighter for 0.1 s while its still fades. Tests cannot see that, since pictures of a window
  do not show its glass.
- Pictures have no shadows, so these are back all at once when a movement is over or the overview
  goes away.
- Windows of an administrator are left alone, and lie above or below the tiles.
- Programs cannot ask for all keys, so their user has to give them: with `take-keys` to one window,
  or with a rule to all windows of a program.
- As long as a window that aura-win leaves alone has the focus, pointing at another one does
  nothing. It takes a click or a key. Menus that a program draws itself may close when the mouse
  leaves them for another window.
- Windows with neither a title bar nor edges are left alone, and no rule can change that.
- Only the launchers and tools in `resources/config.toml` are known to be some. Windows does not say
  what a window is for, so any other launcher that looks like a usual window becomes a tile until
  somebody writes a rule. The names of the videos are only known in English.
- A program that drags its window by itself, without that loop of Windows, cannot move a tile: it
  goes back to its place.
- A window that somebody has minimised comes back to the workspace that they are on, unless a rule
  says otherwise. It floats if it did before, but is not fullscreen any more. `restore` does not
  know the windows that were minimised before aura-win has started.
- A window that somebody minimises with the mouse within 3 s after the monitors have changed, or
  1 s after unlocking the screen, comes back once.
- When all live tests run at once, one of them sometimes fails, because Windows holds up its windows
  for seconds. One after the other (`cargo test --test live -- --test-threads=1`) they pass.
- Windows on another virtual desktop of Windows lose their exact place in the layout.
- ctrl+alt is the same as AltGr, and super+l always locks the screen.

## Unverified

- Taking the title bars off real programs on a real desktop, where they also have the focus.
- Resizing next to a window that cannot get small, on a real desktop. A tile got narrower there
  when it was to get wider. That is fixed, but only tests have shown it.
- What pointing does to menus, launchers and dialogs of real programs. Windows says nothing about
  the mouse on a desktop that nobody sees, so tests cannot show it.
- Dragging or resizing a window at its title bar or edge with a real mouse, and what Windows does
  itself with one that is dropped at an edge of the screen.
- How windows glide on a screen with more than 60 pictures per second.
- What the colours of borders look like on their way on a real screen, and what programs that draw with
  the graphics card do with `opacity-unfocused`. Tests only know that of their own windows.
- The wallpaper on a real screen: that an empty workspace gets the focus, that a click on it goes to
  that screen, and what one sees while Explorer ends or starts. Tests have a window that says it is
  the shell instead of the real Explorer. Where Explorer cuts off a picture that does not fit is not
  known either; aura-win cuts off as much on both sides.
- That aura-win gives back the room of a taskbar on several monitors, and that Explorer reserves it
  again when it starts.
- How windows of glass glide on a real screen with `wallpaper = false` and without Explorer. aura-win
  finds the colour that is behind them there, but tests cannot show whether one sees a difference.
- The overview with several monitors, and with a real mouse. Tests send it clicks as Windows does.
- Real sleep, a real locked screen, and plugging in real monitors, also with different scales. What
  Windows does to windows then is only known from what others have written about it.
- The bar on a real screen: whether it stays in sight above the desktop with its icons, also after
  "show desktop" and when Explorer has restarted, and what it looks like in front of the wallpaper
  if one can see through it.
- The wheel above the bar with a real mouse. Windows only sends it there if "Scroll inactive windows
  when hovering over them" is on in its settings, which is how it comes.
- The wheel with `mod`, on a real desktop and with a touchpad. `cargo test --lib -- --ignored
  only_the_wheel` turns it there, and presses alt and shift for a second and a half. Nobody has run
  that yet. Nor is it known whether a flick on a touchpad goes too far.
- The menu of the icon with a real mouse: whether it closes after a click somewhere else, and
  whether the window that had the focus gets it back. Windows gives no focus to a desktop that
  nobody sees.
- Clicks on tabs with a real mouse, and whether the bar keeps up with a window that somebody drags.
- The arrows of the pointer while somebody really holds a window. `cargo test --lib
  the_pointer_shows_the_arrows -- --ignored` shows all of them on your own desktop, and Windows says
  that it does, but no hand has held a window meanwhile. Nor is it known whether a click that comes
  right after letting go can still end up in the window for the arrows.
- Rules with `follow = true` and real programs. Whether a program that somebody has started gets the
  focus is up to Windows, and it gives none to a desktop that nobody sees.
- `take-keys` with a real game or remote desktop. Tests only show that Windows gives the keys back.
- That any key closes the page about the keys, and that the window with the focus keeps it. Windows
  gives neither to a desktop that nobody sees.
- `lock` and `screens-off`. No test does either, because that would happen to whoever runs it. What
  is not known: whether all screens go off, and whether they stay off while windows come and go.
- Signing out and shutting down. A test sends aura-win what Windows sends then, and all windows are
  back before it answers. Whether Windows really begins with aura-win, nobody has seen.
- A button of the mouse that comes up while the screen is locked or Windows asks whether a program
  may change something. aura-win forgets that somebody has held it, but tests cannot show either.
- Signing in after `autostart on`. The list in the registry was only tested with a copy.
- Running for a whole day.
- What happens when `dwm.exe` crashes and Windows starts another one. A test only shows that
  aura-win can tell one from the other.
- Loading a real game. The log of a real desktop had 15 looks of 0.1 to 0.25 s within seven minutes
  then. The same happens in tests while other programs keep the processor busy, and high priority
  helps there. Whether that was the reason, the log says the next time.
- Windows 11 before 24H2, where a console shows up for a moment at sign-in.
- Windows 10.

This file describes present reality, not planned work. Keep plans in
[ROADMAP.md](ROADMAP.md), and avoid treating a passing test as evidence for
behavior the test does not exercise.
