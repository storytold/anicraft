# ADR 0135: SWF and ActionScript 3.0 export

* Status: accepted (2026-11-28)
* Relates to: `docs/parity.md` (SWF row), ADR 0013 (ActionScript compatibility), ADR 0116
  (external programs via a user's own binary), ADR 0124 (automation roots),
  `docs/legal/compliance.md` §4

## Context

Users migrating from Adobe Flash / Adobe Animate who need 1-to-1 compatibility with existing
Flash tooling, pipelines and players (Adobe Flash Player, HARMAN AIR, Ruffle) cannot currently
publish a `.swf` from AniCraft. `docs/parity.md` marks SWF export `won't do`, and ADR 0013
deferred full ActionScript 3.0 compilation to its Tier 3 ("not planned"), noting that if ever
revisited, SWF export would come first because its specification is public.

Adobe published the *SWF File Format Specification* (v19) and lifted use restrictions under the
Open Screen Project in 2009 (`docs/legal/compliance.md` §4). Adobe also published the
*ActionScript Virtual Machine 2 (AVM2) Overview* (2007), which specifies the ABC (`DoABC`)
bytecode format. Both are public documents, so a clean-room implementation is possible under
`standards/clean-room.md`: all Rust code is written from those specifications alone, with
`#![forbid(unsafe_code)]`, and MUST NOT read or copy GPL/LGPL/AGPL implementations (SWFTools,
Ming, MTASC, JPEXS, and so on).

## Decision

AniCraft gains SWF v10+ (`FWS`/`CWS`) export, built in three stages:

1. **Stage 1 — full visual and timeline export.** A new L2 crate `crates/swf` writes the SWF
   container and maps the document model to standard tags: `DefineShape4` (cubic-to-quadratic
   Bézier subdivision, solid/linear/radial/focal gradients, bitmap fills, `LINESTYLE2`, and
   expanded filled outlines for dashed or variable-width strokes), `DefineSprite`,
   `DefineButton2`, `PlaceObject3` (transforms, colour effects, blend modes, filters, masks via
   `ClipDepth`, 9-slice grids), `RemoveObject2`, `FrameLabel`, `DefineMorphShape2`,
   `DefineFont3`/`DefineText2`/`DefineEditText` and outlined static text,
   `DefineBitsLossless2`/`DefineBitsJPEG2`, and `DefineSound`/`StartSound` and
   `SoundStreamHead2`/`SoundStreamBlock`. A new command `file.export_swf`
   (`crates/engine/src/cmds_file.rs`) writes through `engine::vfs`, registers its output path in
   `access::PATH_PARAMS`, and returns a structured report naming every skipped or downgraded
   feature (AGENTS.md rule 15).
2. **Stage 2 — native AVM2** (`DoABC` + `SymbolClass`) for `crates/actions::as3`'s subset,
   lowering timeline scripts to verifier-clean bytecode with zero external tools. (Own branch:
   `feat/swf-as3-avm2`.)
3. **Stage 3 — full Adobe Animate AS3 parity via an external compiler.** Emit an asset `.swc`
   and generated `.as` stubs and invoke a user-installed compiler (`mxmlc` / AIR SDK / Apache
   Royale) as a separate process with an argument list, never a shell, never bundled — the same
   pattern as `file.export_video` / ADR 0116. (Own branch: `feat/swf-as3-external`.)

This ADR records the decision and the Stage 1 slice; Stages 2 and 3 are designed here but land
in their own branches and PRs.

Key choices:

* **Crate placement.** The reusable SWF container and bit/byte primitives could live in
  `storytold/craft-libs` as `craft-swf` (AGENTS.md rule 9). It is incubated first as
  `crates/swf` (L2) and will move to `craft-libs` in a dedicated move PR (rule 8) once the
  interface is stable. `crates/swf` depends only on lower layers (`anicraft-geom`,
  `anicraft-doc`, `anicraft-text`, `anicraft-audio`, `anicraft-actions`) and `miniz_oxide`
  (already in `Cargo.lock` via `crates/engine`, `crates/xfl` and `crates/flamedia`) for the
  zlib `CWS` body.
* **Target.** SWF version 10, `CWS` (zlib) by default with an `FWS` option; `FileAttributes`
  sets `ActionScript3 = 1`. Coordinates are twips (1 px = 20 twips); `RECT` and `MATRIX` use
  the minimal signed bit-width fields of SWF v19 §1–§2.
* **Vector geometry.** Cubic Béziers subdivide adaptively into quadratic `CurvedEdgeRecord`s
  within 0.25 twip tolerance with a hard segment cap; uniform strokes become `LINESTYLE2`,
  and dashed, dotted or variable-width strokes are expanded through AniCraft's existing outline
  union (`anicraft_geom::outline`, ADR 0110) into filled shapes.
* **Symbols and the display list.** MovieClip and Graphic symbols map to `DefineSprite`, Buttons
  to `DefineButton2`; instances are placed with `PlaceObject3`. Tweens are evaluated through
  `anicraft_doc::evaluate_layer_elements` per frame; a classic tween is a `Move`, a shape tween
  a `DefineMorphShape2` where the start and end contours align, else per-frame keyframes, and a
  motion tween follows its property curves the same way.
* **Honesty.** Camera pan/zoom, layer depth, layer parenting and armature springs have no
  native SWF tag and are reported as skipped rather than silently dropped; nothing is passed
  off as lossless when it is not.

## Consequences

* `docs/parity.md`'s SWF row moves from `won't do` to a real status as Stage 1 lands; ADR 0013's
  Tier 3 note gains a pointer here.
* The workspace map in `AGENTS.md` and the `LAYERS` table in `src/architecture_tests.rs` each
  gain a `swf` (L2) row.
* `file.export_swf` works headlessly through `anicraft-cli`, `serve` and `mcp`, confined to the
  automation roots (ADR 0124); command plug-ins still cannot call `file.*` (unchanged policy).
* Purely additive: removing the command registration disables SWF export with zero impact on
  `.anicraft` files or other exporters.
