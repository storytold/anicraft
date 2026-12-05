# ADR 0143: The fourth outside batch: Auto Keyframe, and what a symbol keeps to itself

* Status: accepted (2026-12-04)
* Relates to: ADR 0016 (motion tweens key on their own), ADR 0020 (sound), ADR 0044 (edits
  across layers), ADR 0084 (an armature member's properties hold on every pose), ADR 0089
  (Lottie keys), ADR 0125 (a slot for every pull request), ADR 0136 (the third batch), ADR 0141
  (`element.set_loop` with `keyframe`), backlog P-008, P-017, P-021, P-036, P-045, P-050, P-057
  and P-058, outside PRs #620, #708 to #710, #716, #737 to #739, #768 to #772 and #776 to #778

## Context

Sixteen pull requests by one outside author were read against `main`. Fourteen were merged
with their commits; one (#777) was merged by a maintainer while the batch was being put
together; one (#620) is not merged yet. Most of it is ordinary and is in the changelog and the
roadmap's pull request table. Five things are decisions, because they change what existing
documents show or because they are hard to take back.

## Decision

### 1. Auto Keyframe is editor state, and the rule lives in the engine (#778)

* The toggle is `timeline.toggle_auto_keyframe`, **off by default**. It is state of the
  session, as the view aids are: not in the document, not an undo step, shared by the open
  documents. A document therefore opens the same whoever made it.
* The rule is applied where every artwork edit already asks for the keyframe at the playhead
  (`Session::editable_keyframe_in`), not in the window. The CLI and MCP follow the same rule
  as a drag on the stage, and no command had to learn about it one at a time.
* On a held frame the keyframe is a copy of what the frame shows, as F6 makes, and it is made
  inside the command, so the keyframe and the edit are **one undo step** and a command that
  fails leaves no keyframe behind.
* Inside a motion tween nothing changes (ADR 0016); a classic or shape tween already keyed.
  Locked layers refuse the edit as before. A hidden layer is not keyed: you would be keying
  what you can't see.
* **Past a layer's last keyframe the new keyframe starts blank**, as it does with the toggle
  off. The pull request copied the last keyframe there, as F6 does. We changed it: the toggle's
  promise is "a copy of what this frame shows", and that frame shows nothing, so a copy would
  put the earlier drawing under the new one. With the toggle on or off, drawing past the end
  now gives the same document.
* Selecting never makes a keyframe. A marquee or Lasso that would cut a merged drawing on a
  held frame therefore takes nothing until the frame is keyed. That is said in the guide.

Not decided here, and listed in the roadmap: remembering the toggle between runs, and a group
or drawing object opened on a held frame, which is still edited in the earlier keyframe.

### 2. A symbol's guide layers are not part of what the symbol shows (#771)

Evaluation skips guide layers of a nested timeline. They are listed, marked as guides, only
for the timeline being edited (the root of the evaluation), so they show while that symbol is
edited, on the edited instance alone, and never through an instance on another stage. Bounds
and hit tests agree. A guided layer inside the symbol still follows its motion guide.
`evaluate` stays a pure function: the test is the depth it already tracks.

This changes existing documents on the stage only (guides were never exported): a visible
guide layer inside a symbol no longer shows where the symbol is placed, which is what the
reference app does.

### 3. Playing inside a symbol plays that symbol (#776)

While a symbol (or a group) is open, play and scrub lay out that timeline's sounds from its
own first frame, by the rules of the whole movie (`doc::sound::timeline_voices`). The cached
layout is keyed by the timeline it is of, because entering a symbol does not change the
document. Exports and Test Movie still lay out the whole movie.

### 4. A graphic on an armature runs on across poses (#710)

ADR 0084 made a member's looping hold on every pose. Its frame offset still restarted at each
pose keyframe, so a looping graphic jumped back whenever the armature was posed. Now a run
continues across consecutive poses that share the member's symbol, looping and first frame,
and restarts where one of those changes. `element.set_loop` with `keyframe: true` (ADR 0141)
therefore means the same on an armature as elsewhere: a new pose at the playhead, and the
change from there on. One function (`graphic_start`) gives the start to the stage, the player,
the sound walk and the HTML page.

Existing armatures with graphic members play differently: they run on where they restarted.
The old behaviour was the bug reported (#696); whether an imported Animate armature plays
the same was not checked against the reference app.

### 5. The stroke-join pull request is planned, not held (#620)

What ADR 0136 held it for is answered: joins are found once for an evaluated frame, the work
is bounded and tested on ten thousand edges, one chain builder serves joins and shape tweens,
and the exports join too. It is not in this batch because it changes what every renderer and
export draws for raw strokes, and it still changes how shape tweens pair line ends without a
test or a word about it. The roadmap row lists what is left (six items). It should merge as
a pull request of its own, with a frame time measured before and after.

## Smaller choices, recorded so they are not rediscovered

* **Clear exports keep their defaults.** `background` on `file.export_gif` and
  `file.export_video` defaults to true (the stage colour), as PNG does, so existing scripts
  and profiles write what they wrote. A GIF pixel is clear or opaque, so soft edges are cut at
  half coverage and each frame clears the one before. Only `.webm` carries alpha; MP4 refuses
  before anything is rendered. A video is written beside its target and moved into place when
  it is whole, so a failed export no longer destroys the file it would have replaced.
* **Selected text is drawn in the text colour** (#768), because egui draws selected text, IME
  composition text and a focused text field's outline with one stroke. The outline of a
  focused text field is therefore the text colour and not the accent. Drawing our own field
  frame would bring the accent back; it was not worth a second text field.
* **View Only the Active Layer has a root of its own** (#737): the rows shown follow the layer
  the button was pressed for, not the selection, a tab at a time. The active layer can
  therefore be one whose row is not shown.
* **The hint about fills and outlines is said once** (#738), in the status bar, which is
  translated and announced. A preference remembers it; a failed save lets it be said again.
* **Under the frames: Auto Keyframe, then Undo and Redo.** In a narrow timeline Undo and Redo
  give way first, because the menu and the keys do them, while a toggle that is on and out of
  sight is a mode nobody can see.

## Consequences

* Two changes alter what an existing document shows: nested guide layers (stage only) and
  graphic members of an armature (everywhere). Both are the reported bugs.
* The command list grows by one (`timeline.toggle_auto_keyframe`); two commands gain a
  `background` option; the `.anicraft` format gains two defaulted fields in the publish
  profile and nothing else.
* `parity.md`: undo buttons, Auto Keyframe on regular layers and Selection are done; video
  with alpha is partial (WebM).
