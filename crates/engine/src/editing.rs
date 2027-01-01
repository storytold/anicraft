//! Editing a symbol's timeline in place (ADR 0045), as Animate's double-click on an instance does.
//!
//! The session keeps a stack of open symbols. While one is open, every command works on its
//! timeline instead of the scene's ([`Session::timeline`]): its layers are the active layers, the
//! playhead is its playhead, and positions are in its own space. So drawing, merge drawing (ADR
//! 0031), the Selection tool (ADR 0041) and Subselection (ADR 0042) behave inside a symbol exactly
//! as on the stage: they are the same commands on another timeline. Which symbol is open is view
//! state, but undo snapshots keep it, so an undo goes back to where its change was made.
//!
//! The stage draws [`Session::stage_picture`]: the open symbol where its instance stands, over the
//! timelines it sits in, dimmed.

use crate::history::StateId;
use crate::params::*;
use crate::{CommandSpec, EngineError, Result, Selection, Session};
use anicraft_doc::{ColorEffect, Document, Element, ElementId, ElementKind, Keyframe, Layer, LayerId, LayerKind, LoopMode, Shape, Stroke, Symbol, SymbolId, SymbolKind, Timeline};
use anicraft_geom::raw::{self as rawgeom, Cubic, Seg, Sub};
use anicraft_geom::walk::cubic_point;
use anicraft_geom::{Affine, FillRule, Path, PathCmd, Rect, Vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, shortcut, params, mutates, run| CommandSpec { id, label, menu, shortcut, params, mutates, run };
    vec![
        c(
            "symbol.edit",
            "Edit Symbols",
            "Edit",
            Some("Ctrl+E"),
            "{id?: instance element id, symbol?: library symbol id} opens a symbol's timeline for editing: the instance `id` (default: the selected instance) in place, or a Library symbol at the stage's centre. A group (ADR 0073) or a drawing object (ADR 0080) opens in place the same way: inside, its raw shapes merge only with each other, and a drawing object closes as one object again (a group of its pieces when an edit left several). Every command then works inside it. With nothing to open while a symbol is open, goes back to the document (Animate's Ctrl+E)",
            false,
            edit as crate::RunFn,
        ),
        c("symbol.exit", "Edit Document", "Edit", None, "{all?: bool} closes the open symbol (default: one level; all: back to the scene), selecting the instance it was opened from", false, exit),
    ]
}

/// Most symbols open inside each other at once.
const MAX_LEVELS: usize = 32;
/// How much the artwork around an open symbol shows (Animate dims it).
const DIM: f32 = 0.35;

/// What a level of the editing stack has open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opened {
    /// A symbol's timeline (ADR 0045).
    Symbol(SymbolId),
    /// A group's members (ADR 0073): the group is [`EditLevel::instance`] on the timeline below,
    /// on the keyframe at [`EditLevel::frame`].
    Group,
    /// A drawing object opened in place (ADR 0080): while it is open it is a group of its raw
    /// shapes (fill below and stroke above when it has both), as [`Opened::Group`]; closing it
    /// makes it one drawing object again when one shape, or a fill with a matching outline
    /// stroke, is left (a group of its pieces otherwise, as Combine Objects' Union).
    Drawing,
}

impl Opened {
    /// Whether this level opens a group's members (a group, or a drawing object being edited).
    pub fn is_group(self) -> bool {
        matches!(self, Opened::Group | Opened::Drawing)
    }
}

/// A symbol or group open for editing, and what to go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct EditLevel {
    pub open: Opened,
    /// The instance it was opened from, on the timeline below (none: from the Library).
    pub instance: Option<(LayerId, ElementId)>,
    /// Stage space from the symbol's space: where the instance stands (through every level).
    pub transform: Affine,
    /// The timeline below as it was: its active layer, playhead and selection.
    pub layer: LayerId,
    pub frame: u32,
    pub selection: Selection,
    /// A drawing object opened in place (ADR 0080): the document and state from before it was
    /// opened, and the state right after, so closing it without an edit puts both back.
    pub back: Option<Arc<(Document, StateId, StateId)>>,
}

impl EditLevel {
    /// The symbol this level has open (`None` for a group).
    pub fn symbol(&self) -> Option<SymbolId> {
        match self.open {
            Opened::Symbol(id) => Some(id),
            Opened::Group | Opened::Drawing => None,
        }
    }
}

/// The members of the group level `l` opens, on timeline `below`.
fn group_in<'a>(below: &'a Timeline, l: &EditLevel) -> Option<&'a Timeline> {
    let (layer, id) = l.instance?;
    let k = below.layer(layer)?.keyframe_at(l.frame)?;
    match &k.elements.iter().find(|e| e.id == id)?.kind {
        ElementKind::Group { members } => Some(members),
        _ => None,
    }
}

/// [`group_in`], copy-on-write.
fn group_in_mut<'a>(below: &'a mut Timeline, l: &EditLevel) -> Option<&'a mut Timeline> {
    let (layer, id) = l.instance?;
    let layer = below.layer_mut(layer)?;
    let k = layer.keyframe_index_at(l.frame)?;
    let el = layer.keyframe_mut(k)?.elements_mut_where(|e| e == id).into_iter().next()?;
    match &mut el.kind {
        ElementKind::Group { members } => Some(members),
        _ => None,
    }
}

/// How many levels of `editing`, from the outermost, still open something, and the timeline the
/// last of them opens.
fn walk<'a>(doc: &'a Document, scene: usize, editing: &[EditLevel]) -> (usize, &'a Timeline) {
    let mut tl = doc.timeline(scene);
    for (i, l) in editing.iter().enumerate() {
        let next = match l.open {
            Opened::Symbol(id) => doc.symbol(id).map(|s| &s.timeline),
            Opened::Group | Opened::Drawing => group_in(tl, l),
        };
        match next {
            Some(t) => tl = t,
            None => return (i, tl),
        }
    }
    (editing.len(), tl)
}

/// The timeline being edited: the open symbol's or group's, else the scene's.
pub(crate) fn edited<'a>(doc: &'a Document, scene: usize, editing: &[EditLevel]) -> &'a Timeline {
    walk(doc, scene, editing).1
}

/// [`edited`] ([`Session::timeline`]), copy-on-write. Takes the fields, so a caller can keep using
/// the session's others. Fails only when an open group is gone, which [`Session::fix_editing`]
/// never leaves for long.
pub(crate) fn edited_mut<'a>(doc: &'a mut Document, scene: usize, editing: &[EditLevel]) -> Result<&'a mut Timeline> {
    let (valid, _) = walk(doc, scene, editing);
    let levels = editing.get(..valid).unwrap_or_default();
    // From the innermost open symbol (or the scene), through the groups opened inside it.
    let base = levels.iter().rposition(|l| matches!(l.open, Opened::Symbol(_)));
    let open = base.and_then(|b| levels.get(b)).and_then(EditLevel::symbol).and_then(|id| doc.library.iter().position(|s| s.id == id));
    let groups = levels.get(base.map_or(0, |b| b + 1)..).unwrap_or_default();
    // (Borrowed only on the branch that returns it.)
    let mut tl = match open {
        Some(i) if i < doc.library.len() => &mut Arc::make_mut(&mut doc.library[i]).timeline,
        _ => doc.timeline_mut(scene),
    };
    for l in groups {
        tl = group_in_mut(tl, l).ok_or_else(|| EngineError::State("the group open for editing is gone".into()))?;
    }
    Ok(tl)
}

