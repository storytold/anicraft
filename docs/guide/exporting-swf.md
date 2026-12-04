# Exporting SWF movies

SWF export is planned as part of the SWF and ActionScript 3.0 export change. The steps and
options below describe the intended workflow; they are not yet available in this version of
AniCraft.

## Export a movie

1. Choose **File › Export › Export Movie (SWF)…** and choose where to save the `.swf` file.
2. Choose the SWF version and compression, and the ActionScript compilation mode. The target is
   SWF version 10 or later; compressed SWF is the default, with uncompressed output available.
3. Export, then review the compatibility report for anything that was skipped or changed.

The movie is intended for a compatible SWF player. Test the exported movie in the player you
plan to use, including its interactive parts.

## Choose an ActionScript mode

**Native** mode compiles AniCraft's supported ActionScript 3.0 frame-script subset without an
external compiler or SDK. It is intended for standard animation and supported timeline scripts,
such as stopping a timeline or responding to a button click. See
[Interactivity](interactivity.md) for the frame-script subset.

**External compiler** mode is intended for projects that need features outside that subset,
such as custom classes, packages, a Document Class, external `.as` source paths or broader
`flash.*` APIs. Install an AS3 compiler yourself, such as `mxmlc` from the HARMAN AIR SDK or
Apache Royale. Set `ANICRAFT_AS3C` to the compiler executable's location, or make `mxmlc`
available on your system PATH. AniCraft does not bundle an AS3 compiler or SDK. Select the
external mode and supply the project's source paths as needed. Compiler errors and warnings
appear in the export report.

## Read the compatibility report

Review the report after export before sharing the movie. It identifies unsupported scripts and
their locations, features that could not be represented, and any fallbacks or changes made to
the output. If a script is outside the native subset, configure an external compiler and try
again; an uncompiled script is not a fully successful export. Correct compiler diagnostics and
export again when needed.

For other ways to share your work, see [Exporting and Publish](exporting-and-publish.md).

AniCraft is not affiliated with or endorsed by Adobe. Adobe and Animate are trademarks of Adobe;
they are named here only to describe what AniCraft can work with.
