# ADR 0144: The Actions panel as a script editor, and what the dock does not special-case

* Status: accepted (2026-12-04)
* Relates to: [ADR 0024](0024-frame-scripts-and-test-movie.md) (frame scripts),
  [ADR 0052](0052-actionscript-small-logic.md) (the script subset),
  [ADR 0075](0075-dockable-panels-and-workspaces.md) and
  [ADR 0087](0087-dockable-panels-second-slice.md) (the dock),
  [ADR 0125](0125-the-roadmap-as-a-guideline.md) (a slot for every pull request),
  [ADR 0143](0143-the-script-language-is-the-documents.md) (the script language),
  [ADR 0141](0141-effects-on-a-layer-and-a-keyframe-and-the-frame-picker.md) (layer and frame effects)

## Context

One contributor (rcoenen) opened a connected series of eighteen pull requests: thirteen that
turn the Actions panel into a script editor of the kind the reference app has (a tree of every
script, pinned scripts, find and replace, colouring, a formatter, typing aids), one dock fix, and
four for legacy `.fla` files. They were written as a stack: later ones contain earlier ones, and
four of them branch from the same commit and change the same function. Each was reviewed
against `main` as it is now, and the ones that meet the bar were merged in one batch with their
commits kept.

Reviewing them as one design raised questions that a single pull request does not answer. This
record holds the answers.

## Decision

### 1. The panel is the script tree and the code

The Actions panel shows the tree of every script on the left and the code on the right, with a
location label, a tab strip for pinned scripts, a find bar, and a line and column readout. The
Frame and Instance tabs, the Timeline and Keyframe pickers, the Type row and the language row
are gone. What they did moves, it is not removed:

* A button's, movie clip's or input text's **events** are a section of Properties when one such
  instance is selected.
* A keyframe's **no-code action list or plug-in entry** is chosen in Properties › Frame actions.
  The panel shows such a keyframe read-only and says where to change it.
* The **script language** is the document's ([ADR 0143](0143-the-script-language-is-the-documents.md)),
  changed in Properties › Document and Publish Settings.

The reference app's panel has no such rows either, and an artist coming from it looks for code
in the Actions panel and for an object's settings in Properties.

### 2. One answer to "which script is open"

Four of the pull requests each needed "the script the editor shows" and each asked the timeline's
playhead for it. With pinning merged, that is wrong whenever a pinned tab is in front: a line
command or an inserted instance path would apply the pinned editor's selection to the
playhead's script. There is now one answer, `actions_panel::shown_target`: the pinned keyframe
when a pinned tab is in front, otherwise the timeline's. The editor records it each time it is
drawn (`ScriptNav::target`), and the line commands, the find bar and Insert Instance Path all
use it.

A pin names one keyframe. When that keyframe is cleared its frame belongs to the keyframe before
it; the tab then says the keyframe is gone and shows no editor. It never falls back to the
script that now covers the frame.

The line commands (Indent, Outdent, Toggle Comment, Duplicate Line) have menu entries and
shortcuts that work anywhere in the window. Without a script on show they do nothing and say
why: the bare command would otherwise take the whole script of the timeline's frame.

### 3. A formatter never changes what a script does

`script.format` does not trust its own layout. It rewrites a script only when the text before
and the text after **compile to the same program** (the compiled form with source positions
removed). Otherwise it leaves the script as it was and says so; a script with problems is
refused, because there is nothing to check the result against.

This was decided after review found layouts that changed meaning (statements ended by a line
break joined inside a closure, after `import x.*` and after a typed vector; a sign pulled up to
`return`). Fixing each case in the printer would leave the next one to be found by an artist.
The check makes the class of bug impossible to ship: a wrong layout becomes a refusal.
The cost is that a script the subset does not compile cannot be formatted yet. Indentation
stops at 64 levels, so the output is bounded by the token count however deep a script nests.

The test (`script_format_never_changes_what_a_script_does`) runs the command over scripts whose
layout carries meaning and over 600 generated ones, with every option on and off, and requires
all three outcomes to occur: laid out again with the same meaning, unchanged, and refused with
the text untouched.

### 4. Finding in scripts is bounded and costs one pass

`script.find` walks each script once, keeping the line and column as it goes. It stops at
`find::MAX_HITS` and reports `more`. A hit carries at most 240 characters of its line.
`script.replace_all` decides that a result would be too long before building it, and leaves
layers with no match shared with the undo history. `script.indent` and its siblings count
characters as they write.

`find.search` with `in: [scripts]` already finds text in scripts. The script commands stay
because they answer a different question (line and column in the open script, next and
previous), and the Find in Scripts window lists hits by line; both use the pattern builder of
`find.rs`, so there is one place where a pattern is made safe.

### 5. The dock does not special-case a panel

Two pull requests were declined on design:

* **"The Actions panel always floats"** (#746). ADR 0075 says every panel docks on any side,
  stacks and floats, and the user's layout is theirs. Forbidding one panel to dock takes a
  choice away (the bottom dock is a good place for code on a wide screen, and the reference
  app allows it), rewrites saved workspaces that had it docked, and adds a refusal to every
  docking path. It also makes the panel harder to reach: Ctrl+F6 does not visit a panel in a
  window of its own, and such a window is not in the main window's accessibility tree, so a
  screen-reader user who docks the panel to reach it could no longer do so. The problem behind
  it, a code editor squeezed into a narrow dock, is answered where it belongs: Actions opens
  floating by default, and the panel stacks the tree above the code when it is narrow.
* **"Collapse the Actions panel to a chip"** (#781). It is built on always-floats, keeps one
  panel's window state in the engine's `Session` (the layout is the shell's: ADR 0075), and
  applies to one panel. The want is real and general: any floating window should collapse to
  its title strip, as the reference app's floating panels do. That is backlog P-063, in the
  dock's own `Float`, for every panel, reachable by keyboard.

**Floating windows that come back after a display goes away** (#750) is held, not declined: the
problem is real, but as written a window one screen-width beside the editor still counts as on
screen (so the common two-monitor case on Windows and X11 is not rescued), a third monitor's
windows are recentred on every start, and the check runs on every frame against the saved
corner, so it fights a window the user has just moved. It needs the list of connected screens
rather than a guess from the editor's own, checked once when a window opens or the screens
change. P-063 carries it.

### 6. Flash 8 filters stay on the instance

Filters and blend modes read from a Flash 8 to CS4 file (#699) land on the symbol instance and
the text block, which is where those versions store them. Layer and keyframe effects
([ADR 0141](0141-effects-on-a-layer-and-a-keyframe-and-the-frame-picker.md)) came to the
reference app later and have no record in these files, so nothing is mapped onto them.
A filter list on a graphic instance, which those versions cannot make and our model does not
allow, is left out and reported.

## Consequences

* `docs/parity.md` gains rows for the script editor's features; `script.format` stays
  **partial** until the panel has a button for it and it formats scripts outside the subset.
* Left for later, in backlog P-062: a Format button and a Remove Script control in the panel's
  toolbar; Next and Previous in the find bar scrolling to the match; the find bar's Escape
  taken only while the bar or the code has the keyboard; contrast of highlighted matches under
  syntax colours; the Find in Scripts list refreshing after an edit; a command to go back to
  "Following frame"; caching the tree's rows; an `absolute` path that is absent rather than
  guessed when the chain from the main timeline is not known; telling the user when a legacy
  file mixed script languages.
* Authors of declined pull requests get the reason and the backlog item that carries the want.