/// How the stage shows the open symbol: its space on the stage is `translate(origin) ·
/// scale(scale)`. `in_place` when that is exactly where its instance stands, so the artwork
/// around it shows too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditView {
    pub origin: Vec2,
    pub scale: f32,
    pub in_place: bool,
}

/// What the stage draws: a document, the movie frame of it to render, and a state id for caching
/// the picture (equal ids, equal pictures).
#[derive(Clone)]
pub struct StagePicture {
    pub doc: Document,
    pub frame: u32,
    pub state: StateId,
    /// The open symbol in front, when one is open: onion skin and Edit Multiple Frames compose
    /// its own frames (ADR 0051).
    pub front: Option<Arc<Front>>,
}

/// The open symbol in a [`StagePicture`]: the picture's top layer `layer` shows `timeline` at its
/// `frame`, placed by `at`. With onion skin on, that layer is drawn instead as the timeline's
/// frames composed by [`crate::onion::compose_timeline`], placed the same way.
#[derive(Clone, Debug)]
pub struct Front {
    pub layer: LayerId,
    pub timeline: Timeline,
    pub frame: u32,
    pub at: Affine,
    /// The timeline the symbol was opened from, when it shows around it (in place): with onion
    /// skin on, its frames around its own playhead show dimmed too (ADR 0061).
    pub parent: Option<Around>,
}

/// A timeline drawn dimmed around an open symbol: the picture's layer `layer` shows `timeline`
/// (without the instance that was opened) at its `frame`, placed by `at`, at opacity `dim`.
#[derive(Clone, Debug)]
pub struct Around {
    pub layer: LayerId,
    pub timeline: Timeline,
    pub frame: u32,
    pub at: Affine,
    pub dim: f32,
}

impl Session {
    /// The timeline being edited: the open symbol's (ADR 0045), else the scene's.
    pub fn timeline(&self) -> &Timeline {
        edited(&self.doc, self.scene, &self.editing)
    }

    /// The symbol open for editing, if any (`None` on the stage and while a group is open).
    pub fn editing_symbol(&self) -> Option<SymbolId> {
        self.editing.last().and_then(EditLevel::symbol)
    }

    /// Whether a group is open for editing (ADR 0073).
    pub fn editing_group(&self) -> bool {
        self.editing.last().is_some_and(|l| l.open.is_group())
    }

    /// Whether a drawing object is open for editing (ADR 0080).
    pub fn editing_drawing(&self) -> bool {
        self.editing.last().is_some_and(|l| l.open == Opened::Drawing)
    }

    /// Closes levels whose symbol or group is gone (an undo, a Library deletion, an ungroup),
    /// from the first such.
    pub(crate) fn fix_editing(&mut self) {
        let (valid, _) = walk(&self.doc, self.scene, &self.editing);
        while self.editing.len() > valid {
            self.exit_level();
        }
    }

    fn enter_level(&mut self, open: Opened, instance: Option<(LayerId, ElementId)>, transform: Affine, frame: u32) {
        self.editing.push(EditLevel { open, instance, transform, layer: self.layer, frame: self.frame, selection: std::mem::take(&mut self.selection), back: None });
        // The top layer inside, at the frame the instance shows.
        self.layer = self.timeline().layers.first().map_or(LayerId(0), |l| l.id);
        self.frame = frame.min(self.timeline().frame_count().saturating_sub(1));
        self.revision += 1;
        self.dl_cache.replace(None);
    }

    /// Closes the open symbol; the instance it was opened from is selected again. False when
    /// none is open.
    pub(crate) fn exit_level(&mut self) -> bool {
        let Some(l) = self.editing.pop() else { return false };
        let gone = l.open == Opened::Drawing && self.close_drawing(&l);
        self.layer = l.layer;
        self.frame = l.frame;
        self.selection = match l.instance {
            Some(_) if gone => Selection::default(),
            Some((layer, id)) => Selection::only(layer, [id]),
            None => l.selection,
        };
        self.revision += 1;
        self.dl_cache.replace(None);
        true
    }

    /// Closes every open symbol (scene changes, opening a document).
    pub(crate) fn exit_all(&mut self) {
        while self.exit_level() {}
    }

    /// How the stage shows the open symbol, `None` on the stage itself. In place when its
    /// instance is only moved and scaled evenly (the editor's view can follow that exactly);
    /// otherwise upright and at full size, with its registration point where the instance's is.
    pub fn edit_view(&self) -> Option<EditView> {
        let l = self.editing.last()?;
        let [a, b, c, d, e, f] = l.transform.m;
        let origin = Vec2::new(e, f);
        let even = b.abs() < 1e-5 && c.abs() < 1e-5 && a > 1e-4 && (a - d).abs() <= 1e-4 * a.max(1.0);
        let in_place = even && self.editing.iter().all(|l| l.instance.is_some());
        Some(if in_place { EditView { origin, scale: a, in_place } } else { EditView { origin, scale: 1.0, in_place: false } })
    }

