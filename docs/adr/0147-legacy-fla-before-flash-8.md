# ADR 0147: Legacy `.fla` files of other Flash versions

Date: 2026-12-24 · Status: accepted

## Context

ADR 0120 reads the compound binary `.fla` when its `Contents` starts with `3F`, which is every file
of its corpus, and refuses the rest by that byte. Flash 4 to MX 2004 wrote the same container with
other version bytes, and so did CS3 (`43`), which the guide already said opens. People still have
those files, and asked to open them (#289).

## Decision

1. **The version is a stream's, not the file's.** Every `CPic*` object starts with a base version
   and ends its common head with a kind byte, its class's own version. All objects in one stream
   share a base version, but a file's streams needn't: Flash rewrote only what changed, so a CS3
   file can hold symbols in MX 2004's layout. `crates/fla`'s `layout` maps a base version to
   what differs, the object walker takes it from the page object, and a stream that mixes two is
   refused.
2. **`Contents` has one edition.** It is always written whole, so its first byte picks the version
   bytes of all its records (`layout::Edition`). Flash 8's own path is unchanged; the other
   editions are read by `contents`, which checks each record whole before believing it.
3. **Only versions that were seen are read.** The six `Contents` versions below; any other is
   refused, by its number, so a report about it says which one it was.
4. **Flash 4 and 5's action lists become scripts that say so.** Their Normal Mode stored a list of
   typed steps, not text. The names, labels, conditions and expressions in it are the author's and
   are copied as they stand; the words around them are ours, so the script's first line says it was
   rebuilt. Leaving the lists out, as this ADR first decided, lost the author's work, against ADR
   0013's "scripts are content and are never lost". A step or value no studied file has is named in
   a comment and counted, never guessed. What each step means was checked against the SWFs published
   from the same files, but for `ifFrameLoaded` with a label, `else if` and a comment, which their
   own text explains. Of Flash 4's blocks only a single `play` or `stop` is read.
5. **8-bit text is read as Windows-1252.** Nothing in the file names its code page.

| `Contents` | Base | Product (inferred) |
|---|---|---|
| `1B` | 1 | Flash 4 |
| `20` | 1 | Flash 5 |
| `29` | 1 | Flash MX |
| `38` | 2 | Flash MX 2004 |
| `3F` | 4 | Flash 8 |
| `43` | 5 | Flash CS3 |

The product names are an inference from the files' dates and the version of the SWFs published
from them; the code depends only on the bytes. The record layouts are in the module docs of
`layout`, `archive`, `archive::older`, `shape`, `text`, `contents` and `library`.

## Evidence and provenance

- **Source.** The format was checked against private files that aren't included here, read locally
  with their owner's consent and never committed or uploaded, and the SWFs published from some of
  them (public SWF specification). The layouts were worked out from the bytes alone, starting from
  ADR 0120's grammar. No Flash or Animate was run or inspected, and no other reader's or
  decompiler's source was read.
- **Tests.** Committed tests build their documents from the grammar. `ANICRAFT_FLA_OLDER=<folder>`
  runs `tests/older_files.rs` on local files: every timeline must decode. 48,000 mutated copies of
  real files: no panic, the slowest import 0.2 s in a debug build.

## Consequences

- Every timeline of the files it was checked on decodes.
- **Still open:** scripts on buttons and movie clips, which are left out and counted; 8-bit sounds;
  MX's button and movie clip settings, Flash 4's
  texts, and CS3's shapes and texts of its own (not in any file seen: skipped and reported if they
  differ from the nearest version's); bitmap fills and filters, as in ADR 0120.
