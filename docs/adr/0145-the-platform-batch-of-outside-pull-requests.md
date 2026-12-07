# ADR 0145: The platform batch of outside pull requests: what merged, what is held

* Status: accepted (2026-12-04)
* Relates to: ADR 0125 (a slot for every pull request), ADR 0092 and ADR 0135 (graphics
  failures mid-session), ADR 0064 (the menu bar from the keyboard), ADR 0013 (ActionScript),
  ADR 0016 and ADR 0030 (motion tweens and their paths), backlog P-001, P-012, P-038 and P-053

## Context

Ten pull requests from outside were open on the platform, import and export side, filed from
2026-11-28 to 30. Each was read against `main`, given a slot in the roadmap's table first
(ADR 0125), and then merged with its author's commits, held, or left to the team. Three of the
decisions are hard to take back, so they are written here.

## Decisions

1. **On macOS the menus are the system's, and `muda` is used directly** (#684). The in-window
   bar and the system bar are two views of the same registry: `menus::native_tree` lists what
   `menus::menu_contents` draws, and a test fails when a registry command is in one and not the
   other. Items that are not registry commands (zoom, workspaces, panels, open documents) are
   listed by hand in both, as they already were in one; making them commands is P-053's
   business, not this change's. A shortcut pressed on a menu item goes back to egui as the key
   press, so text fields, dialogs and Test Movie keep their own key rules.

   AGENTS.md rule 9 would put this in craft-libs' `craft-menu`. That crate needs the craft-ui
   runtime's input hook, which AniCraft's shell does not run. `muda` is MIT OR Apache-2.0 and is
   already in the build through craft-ui, so no licence and no crate is new. When `craft-menu`
   works without the runtime, the move is a pull request of its own (rule 8).

   **Mac keys win over the reference app's on a Mac, in one place.** Redo is ⇧⌘Z in every Mac
   app, and the reference app gives that key to Remove Transform. On macOS Redo takes it (⌘Y
   still redoes) and Remove Transform has no default key; the shortcut editor can give it one.
   Windows and Linux keep the reference app's keys. ⌘H, ⌥⌘H and ⌘M are the system's and cannot
   be assigned.

2. **A lost graphics device reopens AniCraft in a fresh process** (#693, ADR 0135). ADR 0092
   closed the window and opened another in the same process. eframe can paint once more on the
   lost device before it closes, and that paint can panic inside the renderer, so the hand-off
   now happens before the paint, or in the panic hook when the paint got there first. What was
   checked before merging:
   * **No work is lost.** Every tab with unsaved work is written to the recovery folder and the
     write is waited for; a tab whose copy could not be written reopens its saved file; brush
     strokes still being traced are painted into the copy. The cost of holding a snapshot each
     frame is a clone of the document's shared parts (reference counts, not data).
   * **It cannot loop.** A replacement is marked in its environment and never starts another:
     a second loss writes the recovery copies, says so and ends.
   * **What it gives up:** the old process ends without its usual exit, so the places of
     floating windows from that session are not remembered. A stuck surface, and every other
     graphics error, still takes ADR 0092's path.
   * **Not shown yet:** a real driver reset. The tests inject the loss.

3. **SWF publishing stays "won't do" until the person decides otherwise** (#698, held).
   `parity.md` and ADR 0013 say so, and a pull request cannot take that back by carrying an ADR
   that calls itself accepted. Its provenance also needs an account by document and section
   (`standards/clean-room.md`), above all for the ActionScript 1 and 2 compiler, which the
   published specification does not describe. The roadmap lists what its author is asked.

## Also in the batch

* #767 (the status bar moves the window on macOS) and #695 (the timeline header fits with the
  release fonts) merged as they are.
* #784 merged and was cut to what `main` does: a test may not pin a file version or the
  absence of fields that only an unmerged pull request has (AGENTS.md rules 27 and 28). What is
  left guards one behaviour no other test did: a motion path on a symbol sheared past a tween's
  limit keeps its pose through path edits, undo, and saving and reopening.
* #782 (Photoshop files) was merged by the lead while this batch ran, after its author added an
  allowance for the whole file. The reader is craft-libs' `craft-psd`, as rule 9 asks. This
  batch adds its documentation.
* #694, #649 and #563 change workflows and are the team's (rule 17).

## Consequences

* The macOS menus are checked only by the macOS leg of CI and by tests of the tree; nobody has
  yet used them by hand, with VoiceOver or with the keyboard. That is the first thing to do on
  a Mac after this merges.
* Two lists of the non-registry menu items exist until those items are commands.