    /// What the stage draws (ADR 0045): the document at the playhead; while a symbol is open, its
    /// timeline at its playhead where its instance stands, over the timelines it sits in dimmed.
    pub fn stage_picture(&self) -> Arc<StagePicture> {
        let Some(view) = self.edit_view() else {
            // The stage picture is a movie frame (`stage_start + frame`), and a playhead moved
            // past the scene's last frame would otherwise land in the next scene (#305): the
            // editor shows the active scene alone, at its last frame.
            let scene = self.scene.min(self.doc.scenes.len().saturating_sub(1));
            let last = self.doc.timeline(scene).frame_count().saturating_sub(1);
            let frame = self.doc.scene_start(scene).saturating_add(self.frame.min(last));
            let Some(preview) = self.paint_preview else {
                return Arc::new(StagePicture { doc: self.doc.clone(), frame, state: self.state, front: None });
            };
            // A swatch under the pointer (#436): this picture alone, keyed apart from the
            // document's states (counted up from 1) and the same for the same preview.
            let mut doc = self.doc.clone();
            self.apply_paint_preview(&mut doc, preview);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.state.hash(&mut h);
            preview.hash_into(&mut h);
            return Arc::new(StagePicture { doc, frame, state: h.finish() | 1 << 63, front: None });
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.state, self.scene, self.frame).hash(&mut h);
        for l in &self.editing {
            (l.open, l.instance, l.frame, l.transform.m.map(f32::to_bits)).hash(&mut h);
        }
        let hit = self.hit_overlay();
        hit.map(|(c, a)| [c.r, c.g, c.b, c.a, a].map(f32::to_bits)).hash(&mut h);
        if let Some(p) = self.paint_preview {
            p.hash_into(&mut h);
        }
        let key = h.finish();
        if let Some((k, pic)) = &*self.picture_cache.borrow()
            && *k == key
        {
            return pic.clone();
        }
        // The document as the stage shows it: with the swatch under the pointer (#436).
        let base = match self.paint_preview {
            Some(p) => {
                let mut d = self.doc.clone();
                self.apply_paint_preview(&mut d, p);
                std::borrow::Cow::Owned(d)
            }
            None => std::borrow::Cow::Borrowed(&self.doc),
        };
        let mut doc = base.as_ref().clone();
        let mut tl = Timeline::default();
        // The open symbol, in front.
        // The open symbol, in front.
        let at = Affine::translate(view.origin.x, view.origin.y).mul(&Affine::scale(view.scale, view.scale));
        let open = edited(&base, self.scene, &self.editing).clone();
        // A button's hit area over the state being edited, translucent (ADR 0057).
        if let Some((tint, alpha)) = hit {
            let frame = anicraft_doc::player::hit_frame(open.frame_count());
            tl.layers.push(placed(&mut doc, hit_timeline(&open), at, frame, ColorEffect::Advanced(hit_tint(tint, alpha))));
        }
        let layer = placed(&mut doc, open.clone(), at, self.frame, ColorEffect::default());
        let mut front = Front { layer: layer.id, timeline: open, frame: self.frame, at, parent: None };
        tl.layers.push(layer);
        // Around it, dimmed: each timeline below, without the instance opened from it.
        if view.in_place {
            for (i, l) in self.editing.iter().enumerate().rev() {
                let parent = i.checked_sub(1).and_then(|j| self.editing.get(j));
                let below = edited(&base, self.scene, self.editing.get(..i).unwrap_or_default()).clone();
                let xf = parent.map_or(Affine::IDENTITY, |p| p.transform);
                let around = without(below, l.instance);
                let layer = placed(&mut doc, around.clone(), xf, l.frame, ColorEffect::opacity(DIM));
                // The timeline right under the open symbol is the one onion skin shows around it.
                if front.parent.is_none() {
                    front.parent = Some(Around { layer: layer.id, timeline: around, frame: l.frame, at: xf, dim: DIM });
                }
                tl.layers.push(layer);
            }
        }
        let front = Arc::new(front);
        *doc.timeline_mut(self.scene) = tl;
        // Apart from document states (counted up from 1), and the same for the same picture.
        let pic = Arc::new(StagePicture { frame: doc.scene_start(self.scene), doc, state: key | 1 << 63, front: Some(front) });
        self.picture_cache.replace(Some((key, pic.clone())));
        pic
    }
}

impl Session {
    /// The tint and opacity the stage draws the open button's hit area in (ADR 0057): while a
    /// button is open and its playhead is on another frame than the one that answers the
    /// pointer (the Hit frame, or Up when it has none), and [`Session::hit_area`] is set.
    pub fn hit_overlay(&self) -> Option<(anicraft_doc::Rgba, f32)> {
        let (tint, alpha) = self.hit_area?;
        let sym = self.editing_symbol().and_then(|id| self.doc.symbol(id))?;
        let frame = anicraft_doc::player::hit_frame(sym.timeline.frame_count());
        (sym.kind == SymbolKind::Button && self.frame != frame && alpha.is_finite() && alpha > 0.0).then_some((tint, alpha.min(1.0)))
    }
}

/// What answers the pointer on a button with timeline `tl`, as a timeline to draw (the hit test's
/// rules, `doc::player::hit_area`): mask layers go and what they masked is whole again, guide
/// layers are hidden (they still steer what follows them).
fn hit_timeline(tl: &Timeline) -> Timeline {
    let masks: Vec<LayerId> = tl.layers.iter().filter(|l| l.kind == LayerKind::Mask).map(|l| l.id).collect();
    let layers = tl
        .layers
        .iter()
        .filter(|l| l.kind != LayerKind::Mask)
        .map(|l| {
            if l.kind != LayerKind::Guide && !l.parent.is_some_and(|p| masks.contains(&p)) {
                return l.clone();
            }
            let mut l = (**l).clone();
            if l.kind == LayerKind::Guide {
                l.visible = false;
            }
            if l.parent.is_some_and(|p| masks.contains(&p)) {
                l.parent = None;
            }
            Arc::new(l)
        })
        .collect();
    Timeline { layers }
}

/// A layer holding `timeline` as a graphic symbol's instance at `transform`, showing its `frame`
/// with colour effect `color` (a symbol added to `doc`, which is only drawn).
fn placed(doc: &mut Document, timeline: Timeline, transform: Affine, frame: u32, color: ColorEffect) -> Arc<Layer> {
    let symbol = SymbolId(doc.alloc_id());
    doc.library.push(Arc::new(Symbol { id: symbol, name: String::new(), kind: SymbolKind::Graphic, linkage: None, scale_grid_kept: None, scale_grid: None, timeline }));
    let mut k = Keyframe::new(0, 1);
    k.elements.push(Arc::new(Element {
        id: ElementId(doc.alloc_id()),
        name: String::new(),
        transform,
        color,
        kind: ElementKind::Symbol { symbol, loop_mode: LoopMode::SingleFrame, first_frame: frame, blend: Default::default(), filters: Vec::new(), events: Vec::new(), pivot: None },
    }));
    let mut layer = Layer::new(LayerId(doc.alloc_id()), "");
    layer.keyframes.push(Arc::new(k));
    Arc::new(layer)
}

