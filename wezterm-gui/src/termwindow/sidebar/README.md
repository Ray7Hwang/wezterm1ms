# The sidebar: how it is put together

The sidebar on the right of the window is part of `wezterm-gui` itself, not
a plugin, a separate window or a program in a pane. It is drawn each frame
with the same box model elements as the fancy tab bar, so it shares its
fonts, colors and glyph atlas, and the terminal gives up its width to it.

For what it does and how to configure it, see
`docs/config/lua/config/file_sidebar.md` and
`docs/config/lua/keyassignment/ToggleFileSidebar.md`. This file is for
whoever changes the code.

## What kind of UI this is

It is custom-drawn: no native controls, everything is placed and drawn by
wezterm on the GPU. It is not drawn from scratch either. wezterm provides
the lower layers, and the sidebar adds what a widget toolkit would:

| Layer | From | |
|---|---|---|
| Drawing | wezterm | OpenGL quads with colors and textures; on Windows through ANGLE (`libEGL.dll`, `libGLESv2.dll`) to Direct3D |
| Text | wezterm | HarfBuzz shaping, FreeType rasterizing into the shared glyph atlas |
| Boxes | wezterm | `box_model.rs`, a small CSS-like layout: blocks, padding, borders, rounded corners, hover colors |
| Widgets | this module | Placement of the strip and panel, the tree, row highlight, the input box with its caret and IME, wrapping and scrolling of the chat, resizing, hit testing |

Updates are in the immediate mode style: there is no lasting widget tree;
when the state changes, the whole sidebar is built again and laid out,
with a hash of the state to skip that when nothing changed.

A toolkit such as egui, iced or Slint would bring the widgets, but it would
have to run inside wezterm's render loop and window; building on the box
model keeps one window, one renderer, and the tab bar's fonts and colors.

## Files

| File | What is in it |
|---|---|
| `mod.rs` | `Sidebar` state, geometry, the strip, the panel frame, show and hide, resizing, font size and scale, mouse dispatch, the cache |
| `files.rs` | The files view: the tree, row buttons, dragging files out, Git marks |
| `git.rs` | `git status` on another thread, nested repositories, the marks of folders |
| `ai.rs` | The AI view: conversation, wrapping, the input box, command cards, selecting text with the mouse, the AI program; `sidebar_fill()`, which puts a command on a pane's command line for the other views too |
| `store.rs` | `snippets.json` and `hosts.json` in `file_sidebar_data_dir`: one copy for the process, read again when a file changes (at most once a second), written through a temporary file with a `.bak` |
| `context.rs` | The pane the commands and hosts views work on: its tab and pane number, environment, directory or program, connected host; the bar that shows it |
| `field.rs` | `TextField`, a text box of one or more lines, the AI box too: editing keys (the macOS ones too), the selection, select all, copy, cut, what the input method composes, secrets as dots, drawing |
| `list.rs` | What the commands and hosts views share: header with buttons, the bar of the pane, the search box, groups that fold, rows of two lines with buttons under the mouse, the message line |
| `form.rs` | The form that adds and edits a command or a host, in the place of the rows; chips and text buttons |
| `snippets.rs` | The commands view |
| `hosts.rs` | The hosts view: ssh in a new tab, a split or the pane itself, typing the password when ssh asks, which panes are connected to which host |
| `settings.rs` | The settings view: draws what the Lua config's `sidebar-settings` event returns, one line for each row with its name on the left (the kinds are in the comment at its top); a box is saved when it is left, a `models` row is a searchable list two lines high |
| `icons.rs` | All icons: Fluent UI System Icons converted to `Poly` paths (generated), and the two of the tab bar's sidebar button, drawn by hand |
| `tabmenu.rs` | The menu of a tab (right click on a tab), a modal drawn with the sidebar's `Kit`; see "The menu of a tab" |

Where the rest of `wezterm-gui` calls into it:

| File | Hook |
|---|---|
| `termwindow/mod.rs` | `TermWindow::file_sidebar`; `ToggleFileSidebar` calls `toggle_file_sidebar_visible()`; IME preedit goes to `file_sidebar_composing()`; `PasteFrom` goes to `file_sidebar_paste()` while the sidebar has the keyboard |
| `termwindow/mouseevent.rs` (tab bar) | The tab bar's settings button shows the settings view (`show_file_sidebar_view()`); a right click on a tab calls `open_tab_menu()`, and every mouse event goes first to `tab_menu_mouse_event()` |
| `termwindow/tabdrag.rs` | `move_tab_to_new_window()` and `move_tab_to_other_window()` for the menu of a tab, on `accept_tab()`, which dropping a dragged tab uses too; `tab_clicked()` calls `open_tab_dir()` for a double click on a tab, the same as the menu's "Open folder" |
| `overlay/prompt.rs` | `show_rename_tab_overlay()`, the line the menu's "rename" asks in |
| `termwindow/mod.rs` (focus) | Losing the focus closes the menu of a tab |
| `scripting/guiwin.rs` | `window:show_sidebar(view, toggle)` for the Lua config |
| `spawn.rs` | `spawn_command_pane()`: spawns as `spawn_command_internal()` and gives the new pane, for the hosts view |
| `termwindow/render/paint.rs` | `paint_file_sidebar()` after the panes and the tab bar |
| `termwindow/resize.rs` | `file_sidebar_reserved_width()` comes off the width before the terminal's columns are worked out |
| `termwindow/mouseevent.rs` | Events over a `UIItemType::Sidebar` area go to `mouse_event_file_sidebar()`, not to the pane |
| `termwindow/keyevent.rs` | The two stages of a sidebar text field, see "Keyboard" |
| `termwindow/render/fancy_tab_bar.rs` | The tab bar's sidebar button (`TAB_SIDEBAR`, `TAB_SIDEBAR_OPEN` while the sidebar shows), drawn with the lines of the window buttons next to it; `invalidate_fancy_tab_bar()` also drops the sidebar's cache |
| `config/src/config.rs` | The `file_sidebar*` options and `Config::sidebar_font_size()` |
| `wezterm-font/src/lib.rs` | `Entity::Sidebar` and `Entity::SidebarCode`, the sidebar's two fonts |
| `window/src/os/windows/shell.rs` | Drag and drop of files to other programs, showing a file in Explorer |

## State

Two switches decide what shows; only clicks change them, nothing shows or
goes away by itself:

- `visible`: the whole sidebar. The tab bar's button and `ToggleFileSidebar`
  flip it. Showing it also sets `expanded`. A new window takes
  `file_sidebar_visible` (false by default).
- `expanded`: the panel next to the strip. A click on the button of the
  view that is shown clears it; a click on any other view's button, or on
  any view's button while the panel is in, sets it and shows that view.

`view` is the view in the panel (`SidebarView`). The AI input box has the
keyboard while `ai.focused` is set. Showing the AI view with its button, or
a click on the box, sets it. Putting the panel in, `Escape` or a click on
the terminal clears it. The text fields of the other views have it while
`focus` (`Focus::Search`, `Form(i)`, `Setting(i)`) is set, relative to the
view shown: a click on a field sets it; showing another view, `Escape`, a
click elsewhere in the sidebar or on the terminal clears it. The forms
stay open when the keyboard goes.

## Languages

Every text is in the three languages of `ui_language`, side by side where
it is used: `t!("Save", "儲存", "保存")` for a fixed text and `tf!` for a
format (`config/src/i18n.rs`), `T(en, tw, cn)` in the built-in Lua config
and in `snip_ai.py`. A new text needs all three. English is the longest:
look at it first when something has to fit. The commands a new store starts
with are in `config/src/builtin/snippets.<language>.json`, with the same
ids, order and groups in each (a test checks that).

## Geometry and size

- Sizes in the code are pixels at 96 dpi (strip 46, icons 16 and so on) and go through `Kit::px()`, which multiplies by `ui_scale()`:
  `dpi / 96 * sqrt(font size / 9.5)`, clamped to 0.8..1.6. The square root
  makes the frame grow more slowly than the text. 9.5 is the font size the
  numbers were made for.
- The font size is `Config::sidebar_font_size()`: `file_sidebar_font_size`,
  else 8/9 of `window_frame.font_size` (12 for 13.5), so the sidebar stays
  second to the terminal. The font is `file_sidebar_font`, else
  `window_frame.font`, else the system's UI font.
- `reserved_width()` is the strip, plus the panel when it is expanded, at
  most 60% of the window. `resize.rs` takes it off before it works out the
  terminal's columns, so the terminal never goes under the sidebar.
