# ADR 0150: Stroke joins: the drawing key, the selection overlay, and what stays unjoined

* Status: accepted (2027-01-01)
* Relates to: ADR 0031 (merge drawing), ADR 0046 (stroke joins), ADR 0073 (groups), ADR 0136
  (the third issue batch, which held #620 and named its conditions), ADR 0138 (fills that share
  an edge), user issue #589, pull request #620

## Context

ADR 0136 held #620 until the join was built once per evaluated frame, chained through the
shared linear builder, budgeted, and applied to the exports. That is now in `crates/doc`
(`stroke_join.rs`): one planner feeds the stage, SVG, Lottie, HTML export and Convert Lines to
Fills.

Review on Windows found three gaps and one open question:

1. The selection overlay (the stipple on a selected raw drawing) still outlined each raw piece
   on its own, so a selected corner showed two caps where the chosen Join should show.
2. A Join change while selected did not show until deselect, because the overlay never read
   the joined outline at all.
3. Blocker endpoints were gathered per layer scope. A line of another drawing on the same
   layer that ended on a corner capped it, and the open question from review asked that two
   drawings never join, whatever their endpoints.

## Decision

### The drawing key

A stroke joins only pieces of its own drawing. A drawing is a run of merged raw shapes in one
layer with nothing else between them: the evaluator sets `DisplayItem::joins` on every merged
shape that follows the one before it in its layer, and any other element ends the run. The
planner counts drawings along the display list (a new one starts wherever `joins` is false),
and the scope of every endpoint grid is the layer, clip, mask, fade group, space **and
drawing**.

Consequences:

* Each drawing gets its own endpoint grid, built from that drawing's pieces only (joinable or
  blocking). Another drawing's endpoint, even on the same layer at the same point, neither caps
  nor blocks a corner.
* Independent drawings never join: a run has to be one drawing, and its grid never sees another.
* A junction of three pieces of the same drawing still stays unjoined (exclusion A below).
* Any other element between raw pieces ends the drawing, whether or not it draws anything: an
  object, a symbol instance, or an older imported piece that is not merged. A run of merged
  shapes before that element is one drawing and still joins; the pieces after it are another
  drawing, so they neither join the run nor block its corner. Two raw lines A and B that make a
  corner, then an object, then a line C ending on the same point: A and B join, and C does not.
* Element-level joins (HTML export and Convert Lines to Fills) take the same key. In a layer's or
  group's element list, a merged shape that follows another merged shape continues its drawing,
  and any other element starts one; each drawing's endpoint grid, blockers included, is built from
  its own pieces. So the stage, HTML and Convert Lines to Fills decide every corner alike. Test:
  `a_corner_of_one_drawing_joins_across_an_object_on_stage_html_and_convert_alike`.

### The selection overlay uses the frame's joins

For each frame, the stage builds `SelectionJoins` from the display list's `stroke_joins`:

* A join whose pieces are **all** selected draws its joined outline once, at its first piece,
  with that piece's transform and stroke. The other pieces are skipped, since the joined outline
  covers them. The outline is the same one the stage draws, so corners show the chosen Join.
  In the occluder pass the joined outline stands in for the first piece's own path, and the
  covered pieces hide nothing. So a lower selected line is hidden where the corner's second leg
  lies, as the stage draws it; a later piece of the same selected corner does not remove the
  stipple from the joined outline; and unselected artwork above the corner still hides what it
  covers.
* A join with an unselected piece keeps each selected piece's own outline. Nothing unselected is
  stippled. This is a known gap (exclusion E below).
* Joins that are not opaque solid uniform strokes have no record and keep their caps, exactly as
  on the stage.

The map is built in one pass over the joins (linear in the pieces they cover) and rebuilt every
frame. There is no outline cache, so nothing can go stale: a Join change is a command that
changes the session's state, the display list is cached per state, frame and scene, and
undo/redo is the same. The overlay therefore follows a Join change or undo at once, and switching
frame or scene shows that frame's joins.

### Exports and headless evaluation

Stage, selection overlay, SVG and PNG read the frame's `stroke_joins`. HTML export and Convert
Lines to Fills call the element planner, which applies the same drawing key, so all of them agree
on which corners join. Lottie is import-only (ADR 0146) and has no corner join of its own. The
headless CLI and MCP evaluate the same display list, so their results change only in the selection
overlay, which they do not draw, and in the drawing key (a corner that another drawing capped
before now joins, in every export).

## Bounded exclusions

These stay as they are. Each is a known limit, not a failure, and none is fixed here.

A. **Three-way junctions of one drawing stay unjoined.** A corner where a third piece of the
   same drawing meets the corner's endpoint has no well-defined join, so each piece keeps its
   cap. Test: `raw_stroke_join_skips_semi_transparent_and_three_way_corners`.

B. **Translucent strokes stay unjoined.** Overlapping translucent strokes composite (their darkness
   builds up where they meet), and a joined outline would fill a corner once and lose that
   buildup. Non-opaque runs still block corners of the opaque drawing around them. Test:
   the same semi-transparent case.

C. **Budget.** Joins are capped at `MAX_JOIN_EDGES` (50,000) edges per evaluated frame; past it,
   the remaining runs keep their caps. Grids read at most `MAX_GRID_STEPS_PER_EDGE` path commands
   per edge, and a drawing whose grid does not fit gets none (a partial grid could miss a
   junction's third end). Chaining is linear: the 10,000-edge test asserts its counted work stays
   within a constant multiple of the edges. Tests: `raw_stroke_join_chains_ten_thousand_edges_in_linear_work`,
   `raw_stroke_join_stops_past_edge_cap`, `raw_stroke_join_leaves_a_corner_unjoined_when_its_blockers_are_too_big_to_index`.

D. **Once per evaluated frame.** The join is planned once when the frame is evaluated and
   recorded on the display list. Renderers, exporters and the overlay read that record; none of
   them re-plans. A frame is re-planned only when the document, frame or scene changes.

F. **Occluders of unselected corners stay raw (selection overlay).** The joined outline replaces
   a raw first piece in the occluder pass only for a join whose pieces are all selected. A join
   with an unselected piece keeps its raw pieces as artwork, so a lower selected line under that
   corner's miter tip can show where the stage draws the tip. The stage's own output is unchanged.
   Covering unselected corners too would be a change to every overlay, so it is a follow-up.

E. **Partial selection keeps caps (selection overlay).** Selecting some pieces of a drawing
   shows each selected piece's own outline, so its corner keeps caps on the overlay. Showing the
   joined corner for a partial selection would need the overlay to clip the joined outline to
   the selected pieces; that is a follow-up, not part of this decision.

## Consequences

* The overlay reads `stroke_joins`, so it is the one place that has to follow the planner's
  rules. Its tests (`join_selection_tests` in `src/stage.rs`) check relations on the outline
  (covered, not covered), not exact coordinates.
* Drawings separated by any other element no longer block each other's corners. A corner drawn
  next to another drawing's endpoint now joins where it used to show caps.
* Follow-ups, separate from this ADR: the partial-selection overlay (E), the occluders of unselected
  corners (F), and three-way and translucent corners as a design of their own (A, B).