impl Session {
    /// Opens the drawing object `id` on `layer` in place (ADR 0080): when it has both a fill and
    /// a stroke, it becomes a group of two raw shapes with the same path, fill rule and identity
    /// transform (the fill below, the stroke above), so either can be selected on its own; with
    /// only one of them, a group of one raw shape. Each raw shape carries the object's colour
    /// effect instead of the group, because [`Session::stage_picture`] draws the open group's
    /// timeline without the group's own colour effect, and consecutive raw shapes at the same
    /// alpha still composite together in one fade run (`eval.rs`), so opening changes no pixel.
    /// The picture doesn't change, so this is no undo step; [`Session::close_drawing`] turns it
    /// back.
    fn open_drawing(&mut self, layer: LayerId, id: ElementId) -> Result<()> {
        let frame = self.frame;
        let both = edited(&self.doc, self.scene, &self.editing)
            .layer(layer)
            .and_then(|l| l.keyframe_at(frame))
            .and_then(|kf| kf.elements.iter().find(|e| e.id == id))
            .is_some_and(|el| matches!(&el.kind, ElementKind::Shape(sh) if sh.fill.is_some() && sh.stroke.is_some()));
        let inner = ElementId(self.doc.alloc_id());
        let stroke_id = both.then(|| ElementId(self.doc.alloc_id()));
        let inner_layer = LayerId(self.doc.alloc_id());
        let tl = edited_mut(&mut self.doc, self.scene, &self.editing)?;
        let l = tl.layer_mut(layer).ok_or_else(|| EngineError::State("that drawing object's layer is gone".into()))?;
        let k = l.keyframe_index_at(frame).ok_or_else(|| EngineError::State("no keyframe here".into()))?;
        let kf = l.keyframe_mut(k).ok_or_else(|| EngineError::State("no keyframe here".into()))?;
        let at = kf.elements.iter().position(|e| e.id == id).ok_or_else(|| EngineError::State("that drawing object is not on this keyframe".into()))?;
        let Some(el) = kf.elements.get(at).cloned() else { return Err(EngineError::State("that drawing object is not on this keyframe".into())) };
        let ElementKind::Shape(sh) = &el.kind else { return Err(EngineError::State("that is not a drawing object".into())) };
        let pieces = if let (Some(stroke_id), Some(fill), Some(stroke)) = (stroke_id, sh.fill.clone(), sh.stroke.clone()) {
            // Split pieces carry no primitive data: a fill-only or stroke-only piece must not
            // carry parameters that would redraw it wrongly if the other half is later removed.
            let fill_el = Element {
                id: inner,
                name: String::new(),
                transform: Affine::IDENTITY,
                color: el.color,
                kind: ElementKind::Shape(Shape { path: sh.path.clone(), fill: Some(fill), stroke: None, fill_rule: sh.fill_rule, merge: true, warp: None, primitive: None }),
            };
            let stroke_el = Element {
                id: stroke_id,
                name: String::new(),
                transform: Affine::IDENTITY,
                color: el.color,
                kind: ElementKind::Shape(Shape { path: sh.path.clone(), fill: None, stroke: Some(stroke), fill_rule: sh.fill_rule, merge: true, warp: None, primitive: None }),
            };
            vec![Arc::new(fill_el), Arc::new(stroke_el)]
        } else {
            let shape = Element { id: inner, name: String::new(), transform: Affine::IDENTITY, color: el.color, kind: ElementKind::Shape(Shape { merge: true, ..sh.clone() }) };
            vec![Arc::new(shape)]
        };
        let group = Element { id, name: el.name.clone(), transform: el.transform, color: ColorEffect::None, kind: ElementKind::group(inner_layer, pieces) };
        if let Some(slot) = kf.elements.get_mut(at) {
            *slot = Arc::new(group);
        }
        Ok(())
    }

    /// Closes a drawing object opened in place (level `l`, just taken off the stack): one shape
    /// left inside, or one fill-only shape directly below a matching stroke outline, becomes one
    /// drawing object again, exactly as it shows (its id, name and place); nothing left, and it
    /// is gone; several, and they stay a group of raw shapes (what Combine Objects' Union makes
    /// of shapes of several colours). Opening and closing it without an edit leaves the document
    /// as it was, state and all. True when it is gone.
    fn close_drawing(&mut self, l: &EditLevel) -> bool {
        // Nothing changed since it was opened: the document goes back exactly as it was.
        if let Some(back) = &l.back
            && back.2 == self.state
        {
            self.doc = back.0.clone();
            self.state = back.1;
            self.dl_cache.replace(None);
            return false;
        }
        let Some((layer, id)) = l.instance else { return false };
        let below = self.editing.clone();
        let original_primitive = l.back.as_ref().and_then(|back| {
            let tl = edited(&back.0, self.scene, &below);
            let el = tl.layer(layer)?.keyframe_at(l.frame)?.elements.iter().find(|e| e.id == id)?;
            match &el.kind {
                ElementKind::Shape(sh) => sh.live_primitive(),
                _ => None,
            }
        });
        let Ok(tl) = edited_mut(&mut self.doc, self.scene, &below) else { return false };
        let Some(lay) = tl.layer_mut(layer) else { return false };
        let Some(k) = lay.keyframe_index_at(l.frame) else { return false };
        let Some(kf) = lay.keyframe_mut(k) else { return false };
        let Some(at) = kf.elements.iter().position(|e| e.id == id) else { return false };
        let Some(group) = kf.elements.get(at).cloned() else { return false };
        let ElementKind::Group { members } = &group.kind else { return false };
        let mut gone = false;
        if let [only_layer] = members.layers.as_slice() {
            let inside = only_layer.keyframe_at(0).map_or(&[][..], |k| k.elements.as_slice());
            match inside {
                [] => {
                    kf.elements.remove(at);
                    gone = true;
                }
                [only] => {
                    if let (ElementKind::Shape(sh), Some(color)) = (&only.kind, combine_color(group.color, only.color)) {
                        let transform = group.transform.mul(&only.transform);
                        if transform.is_finite() {
                            let object = Element { id, name: group.name.clone(), transform, color, kind: ElementKind::Shape(Shape { merge: false, ..sh.clone() }) };
                            if let Some(slot) = kf.elements.get_mut(at) {
                                *slot = Arc::new(object);
                            }
                        }
                    }
                }
                [fill_el, stroke_els @ ..] => {
                    if let Some(object) = recombine_fill_and_stroke(&group, fill_el, stroke_els, original_primitive)
                        && let Some(slot) = kf.elements.get_mut(at)
                    {
                        *slot = Arc::new(object);
                    }
                }
            }
        }
        self.state = crate::history::fresh_state();
        self.dl_cache.replace(None);
        gone
    }
}

/// Two colour effects only nest as one when one of them is none.
fn combine_color(outer: ColorEffect, inner: ColorEffect) -> Option<ColorEffect> {
    match (outer, inner) {
        (c, ColorEffect::None) | (ColorEffect::None, c) => Some(c),
        _ => None,
    }
}

/// Tolerance for comparing a fill's outline against a stroke's in the group's space: in the
/// order of `planar::SNAP` (0.2), absorbing merge snapping and float rounding without merging
/// shapes that were moved apart.
const OUTLINE_TOL: f32 = 1.5 * anicraft_geom::planar::SNAP;
/// Most path commands compared when recombining an opened drawing object (matches
/// `planar::MAX_SEGMENTS`).
const MAX_OUTLINE_CMDS: usize = anicraft_geom::planar::MAX_SEGMENTS;
/// Most candidate segment comparisons across one [`same_outline`] call (guards against
/// pathological inputs with many distinct subpaths sharing a bounding-box corner).
const MAX_OUTLINE_WORK: usize = MAX_OUTLINE_CMDS * 4;
/// Most candidate start points tried on a closed loop (handles self-intersections without
/// quadratic work).
const MAX_LOOP_STARTS: usize = 4;

fn path_is_finite(p: &Path) -> bool {
    p.cmds.iter().all(|c| match *c {
        PathCmd::MoveTo(a) | PathCmd::LineTo(a) => a.is_finite(),
        PathCmd::QuadTo(a, b) => a.is_finite() && b.is_finite(),
        PathCmd::CubicTo(a, b, d) => a.is_finite() && b.is_finite() && d.is_finite(),
        PathCmd::Close => true,
    })
}