- `file_sidebar_geometry()` gives the rectangles of the strip and the panel
  for this frame.
- With `content_card_gap`, the panel is a card beside the terminal's and
  the strip lies on the color of the tab bar. `render/card.rs` paints the
  frame of both, after the panes: the gap, the corners and the outline.
  The panel's left edge is dragged in the gap between the cards.

## Colors and type

- `Colors` holds every color of the sidebar and the menu. They come from
  `ui_colors`; those not given are mixed from the tab bar's colors, so any
  color scheme works. Nothing else in the sidebar names a color.
- The accent is for what is on and for the one main button. Second
  buttons are plain (`sidebar_text_button()`), icons are gray.
- Three kinds of text: the sidebar's font, small print (`Kit::small()`,
  `file_sidebar_small_scale` of it: titles of groups, hints, what comes
  second in a row) and commands (`Kit::code()`).
- A border of `box_model` lies outside `min_height`, and so does the
  padding: the height of a button is its padding plus its line of text.
  See `sidebar_pill()`. A block is never lower than a line of text.

## Drawing

Everything is made of three kinds of element from `box_model`:

- blocks (`DisplayType::Block` with colors and borders): the strip, the
  panel, buttons, selected rows, cards;
- text (`ElementContent::Text`), shaped with the sidebar's font;
- icons (`ElementContent::Poly`), the paths in `icons.rs`.

Each frame, `paint_file_sidebar()`:

1. works out the geometry; nothing more when the sidebar is hidden;
2. hashes everything that changes the look (`file_sidebar_cache_key()`:
   rectangles, dpi, config generation, focus, `expanded`, `view`, and each
   view's `hash_state()`);
3. uses the last laid out elements when the hash is the same, else builds
   them again with `build_sidebar()` and `compute_element()`;
4. renders them and adds their `UIItem`s, which mouse dispatch uses.

**A view must hash everything that changes what it draws**, or it shows
stale content until something else changes.

The laid out elements hold places in the glyph atlas. When the atlas is
made again (it fills up with the glyphs of a terminal full of CJK text),
those places point at other glyphs and the text comes out as fragments.
So `invalidate_fancy_tab_bar()`, which runs for that and for the other
reasons to lay the tab bar out again, also calls
`invalidate_file_sidebar()`.

Elements do not wrap or clip text. The AI view shapes its text itself and
breaks it into lines (`wrap()`): after a space, and on either side of a CJK
character, but never before a closing mark such as `。，、）”` or after an
opening one such as `（“`. It draws whole lines only. Buttons whose width
depends on their label measure it (`measure()`), so the label fits at any
font size.

## Mouse

Each element that reacts to the mouse has `item_type(UIItemType::Sidebar(..))`.
`mouse_event_file_sidebar()` handles the strip's own items (view buttons,
the settings among them, the resizer) and passes `SidebarItem::Files(..)`,
`Ai(..)`, `Snippets(..)`, `Hosts(..)` and `Settings(..)` on to the views. A
press anywhere in the sidebar but on a text field takes the keyboard from
the fields of the views (not from the AI box, whose view handles that). Dragging the panel's left edge
changes `width` (at 96 dpi), and the terminal is resized when the button
comes up.

Dragging a file out starts the system's drag and drop, which keeps the
thread until the drop. It is started from an async task, after the current
event, so that the window is not borrowed twice.

