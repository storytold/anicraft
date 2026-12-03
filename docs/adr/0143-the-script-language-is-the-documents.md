# ADR 0143: The script language is the document's

* Status: accepted (2026-11-30), built
* Relates to: ADR 0013 (ActionScript compatibility; its tier 1 left a document-wide language
  out), ADR 0024 (frame scripts and Test Movie), ADR 0009 (XFL import), ADR 0120 (legacy FLA
  import), issue #714

## Context

ADR 0013 kept each frame script with the language it was written in (`SourceScript::language`)
and let the Actions panel change it per keyframe. An Animate document doesn't work that way:
its publish settings name one language for the whole movie, ActionScript 3.0 or ActionScript
1.0 & 2.0, and every script in it is compiled for that one virtual machine. Keeping the
language only on scripts went wrong in three ways (#714):

1. **Importing lost it.** The XFL and legacy FLA importers read the publish setting and stamped
   it on the frame scripts they found. A file without frame scripts kept no trace of it, so the
   first script typed into an ActionScript 2.0 document was taken as ActionScript 3.0.
2. **A document could mix languages.** One keyframe in 3.0 and another in 1.0 & 2.0 is a movie
   no player runs as one; Test Movie ran some frames and quietly skipped others, and a SWF
   export (#698) can only declare one language for the whole file.
3. **Pasting carried the source's language.** Keyframes or symbols copied from a document in
   the other language arrived with it.

## Decision

1. **The document holds the language.** `Document::script_language` (default ActionScript 3.0)
   is the language of every kept script. `Document::set_script_language` sets it and re-tags
   each `FrameScript::Source` whose language differs, across every scene and library symbol.
   A re-tagged script is a new `SourceScript`, so its compile cache starts empty and it is
   compiled again in the new language; scripts already in the language are left as they are,
   sharing what they shared.
2. **Files written before this keep working.** A `.anicraft` file without the field gets a
   language from its scripts: ActionScript 3.0 if any script is in it (the language that
   runs), else the language of the first script, else the default. Loading then re-tags the
   rest, so a loaded document never mixes languages.
3. **The importers set it whether or not there are scripts.** The XFL importer takes it from
   the current publish profile (`ActionScriptVersion`), the legacy FLA importer from
   `Vector::ActionScriptVersion`; "1" and "2" are ActionScript 1.0 & 2.0, anything else 3.0.
4. **One command changes it.** `script.set_language` sets the language and re-tags every kept
   script as one undo step, and returns how many changed. `script.set` and `script.check` use
   the document's language; `script.set` refuses a `language` that differs, naming
   `script.set_language`, rather than storing a second language. `script.list` and the file
   information report it.
5. **Pasted scripts take the document's language.** Pasted keyframes and symbols are re-tagged
   on the way in.
6. **The interface shows it where the document's settings are.** Properties › Document and
   Publish Settings have a *Script language* picker running `script.set_language`. The Actions
   panel shows the language read-only, with a hint saying where to change it: a frame is not
   where the choice is made.

## Consequences

* A document is in exactly one script language; Test Movie and export can rely on it.
* Changing the language re-tags scripts but never rewrites their text: an ActionScript 2.0
  script set to 3.0 keeps its words and is reported as not running if they aren't 3.0.
* Automation that passed `language` on `script.set` keeps working while it matches the
  document, and gets a clear refusal when it doesn't.
* ADR 0013's tier 1 note that a document-wide default language is not included is replaced by
  this decision.