/// Recombines one fill-only shape directly below one stroke-only shape (or several stroke runs of
/// one plain style that `draw.drop` split at sharp corners) back into one drawing object when the
/// stroke runs along the whole outline of the fill. Returns `None` whenever in doubt so the
/// caller leaves the group of pieces untouched and never loses artwork.
fn recombine_fill_and_stroke(group: &Element, fill_el: &Element, stroke_els: &[Arc<Element>], original_primitive: Option<anicraft_doc::primitive::Primitive>) -> Option<Element> {
    let ElementKind::Shape(fill_sh) = &fill_el.kind else { return None };
    let fill_paint = fill_sh.fill.as_ref()?;
    if fill_sh.stroke.is_some() || fill_sh.warp.is_some() || !fill_el.transform.is_finite() {
        return None;
    }
    let color = combine_color(group.color, fill_el.color)?;
    let mut total_cmds = fill_sh.path.cmds.len();
    for s in stroke_els {
        let ElementKind::Shape(st_sh) = &s.kind else { return None };
        if st_sh.fill.is_some() || st_sh.stroke.is_none() || st_sh.warp.is_some() || !s.transform.is_finite() || s.color != fill_el.color {
            return None;
        }
        total_cmds = total_cmds.saturating_add(st_sh.path.cmds.len());
        if total_cmds > MAX_OUTLINE_CMDS {
            return None;
        }
    }
    if total_cmds == 0 {
        return None;
    }
    let fill_path_g = fill_sh.path.transformed(&fill_el.transform);
    let finish = |local_xf: &Affine, path: Arc<Path>, fill: anicraft_doc::Paint, stroke: Stroke| -> Option<Element> {
        let transform = group.transform.mul(local_xf);
        if !transform.is_finite() {
            return None;
        }
        let primitive = original_primitive.filter(|p| p.draws(&path));
        Some(Element {
            id: group.id,
            name: group.name.clone(),
            transform,
            color,
            kind: ElementKind::Shape(Shape { path, fill: Some(fill), stroke: Some(stroke), fill_rule: fill_sh.fill_rule, merge: false, warp: None, primitive }),
        })
    };

    if let [stroke_el] = stroke_els {
        let ElementKind::Shape(stroke_sh) = &stroke_el.kind else { return None };
        let st = stroke_sh.stroke.as_ref()?;
        let stroke_path_g = stroke_sh.path.transformed(&stroke_el.transform);
        let matched = same_outline(&fill_path_g, &stroke_path_g, OUTLINE_TOL)?;
        // Keep the stroke's own path and local space when it has a width profile or dash pattern,
        // as both run along that path; check that its loop directions preserve a non-zero fill.
        if st.profile.is_some() || st.style.dash.is_some() {
            if fill_sh.fill_rule == FillRule::NonZero && !matched.consistent_winding {
                return None;
            }
            let paint = if fill_el.transform == stroke_el.transform {
                fill_paint.clone()
            } else {
                let to_stroke = stroke_el.transform.inverse()?.mul(&fill_el.transform);
                if !to_stroke.is_finite() {
                    return None;
                }
                fill_paint.transformed(&to_stroke)
            };
            return finish(&stroke_el.transform, stroke_sh.path.clone(), paint, st.clone());
        }
        let stroke = if fill_el.transform == stroke_el.transform {
            st.clone()
        } else {
            let (sf, ss) = (fill_el.transform.mean_scale(), stroke_el.transform.mean_scale());
            if !(sf.is_finite() && sf > 1e-6 && ss.is_finite() && ss > 1e-6) {
                return None;
            }
            let ratio = ss / sf;
            if (ratio - 1.0).abs() <= 1e-5 { st.clone() } else { st.scaled(ratio) }
        };
        return finish(&fill_el.transform, fill_sh.path.clone(), fill_paint.clone(), stroke);
    }

    // Multiple stroke runs (such as `draw.drop` splitting a rectangle's outline at sharp corners):
    // chain them only when all runs share one plain stroke style (no width profile or dash
    // pattern, which would change when chained) and chain into the exact outline of the fill.
    let first_el = stroke_els.first()?;
    let ElementKind::Shape(first_sh) = &first_el.kind else { return None };
    let first_st = first_sh.stroke.as_ref()?;
    let s0 = first_el.transform.mean_scale();
    if first_st.profile.is_some() || first_st.style.dash.is_some() || !(first_st.width.is_finite() && s0.is_finite() && s0 > 1e-6) {
        return None;
    }
    let ref_st = first_st.scaled(s0);
    if !ref_st.width.is_finite() {
        return None;
    }
    let mut combined = Path::default();
    for el in stroke_els {
        let ElementKind::Shape(sh) = &el.kind else { return None };
        let st = sh.stroke.as_ref()?;
        let si = el.transform.mean_scale();
        let w = st.width * si;
        if st.profile.is_some()
            || st.style.dash.is_some()
            || st.color != ref_st.color
            || st.style != ref_st.style
            || !(w.is_finite() && si.is_finite() && si > 1e-6)
            || (w - ref_st.width).abs() > 1e-3 * ref_st.width.max(1.0)
        {
            return None;
        }
        let transformed = sh.path.transformed(&el.transform);
        if !path_is_finite(&transformed) {
            return None;
        }
        combined.cmds.extend(transformed.cmds);
    }
    let chained = anicraft_geom::morph::chain(&combined, anicraft_geom::planar::SNAP);
    same_outline(&fill_path_g, &chained, OUTLINE_TOL)?;
    let sf = fill_el.transform.mean_scale();
    if !(sf.is_finite() && sf > 1e-6) {
        return None;
    }
    let stroke: Stroke = if (sf - 1.0).abs() <= 1e-5 { ref_st } else { ref_st.scaled(1.0 / sf) };
    finish(&fill_el.transform, fill_sh.path.clone(), fill_paint.clone(), stroke)
}

/// Result of comparing a fill's outline against a stroke's outline.
struct OutlineMatch {
    /// True when every matched closed loop runs in the same relative direction (all forward or
    /// all reversed), or there is at most one closed loop: then swapping the fill onto the
    /// stroke's path preserves a `FillRule::NonZero` fill.
    consistent_winding: bool,
}