Text of the AI view is selected with the mouse (261214): the input box and
the conversation (the text of the messages and the commands of the cards,
not the cards' descriptions). Each layout keeps, for the lines it drew,
where they are and where their clusters start (`HitLine`: `input_lines`,
`chat_lines`, `list_rect`), and the mouse is hit-tested against those. A
press on `AiItem::Input` or `AiItem::Background` (`ai_select_press()`) puts
the caret or starts the selection; with the click count of
`last_mouse_click`, a double click selects a word and a triple one a line
(`field::word_at()`, `line_at()`); Shift extends. A single press sets
`dragging`, and each move comes back through `drag_file_sidebar()` →
`drag_ai_view()`; above or below the conversation it scrolls a row per
move. A selection of the conversation is a pair of `ChatPos` (message,
part, byte offset), so it stays right while the panel scrolls and the
lines wrap again. A press on the box clears the conversation's selection,
and one on the conversation the box's.

## Keyboard

While a text field of the sidebar has the keyboard
(`file_sidebar_has_keyboard()`: the AI input box, or the field of `focus`),
the hooks in `keyevent.rs` and `mod.rs` call the `file_sidebar_*`
functions of `mod.rs`, which pass them to the AI view or to the
`TextField` with the keyboard:

1. Raw keys: `Ctrl+V`, `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+Insert`,
   `Shift+Insert`, `Backspace`, `Enter`, `Escape` and, in a form, `Tab` go
   to the field before key assignments are looked at
   (`file_sidebar_wants_raw()`), or `Ctrl+V` would paste into the terminal.
2. Other keys go to the field first (`file_sidebar_key()`); those it does
   not want go on to key assignments, so `Ctrl+B` and `Ctrl+T` still work.
   Keys nobody wants are swallowed and never reach the pane. What a key did
   comes back as a `FieldKey`: Enter submits (the search fills in or
   connects, a form saves, a setting is sent), Tab moves through a form,
   Up and Down in a search box move the selection.
3. Text from the input method comes through `file_sidebar_composed()`,
   the preedit through `file_sidebar_composing()`.
   `set_text_cursor_position()` puts the candidate window at the field's
   caret (`ai.caret_rect`, or `Sidebar::caret` for the others).
4. A settings box needs no Enter (261215): leaving it (a click elsewhere,
   Tab, Escape, another view, hiding the sidebar) sends it when its text
   changed, through `settings_leave_field()`. Requests to the Lua config
   wait their turn (`pending`), so the box saved by a click on a button
   goes before the button. Tab and Shift+Tab go through the boxes.
5. After `Escape` gives the keyboard back, its key-up is eaten
   (`file_sidebar_eat_key_up()`); otherwise it reaches the shell as a
   win32-input-mode sequence such as `;0;107;1;0;1_`.
6. Selection and clipboard (261214): every field, the AI box too, is a
   `TextField` with a selection (`anchor` to `caret`). Shift with the
   moving keys extends it; typing, pasting, Backspace and Delete replace
   it. `field::shortcut()` names the keys: select all, copy, cut, paste
   are `Ctrl+A/C/X/V` on Windows and Linux (`Ctrl+Insert`, `Shift+Delete`,
   `Shift+Insert` too) and `Cmd` on macOS, where `Ctrl+A` stays the start
   of the line. In the AI view, select all selects the conversation after
   a click on it, the box otherwise; copy copies the box's selection, else
   the conversation's. With nothing selected, copy and cut go on to key
   assignments, and the pane still gets nothing. The copy key assignment
   (`Ctrl+Shift+C`; `Cmd+C`, also through the Edit menu on macOS) copies
   the sidebar's selection while there is one (`CopyTo` in
   `termwindow/mod.rs`, `file_sidebar_copy()`). A secret is selected as
   dots and never copied.

## Work off the GUI thread

- Git: `git status --porcelain=v1 -z --untracked-files=all` runs on another
  thread (`spawn_into_new_thread`), at most every 4 seconds while the files
  view shows, and at once on refresh. Repositories nested up to 3 levels
  below the root are read too. The result comes back with
  `TermWindowNotif::Apply`.
- AI: the request (conversation, pane state) is written to a JSON file in
  the temp directory, and `file_sidebar_ai_command` (by default
  `python -I -X utf8 ~/.wezterm-ai/snip_ai.py chat`) runs on another thread;
  its answer comes back with `TermWindowNotif::Apply`. While it runs, the
  panel is painted again every 0.4 seconds for the "thinking" dots.
- On Windows, programs run with `CREATE_NO_WINDOW`, so no console flashes.

Two Lua events link the AI view to the config:

- `sidebar-ai-context(window, pane)`: returns a JSON string that replaces
  the pane state sent to the AI (`domain`, `title`, `cwd`, `process`,
  `screen`); without a handler, or when it returns something else, the
  sidebar builds that state itself from the pane and its last lines.
- `sidebar-ai-fill(window, pane, cmd, desc, run)`: puts a command on the
  pane's command line; without a handler, the command is pasted. It must
  not press Enter itself: when `run` is true, the sidebar presses it after
  the handler returns, with `pane.key_down()`, which goes through the same
  writer as the paste. Enter written to the pty directly (`send_text('\r')`)
  can overtake the paste.

## Running a command from a card

