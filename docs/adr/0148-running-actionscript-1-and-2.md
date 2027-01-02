# ADR 0148: Running ActionScript 1.0 and 2.0 from source

* Status: proposed (2026-12-22). Nothing here is built.
* Relates to: ADR 0013 (ActionScript compatibility), ADR 0052 (small logic), ADR 0120 (binary
  `.fla` files), backlog P-031, #293. ADR 0143 (the script language is the document's, not merged yet)
  decides where the language is stored; this ADR works with or without it.

## Context

Documents from before Flash CS3 usually carry ActionScript 1.0 or 2.0, and later ones may. AniCraft
opens binary `.fla` files in Flash 8's format; those of Flash MX 2004 and earlier are refused (#289).
In the files that open, frame scripts are kept but none in ActionScript 1.0 or 2.0 runs:
`SourceScript::compiled` refuses `ActionScript1or2` whole. A movie with a `stop()` plays straight
past it. #293 asks for these scripts to run.

The simplest of these scripts only steer the timeline (`play`, `stop`, `gotoAndPlay`). Others add
variables, `if`, clip properties and `Math.random`, and some ask the loader how far it has got.

## Decision

1. **A second front end, not a conversion.** `anicraft_actions::as2` parses ActionScript 1.0 and 2.0
   source and lowers it to the script IR that `as3` lowers to. The player, Test Movie, the HTML
   export and the budgets stay one runtime (ADR 0013). The author's text is never rewritten.
2. **Rewriting the text as ActionScript 3.0 is refused.** It would leave two copies to keep in step,
   and a literal translation can run and still be wrong: `_alpha` counts to 100 where `alpha`
   counts to 1, and names that needed no declaration would.
3. **Whole or not at all**, as ADR 0013 says. A script that uses anything outside the subset doesn't
   run, and says what and where. The one exception is a call that only reaches outside the movie
   (`getURL`, `fscommand`) and whose arguments are plain values: it is ignored and noted, and the
   rest of the script runs. An argument that calls a function or changes a variable does something
   the movie may depend on, so a script with one is refused, and says why.
4. **Three stages, each useful alone.**
   * **Stage 1, timeline control:** `play`, `stop`, `gotoAndPlay`, `gotoAndStop`, `ifFrameLoaded` and
     `stopAllSounds`, on any clip: `with` and dotted paths (`_root`, `_parent`, `this`, a clip's name)
     are part of this stage. Scripts in `on (…)` are not; they wait for stage 3.
     `ifFrameLoaded` runs its block when the script's own timeline or the main one has the frame or
     label it names, as the whole movie is there from the start (a preloader is often a clip that
     waits for the main timeline). One of the two having it is enough: a clip with 5 frames on a main
     timeline with 20 can ask for frame 10, and so can a clip with 20 on one with 5. A frame or label
     that neither has, and a frame the script works out, are refused with the reason: the reference
     doesn't say what they give.
     `stopAllSounds` needs a statement of its own in the IR.
   * **Stage 2, small logic:** variables that need no `var`, `if`/`else`, loops, functions, `trace`,
     the `Math` that ADR 0052 has, `<>` and the word operators (`and`, `or`, `not`, `eq`, `add`),
     and `_x`, `_y`, `_xscale`, `_yscale`, `_alpha`, `_rotation`, `_visible`, `_name`, `_xmouse`,
     `_ymouse`, `_currentframe`, `_totalframes`, `_framesloaded`.
   * **Stage 3, scripts on instances:** `on (release)` and `onClipEvent (load)`. They need a place in
     the document first (below).
5. **Differences are lowered, not run differently.** Units are converted where a property is read or
   set (`_alpha`, `_xscale` and `_yscale` are percentages). A bare name inside `with` looks in that
   clip first.

## Open questions

* **Names and upper and lower case.** Player versions up to 6 ignored case and later ones didn't. A
  binary `.fla` names its publish version; what to do when nothing does isn't decided.
* **`undefined` in sums and text** also changed with the player version: up to 6 it was 0 in sums and
  nothing in text. A script that reads a variable nothing sets should be reported rather than run.
  One read before it is set, as in `if (n + 1 == 1) stop(); n = 1;`, can't always be found without
  running the movie. It should be `undefined`, by the rules of the version the movie names. What to
  do when it names none is the same open question as for upper and lower case.
* **Where scripts on instances live.** An instance holds typed event actions today, not source text.
  Keeping `on (…)` text needs a new field in the document, which both importers would fill. It is its
  own change, before stage 3: until then those scripts are left out on opening, and counted.

## Not planned

Classes, `prototype`, `eval` and computed names, `loadMovie`, opening web pages (`getURL` is ignored, see
decision 3), networking, and a bytecode machine. ADR 0013's tier 3 is unchanged.

## Clean room

The language is learned from ECMA-262 (3rd edition) and Adobe's published ActionScript references.
Behaviour is checked against files the project or a consenting contributor made. No player's or
decompiler's source is read.

## Consequences

* After stage 1 a file plays if its only scripts are frame scripts that use what stage 1 has.
* Files whose buttons carry the interaction stay still until stage 3.
* The two front ends share the IR, so a change to it has to keep both working.