/// Whether `a` and `b` trace the exact same outline (within `tol`), segment by segment, allowing
/// different loop order, different start points on closed loops, reversed loops and split or
/// joined segments.
fn same_outline(a: &Path, b: &Path, tol: f32) -> Option<OutlineMatch> {
    let subs_a = clean_subpaths(a)?;
    let subs_b = clean_subpaths(b)?;
    if subs_a.is_empty() || subs_a.len() != subs_b.len() {
        return None;
    }
    let bounds_b: Vec<Rect> = subs_b.iter().map(sub_exact_bounds).collect();
    let cell = (tol * 2.0).max(1e-3);
    let cell_key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(subs_b.len());
    for (j, bb) in bounds_b.iter().enumerate() {
        grid.entry(cell_key(bb.min)).or_default().push(j);
    }
    let mut closed_dir: Option<bool> = None;
    let mut consistent_winding = true;
    let mut work = 0usize;
    for sa in &subs_a {
        let ba = sub_exact_bounds(sa);
        let (kx, ky) = cell_key(ba.min);
        let prefer = closed_dir.unwrap_or(true);
        let mut matched = None;
        'search: for dx in -1..=1_i64 {
            for dy in -1..=1_i64 {
                let Some(bucket) = grid.get_mut(&(kx.saturating_add(dx), ky.saturating_add(dy))) else { continue };
                for pos in 0..bucket.len() {
                    let j = bucket[pos];
                    let bb = bounds_b[j];
                    if (ba.min.x - bb.min.x).abs() > tol || (ba.min.y - bb.min.y).abs() > tol || (ba.max.x - bb.max.x).abs() > tol || (ba.max.y - bb.max.y).abs() > tol {
                        continue;
                    }
                    let Some(sb) = subs_b.get(j) else { continue };
                    if sa.closed != sb.closed {
                        continue;
                    }
                    work = work.saturating_add(sa.segs.len().max(1));
                    if work > MAX_OUTLINE_WORK {
                        return None;
                    }
                    if let Some(forward) = same_subpath(sa, sb, tol, prefer) {
                        bucket.swap_remove(pos);
                        matched = Some(forward);
                        break 'search;
                    }
                }
            }
        }
        let forward = matched?;
        if sa.closed {
            match closed_dir {
                None => closed_dir = Some(forward),
                Some(prev) if prev != forward => consistent_winding = false,
                Some(_) => {}
            }
        }
    }
    Some(OutlineMatch { consistent_winding })
}

/// Decomposes `path` into subpaths with finite coordinates and no zero-length degenerate segments.
fn clean_subpaths(path: &Path) -> Option<Vec<Sub>> {
    let mut out = Vec::new();
    for mut s in rawgeom::subpaths(path) {
        if s.segs.iter().any(|g| !g.c.iter().all(|p| p.is_finite())) {
            return None;
        }
        s.segs.retain(|g| g.c.iter().any(|p| p.distance(g.c[0]) > 1e-5));
        if !s.segs.is_empty() {
            out.push(s);
        }
    }
    Some(out)
}

/// Exact bounding box of a 1D cubic Bézier on `[0, 1]` (invariant under splitting and reversal).
fn cubic_1d_bounds(p0: f32, p1: f32, p2: f32, p3: f32) -> (f32, f32) {
    let (p0, p1, p2, p3) = (f64::from(p0), f64::from(p1), f64::from(p2), f64::from(p3));
    let (mut lo, mut hi) = (p0.min(p3), p0.max(p3));
    let mut sample = |t: f64| {
        if t > 0.0 && t < 1.0 {
            let u = 1.0 - t;
            let v = u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
            lo = lo.min(v);
            hi = hi.max(v);
        }
    };
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = p0 - 2.0 * p1 + p2;
    let c = p1 - p0;
    if a.abs() <= 1e-12 {
        if b.abs() > 1e-12 {
            sample(-c / (2.0 * b));
        }
    } else {
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let s = disc.sqrt();
            sample((-b - s) / a);
            sample((-b + s) / a);
        }
    }
    (lo as f32, hi as f32)
}

/// Exact tight bounding box of subpath `s`, invariant under segment splits, joins and reversal.
fn sub_exact_bounds(s: &Sub) -> Rect {
    let mut r = Rect::EMPTY;
    for g in &s.segs {
        let (x0, x1) = cubic_1d_bounds(g.c[0].x, g.c[1].x, g.c[2].x, g.c[3].x);
        let (y0, y1) = cubic_1d_bounds(g.c[0].y, g.c[1].y, g.c[2].y, g.c[3].y);
        r.include(Vec2::new(x0, y0));
        r.include(Vec2::new(x1, y1));
    }
    r
}