A card's button is "執行" (run), or "填入終端" (fill in) when the command
has a `<placeholder>` to complete; a dangerous one runs on a second click
(`armed`). Running fills the command in, presses Enter, and keeps a
`Running` state that a timer looks at every 0.5 seconds:

- Before the command goes in, the text left of the cursor (the prompt) and
  its row are kept. The command is done when the cursor is on another row
  behind the same prompt, or one ending in the same mark (`$`, `#`, `%`,
  `❯`, for a `cd` that changed the folder in it), the screen has not
  changed for 0.6 seconds, and a shell is in front.
- The program in front alone can't tell that on Windows: a Git Bash
  command such as `sleep` runs in a child process that does not show, and
  the shell seems to be in front all along.
- With no shell in front at the start (Claude Code, ssh), done means the
  screen has not changed for 3 seconds. After 2 minutes, the AI looks at
  the output so far.
- Then the AI is asked by itself, with `ran` in the request, and reads the
  screen of the pane the command ran in, not of the active one. The stop
  button stops waiting and leaves the "看看執行結果" button. So does a
  command that ends while the AI is answering something else, or while
  the sidebar isn't showing the AI, or whose pane was closed: nothing is
  asked unseen.
- The prompt kept may hold more than the prompt, the start of a command the
  user had typed (`% ech`); the Lua config clears the line before filling
  in the card's command, and a prompt that the kept text starts with, and
  that ends in a mark, counts as well. Without the Lua config, Run sends
  Ctrl+E Ctrl+U first when bash, zsh or fish is in front. On the same row
  (`clear` on a screen whose first row it was) only the very same prompt
  counts, and not in the first second.
- A double click on a card does it once (`last_card_click`, 0.5 s), and
  doesn't confirm a dangerous one; while a command runs, no other card
  runs: its command would go to the running one as input.
- The ids of questions and runs come from one counter for the process
  (`NEXT_ID`): they name the request files of all windows, and an answer
  that comes back after a new conversation can't pass for the answer to
  its first question. Stop and a new conversation kill the AI program
  (`Pending::cancel`); it is killed after 3 minutes as well.

What is known not to work:

- On Windows a REPL whose prompt ends in the shell's mark, as `python`
  (`>>>` after a `>` prompt) or `ssh` to a host with a `$` prompt from
  Git Bash, passes for the shell's prompt: the AI is asked while the
  program still runs.
- A prompt that ends in a letter or a digit and changes every time (a
  clock in it) isn't found again: the AI is asked after 2 minutes.
- The files view reads directories on the GUI thread: a root on a slow
  network drive stalls the window every 2 seconds.

## Keys and overlays

While the input box has the keyboard, keys that are no key assignment go
to it, but not while an overlay is over the pane (a menu such as the
command palette, search, copy mode): those take the keys, and the box gets
them back when it is gone. Showing another view, the settings too, takes
the keyboard from the box, and so does the leader key for the next key. Characters typed with Alt or
AltGr that are no letter or digit (`@`, `{` on many layouts) go into the
box.

## macOS

- Cmd+V comes through the Edit menu as `PasteFrom`, so `PasteFrom` goes to
  the input box while it has the keyboard.
- The default AI program is `python3`; macOS has no `python`.
- Dragging files out and showing a file selected in the file manager are
  done for Windows only; on macOS, dragging does nothing, and "show" runs
  `open -R`, which selects the file in Finder.
- git names the top of a repository by its real path (`/private/tmp/x`
  for `/tmp/x`); `git::as_under` names it as the shell does, so that the
  marks land on the tree.
