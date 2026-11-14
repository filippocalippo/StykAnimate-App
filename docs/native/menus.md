# The application menus (chunk M1)

> Written during the paused native desktop port. Where this page names the views of its discarded iced interface
> (`styk-ui`, `styk-app`, `styk-devtools`, `styk_design::widgets`) or the Windows window around them, those are on the
> `native-next` branch; what it says of the core, the services and the host describes the code here.

The mark's StykAnimate menu and the six application menus it holds (File, Edit, View, Joint, Animation, Help), in today's
rows: `src/application-menu.mjs` (`applicationMenuItems`, and `markMenuItems` for the mark: Search commands…, the six menus as
submenus, the open projects where two or more are open, Settings…), `showMenu`, `openProjectsMenu`, `panelsMenu` and
`menuItems` in `src/app.mjs` (`SH-057` to `SH-064`). The classic menubar never shows (`SH-065`), so the menus are reached
only through the mark, as today.

Help differs from today's on purpose: the native app has no tutorials and collects nothing, so it has no Tutorials and no
Privacy row, and it shows the website row everywhere (today shows it beside Privacy, on a desktop with statistics). The
menus' tests (`engine/crates/styk-core/tests/menus.rs`) compare every other row with today's, run in Node.

## Owners

| Concern | Owner |
| --- | --- |
| What each menu holds, in which order, with which command, glyph and label key; the state a row depends on (`Facts`) | `styk_core::menus` (`application`, `mark`, `Facts`) |
| Reading `Facts` from the project in front, the settings, the dock and the open projects | `Core::menu_facts` (`menus.rs`; only reads that never evaluate) |
| Opening the mark's menu and closing it on a second press | `Core::run(CommandId::Menu)` (`Owner::Menu`), through `overlay::host::Host::open` |
| Which row is focused, hovered, open; keys, typeahead (700 ms), hover intent (150/250 ms), placement | `styk_core::overlay` (K-overlay, unchanged) |
| A row's shortcut hint (the first binding of the registry, in the scopes of the workspace) | `overlay::menu::Item::shortcuts`, from `CommandId::info()` |
| A row's activation | `Host` reports a `CommandId` (or, for an open project, a `DocumentId`); `Core::overlay_event` dispatches `Command::Run` or `Command::Activate` |
| Drawing | `styk_design::widgets::menu` through `styk_ui::overlays::layer` (K-widgets-b); the band's mark shows pressed while `Host::menu_of(ids::MARK)` is open |

Nothing in `styk-ui` decides what a menu holds. The shell no longer keeps a mark menu: `shell::Event::Mark` is the registry's
`Menu` command (`Effect::Command(Run(Menu))`); only a project tab's menu is still the shell's placeholder (`SH-071`).

## The rows

- A row is `Item::new(CommandId, label)` with today's glyph; its label is the catalogue key today's menu uses
  (`applicationMenu.*`, `app.*`, `common.*`, `commands.*`), formatted by the window's `Presentation`. The registry's own label key
  is not used where today's menu words it differently ("Search commands…" does use it).
- Disabled as today (`noFigure`, `noJoint`, desktop capabilities); a disabled delete row stays red. Unported features are **not**
  disabled: choosing the row dispatches the command, which answers `Effect::NotAvailable(id)` until its feature lands.
- View toggles carry a check from `Facts::on` (Loop from the settings); a submenu row names no command and is never reported.
- The open projects (two or more) are a submenu of rows whose action is `RowAction::Document(id)`; choosing one brings that project
  to the front (`Command::Activate`). The row of the project in front is checked.
- View > Panels checks the panels the dock shows (`Dock::solution().visible`) and runs the panel toggle commands.

## Not built, and why

- At the minimal tier today's Animation menu also lists Audio and Edit together (folded from the timeline header); the dock
  has no such tier yet.
- The panels' own menus (dock, float, collapse) are the desktop's docking; a phone opens panels as sheets.
- Desktop capabilities (`Desktop::FULL`): New window, Open recent, feedback, updates and diagnostics are shown as the packaged
  desktop shows them; their services belong to their chunks, and the rows answer `NotAvailable` until then.

## Widget fixes this chunk made (they were visible differences)

`styk_design::widgets::menu` followed today's `menu.css` only for menus up to 240 px wide:

