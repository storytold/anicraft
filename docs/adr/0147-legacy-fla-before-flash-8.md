# ADR 0147: Legacy `.fla` files of other Flash versions

Date: 2026-12-24 · Status: accepted

## Context

ADR 0120 reads the compound binary `.fla` when its `Contents` starts with `3F`, which is every file
of its corpus, and refuses the rest by that byte. Flash MX 2004 wrote the same container with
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
3. **Only versions that were seen are read.** Any other is refused, by its number, so a report
   about it says which one it was.

| `Contents` | Base | Product (inferred) |
|---|---|---|
| `38` | 2 | Flash MX 2004 |
| `3F` | 4 | Flash 8 |
| `43` | 5 | Flash CS3 |

The product names are an inference from the files' dates and the version of the SWFs published
from them; the code depends only on the bytes. The record layouts are in the module docs of
`layout`, `archive`, `shape`, `text`, `contents` and `library`.

## Evidence and provenance

- **Source.** The format was checked against private files that aren't included here, read locally
  with their owner's consent and never committed or uploaded, and the SWFs published from some of
  them (public SWF specification). The layouts were worked out from the bytes alone, starting from
  ADR 0120's grammar. No Flash or Animate was run or inspected, and no other reader's or
  decompiler's source was read.
- **Tests.** Committed tests build their documents from the grammar, never from a real file's bytes.

## Consequences

- Flash MX 2004 and CS3 files open as Flash 8's do.
- **Still open:** Flash MX and earlier, and symbols of theirs that a newer file kept (left out and
  reported); CS3's shapes and texts of its own (not in any file seen:
  skipped and reported if they differ from the nearest version's); filters, as in ADR 0120.