/// Whether subpath `a` and subpath `b` trace the same curve within `tol`; returns `Some(true)`
/// for a forward match and `Some(false)` for a reversed match.
fn same_subpath(a: &Sub, b: &Sub, tol: f32, prefer_forward: bool) -> Option<bool> {
    if a.closed != b.closed || a.segs.is_empty() || b.segs.is_empty() {
        return None;
    }
    let first_a = a.segs.first()?;
    let p0 = first_a.c[0];
    let dirs = if prefer_forward { [true, false] } else { [false, true] };
    for forward in dirs {
        let rev_storage: Vec<Seg>;
        let b_segs: &[Seg] = if forward {
            &b.segs
        } else {
            rev_storage = b.segs.iter().rev().map(Seg::reversed).collect();
            &rev_storage
        };
        if !a.closed {
            if walk_aligned(&a.segs, b_segs, tol) {
                return Some(forward);
            }
            continue;
        }
        // Fast path: closed loops already starting at the same point.
        if b_segs.first().is_some_and(|g| g.c[0].distance(p0) <= tol) && walk_aligned(&a.segs, b_segs, tol) {
            return Some(forward);
        }
        let mut starts = [(0usize, 0.0f32, f32::INFINITY); MAX_LOOP_STARTS];
        let mut n_starts = 0usize;
        for (j, seg) in b_segs.iter().enumerate() {
            let (mut x0, mut y0, mut x1, mut y1) = (seg.c[0].x, seg.c[0].y, seg.c[0].x, seg.c[0].y);
            for p in &seg.c[1..] {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            if p0.x < x0 - tol || p0.x > x1 + tol || p0.y < y0 - tol || p0.y > y1 + tol {
                continue;
            }
            let (t, d) = rawgeom::nearest(&seg.c, p0);
            if d > tol {
                continue;
            }
            let (j, t) = if t >= 1.0 - 1e-4 { ((j + 1) % b_segs.len(), 0.0) } else if t <= 1e-4 { (j, 0.0) } else { (j, t) };
            if let Some(slot) = starts[..n_starts].iter_mut().find(|(oj, ot, _)| *oj == j && (*ot - t).abs() <= 1e-3) {
                if d < slot.2 {
                    slot.2 = d;
                }
            } else if n_starts < MAX_LOOP_STARTS {
                starts[n_starts] = (j, t, d);
                n_starts += 1;
            } else if let Some(worst) = starts.iter_mut().max_by(|x, y| x.2.total_cmp(&y.2))
                && d < worst.2
            {
                *worst = (j, t, d);
            }
        }
        starts[..n_starts].sort_by(|x, y| x.2.total_cmp(&y.2));
        for &(j, t, _) in &starts[..n_starts] {
            let rotated = rotate_closed(b_segs, j, t);
            if walk_aligned(&a.segs, &rotated, tol) {
                return Some(forward);
            }
        }
    }
    None
}

/// Rotates a closed loop's segments so it starts (and ends) at parameter `start_t` on `start_j`.
fn rotate_closed(segs: &[Seg], start_j: usize, start_t: f32) -> Vec<Seg> {
    let n = segs.len();
    if n == 0 {
        return Vec::new();
    }
    let j = start_j % n;
    let mut out = Vec::with_capacity(n + 1);
    if start_t <= 1e-4 {
        out.extend_from_slice(segs.get(j..).unwrap_or_default());
        out.extend_from_slice(segs.get(..j).unwrap_or_default());
    } else if start_t >= 1.0 - 1e-4 {
        let k = (j + 1) % n;
        out.extend_from_slice(segs.get(k..).unwrap_or_default());
        out.extend_from_slice(segs.get(..k).unwrap_or_default());
    } else if let Some(mid) = segs.get(j) {
        let left = Seg { c: rawgeom::sub(&mid.c, 0.0, start_t), line: mid.line };
        let right = Seg { c: rawgeom::sub(&mid.c, start_t, 1.0), line: mid.line };
        out.push(right);
        out.extend_from_slice(segs.get(j + 1..).unwrap_or_default());
        out.extend_from_slice(segs.get(..j).unwrap_or_default());
        out.push(left);
    }
    out
}

/// Lockstep walk along two already-aligned segment lists: matches segment by segment, handling
/// segments split or joined on either side, in at most `a.len() + b.len()` steps.
fn walk_aligned(a: &[Seg], b: &[Seg], tol: f32) -> bool {
    let (mut i, mut ta) = (0usize, 0.0f32);
    let (mut j, mut tb) = (0usize, 0.0f32);
    while i < a.len() && j < b.len() {
        let (Some(sa), Some(sb)) = (a.get(i), b.get(j)) else { return false };
        let ca = if ta <= 0.0 { sa.c } else { rawgeom::sub(&sa.c, ta, 1.0) };
        let cb = if tb <= 0.0 { sb.c } else { rawgeom::sub(&sb.c, tb, 1.0) };
        if ca[0].distance(cb[0]) > tol {
            return false;
        }
        let (la, lb) = (approx_cubic_len(&ca), approx_cubic_len(&cb));
        let same_len = (la - lb).abs() <= (0.25 * la.min(lb)).min(tol);
        if same_len && same_cubic_geom(&ca, &cb, tol) {
            i += 1;
            ta = 0.0;
            j += 1;
            tb = 0.0;
            continue;
        }
        if la <= lb {
            let (u, d) = rawgeom::nearest(&cb, ca[3]);
            if d <= tol && u < 1.0 - 1e-6 && cubic_point(&cb, u).distance(cb[3]) > 1e-4 {
                let prefix = rawgeom::sub(&cb, 0.0, u);
                if same_cubic_geom(&ca, &prefix, tol) {
                    i += 1;
                    ta = 0.0;
                    tb = (tb + (1.0 - tb) * u).min(1.0);
                    if tb >= 1.0 - 1e-6 || cubic_point(&sb.c, tb).distance(sb.c[3]) <= 1e-4 {
                        j += 1;
                        tb = 0.0;
                    }
                    continue;
                }
            }
        } else {
            let (u, d) = rawgeom::nearest(&ca, cb[3]);
            if d <= tol && u < 1.0 - 1e-6 && cubic_point(&ca, u).distance(ca[3]) > 1e-4 {
                let prefix = rawgeom::sub(&ca, 0.0, u);
                if same_cubic_geom(&prefix, &cb, tol) {
                    j += 1;
                    tb = 0.0;
                    ta = (ta + (1.0 - ta) * u).min(1.0);
                    if ta >= 1.0 - 1e-6 || cubic_point(&sa.c, ta).distance(sa.c[3]) <= 1e-4 {
                        i += 1;
                        ta = 0.0;
                    }
                    continue;
                }
            }
        }
        if !same_len && same_cubic_geom(&ca, &cb, tol) {
            i += 1;
            ta = 0.0;
            j += 1;
            tb = 0.0;
            continue;
        }
        return false;
    }
    i == a.len() && j == b.len()
}

fn approx_cubic_len(c: &Cubic) -> f32 {
    0.5 * (c[0].distance(c[3]) + c[0].distance(c[1]) + c[1].distance(c[2]) + c[2].distance(c[3]))
}

/// Whether two cubic segments trace the same curve from start to end within `tol`, independent
/// of reparameterization.
fn same_cubic_geom(a: &Cubic, b: &Cubic, tol: f32) -> bool {
    if a.iter().zip(b).all(|(p, q)| p.distance(*q) <= tol * 0.5) {
        return true;
    }
    if a[0].distance(b[0]) > tol || a[3].distance(b[3]) > tol {
        return false;
    }
    let mut prev = -1.0f32;
    for t in [0.25f32, 0.5, 0.75] {
        let (u, d) = rawgeom::nearest(b, cubic_point(a, t));
        if d > tol || u < prev - 1e-3 {
            return false;
        }
        prev = u;
    }
    let mut prev = -1.0f32;
    for t in [0.25f32, 0.5, 0.75] {
        let (u, d) = rawgeom::nearest(a, cubic_point(b, t));
        if d > tol || u < prev - 1e-3 {
            return false;
        }
        prev = u;
    }
    true
}

/// Whether an instance of `sym` placed in the open symbol would put a symbol inside itself: `sym`
/// is open, or uses an open one, however deep.
pub(crate) fn would_nest(s: &Session, sym: SymbolId) -> bool {
    if s.editing.is_empty() {
        return false;
    }
    let mut seen: Vec<SymbolId> = Vec::new();
    let mut todo = vec![sym];
    while let Some(id) = todo.pop() {
        if s.editing.iter().any(|l| l.symbol() == Some(id)) {
            return true;
        }
        if seen.contains(&id) || seen.len() > 100_000 {
            continue;
        }
        seen.push(id);
        let Some(sym) = s.doc.symbol(id) else { continue };
        for k in sym.timeline.layers.iter().flat_map(|l| l.keyframes.iter()) {
            todo.extend(anicraft_doc::expand_groups(&k.elements).iter().filter_map(|e| match e.kind {
                ElementKind::Symbol { symbol, .. } => Some(symbol),
                _ => None,
            }));
        }
    }
    false
}

/// `tl` without the instance `which` (on every keyframe of its layer).
fn without(mut tl: Timeline, which: Option<(LayerId, ElementId)>) -> Timeline {
    let Some((layer, id)) = which else { return tl };
    if let Some(l) = tl.layer_mut(layer) {
        for k in &mut l.keyframes {
            if k.elements.iter().any(|e| e.id == id) {
                Arc::make_mut(k).elements.retain(|e| e.id != id);
            }
        }
    }
    tl
}

/// Whether `symbol.edit` opens `e`: a symbol instance, a group or a drawing object.
pub fn opens(e: &Element) -> bool {
    match &e.kind {
        ElementKind::Symbol { .. } | ElementKind::Group { .. } => true,
        // A warped shape (ADR 0079) keeps its outline as drawn under its mesh: it is edited
        // through its pins, not opened.
        ElementKind::Shape(sh) => !sh.merge && sh.warp.is_none(),
        _ => false,
    }
}

/// The instance `id` on a layer at the playhead of the timeline being edited, and its layer.
fn instance(s: &Session, id: ElementId) -> Option<(LayerId, Arc<Element>)> {
    s.timeline().layers.iter().map(|l| l.id).find_map(|l| s.elements_on(l).into_iter().find(|e| e.id == id).map(|e| (l, e)))
}

pub(crate) fn edit(s: &mut Session, p: &Value) -> Result<Value> {
    if s.editing.len() >= MAX_LEVELS {
        return Err(EngineError::State(format!("at most {MAX_LEVELS} symbols can be open inside each other")));
    }
    // From the Library: alone, its registration point at the stage's centre.
    if let Some(sym) = opt_u64(p, "symbol")? {
        let symbol = SymbolId(sym);
        if s.doc.symbol(symbol).is_none() {
            return Err(EngineError::State(format!("no symbol {sym} in the Library")));
        }
        if s.editing.iter().any(|l| l.symbol() == Some(symbol)) {
            return Err(EngineError::State("that symbol is open already".into()));
        }
        let c = Vec2::new(s.doc.stage.width as f32 * 0.5, s.doc.stage.height as f32 * 0.5);
        s.enter_level(Opened::Symbol(symbol), None, Affine::translate(c.x, c.y), 0);
        return Ok(editing_json(s));
    }
    let id = match opt_u64(p, "id")? {
        Some(i) => ElementId(i),
        None => {
            let picked: Vec<ElementId> = s.selection.on(s.layer).into_iter().filter(|id| instance(s, *id).is_some_and(|(_, e)| opens(&e))).collect();
            match picked.as_slice() {
                [one] => *one,
                // Nothing to open: Ctrl+E goes back to the document, as in Animate.
                [] if !s.editing.is_empty() => {
                    s.exit_all();
                    return Ok(editing_json(s));
                }
                [] => return Err(EngineError::State("select a symbol instance, a group or a drawing object to edit it (or double-click it)".into())),
                _ => return Err(EngineError::State("select one symbol instance, group or drawing object to edit".into())),
            }
        }
    };
    let (layer, el) = instance(s, id).ok_or_else(|| EngineError::State(format!("element {} is not on a layer here at this frame", id.0)))?;
    if !s.selectable(layer) {
        return Err(EngineError::State("that instance's layer is locked or hidden".into()));
    }
    let below = s.editing.last().map_or(Affine::IDENTITY, |l| l.transform);
    // A group opens where it stands (ADR 0073): its members at their only frame. The level finds
    // the keyframe it is on through the playhead below.
    if matches!(el.kind, ElementKind::Group { .. }) {
        s.enter_level(Opened::Group, Some((layer, id)), below.mul(&el.transform), 0);
        return Ok(editing_json(s));
    }
    // A drawing object opens the same way (ADR 0080), as a group of its raw shape(s).
    if matches!(&el.kind, ElementKind::Shape(sh) if !sh.merge && sh.warp.is_some()) {
        return Err(EngineError::State("that drawing object is warped (Asset Warp): edit it with its pins, or remove its warp to edit its outline".into()));
    }
    if matches!(&el.kind, ElementKind::Shape(sh) if !sh.merge) {
        if crate::cmds_group::open_groups(s) + 1 > anicraft_doc::MAX_GROUP_DEPTH {
            return Err(EngineError::State(format!("groups nest at most {} deep", anicraft_doc::MAX_GROUP_DEPTH)));
        }
        let (was, state) = (s.doc.clone(), s.state);
        s.open_drawing(layer, id)?;
        s.state = crate::history::fresh_state();
        s.enter_level(Opened::Drawing, Some((layer, id)), below.mul(&el.transform), 0);
        if let Some(l) = s.editing.last_mut() {
            l.back = Some(Arc::new((was, state, s.state)));
        }
        return Ok(editing_json(s));
    }
    let ElementKind::Symbol { symbol, loop_mode, first_frame, .. } = el.kind else { return Err(EngineError::State("that is not a symbol instance, a group or a drawing object".into())) };
    let sym = s.doc.symbol(symbol).ok_or_else(|| EngineError::State("that instance's symbol is missing from the Library".into()))?;
    if s.editing.iter().any(|l| l.symbol() == Some(symbol)) {
        return Err(EngineError::State("that symbol is open already".into()));
    }
    // A graphic opens at the frame the instance shows; movie clips and buttons at their first.
    let len = sym.timeline.frame_count();
    let start = s.timeline().layer(layer).and_then(|l| l.keyframe_at(s.frame)).map_or(s.frame, |k| k.start);
    let frame = if sym.kind == SymbolKind::Graphic { loop_mode.local_frame(s.frame.saturating_sub(start), first_frame, len) } else { 0 };
    s.enter_level(Opened::Symbol(symbol), Some((layer, id)), below.mul(&el.transform), frame);
    Ok(editing_json(s))
}

fn exit(s: &mut Session, p: &Value) -> Result<Value> {
    if s.editing.is_empty() {
        return Err(EngineError::State("no symbol or group is open for editing".into()));
    }
    if opt_bool(p, "all")?.unwrap_or(false) {
        s.exit_all();
    } else {
        s.exit_level();
    }
    Ok(editing_json(s))
}

/// The open symbols, outermost first.
pub(crate) fn editing_json(s: &Session) -> Value {
    let list: Vec<Value> = s
        .editing
        .iter()
        .map(|l| match l.symbol() {
            Some(id) => json!({"symbol": id.0, "name": s.doc.symbol(id).map(|x| x.name.clone()), "instance": l.instance.map(|(_, e)| e.0)}),
            None if l.open == Opened::Drawing => json!({"drawing": l.instance.map(|(_, e)| e.0), "name": "Drawing Object", "instance": l.instance.map(|(_, e)| e.0)}),
            None => json!({"group": l.instance.map(|(_, e)| e.0), "name": "Group", "instance": l.instance.map(|(_, e)| e.0)}),
        })
        .collect();
    json!({"editing": list, "layer": s.layer.0, "frame": s.frame, "selected": s.selection.id_list()})
}

/// Every colour of the hit area replaced by `tint`, the whole faded to `alpha` (ADR 0057): what
/// Animate's Advanced effect calls multipliers 0 % and offsets of the tint, alpha at `alpha`.
fn hit_tint(tint: anicraft_doc::Rgba, alpha: f32) -> anicraft_doc::ColorTransform {
    anicraft_doc::ColorTransform { mul: [0.0, 0.0, 0.0, alpha], add: [tint.r, tint.g, tint.b, 0.0] }
}