- A menu is as wide as its widest row (`width: max-content`, between 240 and 340 px): label and key on one line, never wrapped.
  The width is measured with the font system (`share`), since an iced row cannot take its natural width from Fill children.
- A check is the icon's grey (`text-2`), not the accent; only the radio dot is blue.
- A disabled danger row stays red (`[data-tone="danger"]` follows `[aria-disabled]`).

## Screens and checks

`app-menu` (the mark's menu) and `app-menu-file`, `-edit`, `-view`, `-joint`, `-animation`, `-help` (each open beside its row), in both
themes: a window with nothing selected on the packaged desktop. References: today's `applicationMenuItems`, `showMenu` text and `openMenu`
in Chromium (`engine/crates/styk-app/automation/menus-reference/screens.mjs` and `docs/native/screens/menus/`, on the `native-next` branch; `--scale 2` for the 200 %
comparison). What remains between the two at 100 % and 200 % is glyph rasterisation (Chromium's LCD text against the native
renderer's); the limits are in `screens/limits.toml`.

- `crates/styk-core/tests/menus.rs`: every row of the seven menus in three states (nothing selected, a figure and a joint
  selected, the browser) against today's modules run in Node (`tests/support/menus-reference.mjs`: the module `applicationMenuItems`
  and the text of `showMenu` itself), the real core's Undo and Redo through a row, the selection and open projects.
- `crates/styk-app` (`top_band.rs`): the mounted band and overlay layer driven by clicks and keys through the production
  update; `automation/menu-interaction.script` (`menu hover|press <row>`, `expect menus <n>`, `expect history <n>`).

## One menu system (Rune, 2026-11-10)

Every menu of the application is drawn once, by the shell (`engine/trials/rune/src/shell/menus.rs` in the paused Rune trial, on the `native-next` branch), from the core's overlay
host: the mark's menu, Home's, and every part's own (a timeline card's or layer's, a dock panel's, the developer tools',
Properties' selects and More menu, the Library's Show filter and card menus, a project tab's, Settings' language list). No part
opens Windows' native pop-up menus.

- A part builds a `shell::popup::PopupMenu` (the builder Rune's native menus had: items with ids, checks, a shortcut hint, an icon,
  a red danger row, separators, submenus) and calls `tx.open_menu(menu, anchor, on_pick)` from a handler; `on_pick` runs with the
  chosen id, or `None` when the menu closes without a choice.
- The core opens it as a pick menu (`overlay::host::Event::OpenPick`, `Purpose::Pick`): its rows are choices numbered across the
  menu and its submenus, a choice comes back as `Effect::OverlayChoice` (`Host::take_choices`), and the keys, hover delay,
  placement and focus return are the overlay host's, as for every menu. A new pick menu replaces whatever menu was open.
- An anchor is an element's key (the menu opens under it as the compositor last drew it) or a point in window points (a right
  click). A pointer-opened menu lights only the row under the pointer; the keys light the current row.
- Tooltips are Rune's drawn ones with today's look and timing (`shell::tooltip_look`): the ink pill, 12 px medium words, 0.5 s,
  then 0.3 s for the next.

## Today's rows, live checks, and the menus a long press shows (2026-11-14)

- **Help** is today's (12 November): Keyboard shortcuts, Tutorials, Performance; Feedback with the support service; the updates
  group with updates; Privacy and the website only with the packaged app's statistics (`Desktop::statistics`). A phone has
  none of those services, so its Help is the first three. Tutorials and Privacy are registry commands (`tutorials`,
  `tutorial-leave`, `privacy`) whose owners are product decisions for Android: they answer as not available, and All tools
  lists them as not on this device yet (`palette::absent_on_phone`). `tests/menus.rs` compares Help with today's again.
- **The View checks are live** (`Core::menu_facts`): Joints, Motion paths and Grid read the stage's settings, Onion skin
  the timeline's switch, Loop the playback setting.
- **The selection's menu** (`menus::object`, today's `objectMenuItems` in Animate: Edit, Arrange, Movieclip, Add to library,
  Edit in Build, Delete) and **a project tab's menu** (`menus::tab`, today's `projectMenuItems`) are built for a long press on
  a phone and reach Kotlin through the binding's `tools` part (`ShowMenu`, `facts.tools.menu`). Build's own menu is Build's.