- The directory of a shell on another computer (OSC 7 with another host,
  as over ssh) is not shown as a local one; neither is, on Windows, a path
  without a drive (WSL's `/home/u`).
- git runs with `--no-optional-locks`, so that its status never holds
  `index.lock` while the user commits.

## The menu of a tab

A right click on a tab opens it; upstream opened the tab navigator there,
which the menu's last group still offers. It is a `Modal`, as the command
palette is, drawn with the sidebar's `Kit`, colors and icons. The groups
have no titles, only a thin line between them.

- What the tab holds decides its first group (`tab_menu_info()`), in this
  order: ssh (`ssh` in the foreground, or a pane the hosts view
  connected); Claude Code (the foreground program is `claude`, or the
  config's hooks wrote a session to
  `<session dir>/agents/<gui pid>-<pane id>.json` and the pane reports a
  `program_status` or runs no shell); another program; a shell. The
  tab, split, window and close groups are the same for all.
- Modals get no mouse events upstream: `mouse_event_impl()` passes every
  event to `tab_menu_mouse_event()` first. A press outside closes the
  menu; over the tab bar the press goes on (another tab is selected), over
  the terminal it is swallowed.
- Keys: Up, Down, Home, End, Page Up, Page Down, Right opens a submenu,
  Left and Esc close it, Esc closes the menu, Enter and Space run the item.
  A key with Ctrl, Alt or Cmd closes the menu and goes on as usual.
- Closing a tab whose program still runs asks for a second click on the
  same row ("再點一次…"), as the close button of a tab does, instead of the
  confirm overlay.
- "Duplicate" spawns in the pane's domain and directory (ssh again with
  the same arguments), or connects the same host of the hosts view again,
  and moves the new tab next to the old one.
- The shown key of an item is the first binding of its action, sorted:
  the command key first on macOS and the Windows key last elsewhere, then
  the shortest label.

## Icons

`icons.rs` is generated from the SVG files of Fluent UI System Icons
(`@fluentui/svg-icons`, MIT). The converter turns arcs into cubic curves,
each cubic curve into two quadratic ones, and the coordinates into
`BlockCoord::Frac(n, 120)`; holes are subpaths that wind the other way,
which the nonzero fill leaves out. `n` is an `i8`, so it must stay at most
127. The tab bar's four buttons use small sizes (12 and 16) cropped to the
drawing. The converter is kept outside this repository; to change an icon
without it, any path on the 120 grid in the same form works.

## Adding a view

1. Add a variant to `SidebarView` and to `SidebarView::ALL`, an icon in
   `SidebarView::icon()` and a name in `SidebarView::from_name()`.
2. Add a module with its state, a `hash_state()`, a `build_*_view(&Kit, RectF)`
   and a mouse handler, as `files.rs` and `ai.rs` do. A list with search,
   groups and a form is mostly `list.rs` and `form.rs`, as in
   `snippets.rs`; a refresh that makes the rows again before each paint
   keeps them in step with the data and the pane.
3. Add an item variant to `SidebarItem` for its mouse areas, and call the
   three from `file_sidebar_cache_key()`, `build_sidebar()` and
   `mouse_event_file_sidebar()`; and the refresh from `paint_file_sidebar()`.
4. A text field: a `Focus` variant, the field in
   `file_sidebar_focused_field()`, what Enter does in `file_sidebar_key()`,
   the caret in `Sidebar::caret` when it is built.
5. If it does slow work, do it on another thread and come back with
   `TermWindowNotif::Apply`.

## Things that went wrong before

- Text in fragments: the atlas was made again under a cached layout, see
  "Drawing".
- Fixed button widths cut off labels once the font grew; measure labels.
- `。` alone at the start of a line; see the wrapping rules.
- `E0382 borrow of moved value` in closures: the crate is on edition 2018,
  where a closure takes the whole variable, not just the field it uses.
  Clone the field into a local first.
- CJK in the command font came out as boxes: the sidebar's own fonts do not
  look for fallbacks as the terminal does, so `SidebarCode` has a CJK
  fallback added.
- Rounded corners of a bright border showed as square dots: the corners are
  filled with the border color; nest two rounded blocks instead.
- Buttons wider than measured and on top of each other: `min_width` is
  the content's, without the padding. Text buttons and chips are as wide as
  their label and their padding, with no `min_width`.
- A small dot drawn as a block came out as a tall bar: an element with
  text, even empty, is at least a line high. Draw small shapes as icons
  (`DOT`).
- Text on filled buttons in the tab bar's bright color was green on blue
  with the Termius theme: it is the palette's white there.
- A key label in the menu of a tab cut to `Shift+Alt…`: `→` shaped
  narrower than the line it is laid out in. Key labels are at least a
  cell per ASCII character and two per other one (`keys_width()`).
- A key label `Ctrl+b` one time and `Ctrl+B` the next: an action has
  several bindings, which come in no set order; they are sorted, and a key
  of one character is shown in capitals.
- A line of the menu a pixel high came out as tall as a line of text, as
  the dot above; it is drawn as a stretched filled icon (`RULE`).
