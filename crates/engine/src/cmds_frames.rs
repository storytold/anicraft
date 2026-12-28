//! Copy, cut and paste frames (Edit › Timeline).
//!
//! Design notes (principal engineer / senior designer review):
//! * Frames have their own clipboard, separate from copied artwork: copying
//!   frames never replaces copied shapes, and the reverse.
//! * A copy is cut exactly at the selection edges by splitting a scratch copy of the layer with
//!   the same keyframe logic as F6, so a span that starts before the selection, or is
//!   mid-tween, comes out as it looks there.
//! * Paste inserts (later frames move right), which is what Animate's Paste Frames does and so
//!   what its users expect. Paste Over puts the frames in place of as many others instead, so
//!   what follows keeps its time (#1084). In both, several copied layers land on the target
//!   layer and the ones below it; missing layers are created. Pasted elements get fresh ids,
//!   mapped consistently within one paste so tweens between pasted keys still pair up, and
//!   symbols they need come along (also from another document).

use crate::cmds_sound::cut_stream;
use crate::cmds_timeline::{count_param, graphic_lengths, insert_keyframe_at, play_graphics_on, remove_frame, shift_after, target, target_layers};
use crate::{CommandSpec, EngineError, MAX_FRAME, Result, Session};
use anicraft_doc::{Document, Element, ElementId, Keyframe, Layer, LayerId, SoundSync};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, shortcut, params, mutates, run| CommandSpec { id, label, menu, shortcut, params, mutates, run };
    vec![
        c("timeline.cut_frames", "Cut Frames", "Edit/Timeline", Some("Ctrl+Alt+X"), "{layer? | layers?: [..], frame?, count?}", true, cut_frames as crate::RunFn),
        c("timeline.copy_frames", "Copy Frames", "Edit/Timeline", Some("Ctrl+Alt+C"), "{layer? | layers?: [..], frame?, count?}", false, copy_frames),
        c("timeline.paste_frames", "Paste Frames", "Edit/Timeline", Some("Ctrl+Alt+V"), "{layer?, frame?} (top layer and first frame; default: active layer, playhead)", true, |s, p| paste(s, p, false)),
        c("timeline.paste_over_frames", "Paste Over Frames", "Edit/Timeline", None, "{layer?, frame?} (as timeline.paste_frames, but the copied frames replace as many frames, and later ones stay where they are)", true, |s, p| paste(s, p, true)),
    ]
}

/// One copied layer's frames; keyframe starts are relative to the first copied frame.
#[derive(Clone, Debug)]
pub struct FrameSlice {
    pub name: String,
    pub keys: Vec<Arc<Keyframe>>,
}

/// Copied frames: one slice per layer (top to bottom), `count` frames wide.
#[derive(Clone, Debug, Default)]
pub struct FrameClipboard {
    pub layers: Vec<FrameSlice>,
    pub count: u32,
    /// The symbols and bitmaps the copied artwork uses and the sounds the keyframes play, so
    /// they paste into other documents too (ADR 0112).
    pub carried: crate::transfer::Carried,
}

impl FrameClipboard {
    pub fn is_empty(&self) -> bool {
        self.layers.iter().all(|l| l.keys.is_empty())
    }
}

/// The keyframes covering `frame..frame + count` of `layer`, cut at both edges.
fn slice(layer: &Layer, frame: u32, count: u32) -> Result<Vec<Arc<Keyframe>>> {
    let end = layer.end_frame();
    if frame >= end {
        return Ok(Vec::new());
    }
    let stop = frame.saturating_add(count).min(end);
    let mut l = layer.clone();
    if l.keyframe_index_at(frame).is_some() {
        insert_keyframe_at(&mut l, frame, true)?;
    }
    if stop < end && l.keyframe_index_at(stop).is_some() {
        insert_keyframe_at(&mut l, stop, true)?;
    }
    Ok(l.keyframes
        .iter()
        .filter(|k| k.start >= frame && k.start < stop)
        .map(|k| {
            let mut k = (**k).clone();
            k.duration = k.duration.min(stop - k.start);
            k.start -= frame;
            Arc::new(k)
        })
        .collect())
}

fn collect_frames(s: &Session, p: &Value) -> Result<FrameClipboard> {
    let (_, frame) = target(s, p)?;
    let count = count_param(p)?;
    let mut ids = target_layers(s, p)?;
    // Top to bottom, whatever order the params gave.
    let order: Vec<LayerId> = s.timeline().layers.iter().map(|l| l.id).collect();
    ids.sort_by_key(|id| order.iter().position(|o| o == id));
    let mut layers = Vec::with_capacity(ids.len());
    for id in ids {
        let l = s.timeline().layer(id).ok_or_else(|| EngineError::State(format!("no layer with id {}", id.0)))?;
        layers.push(FrameSlice { name: l.name.clone(), keys: slice(l, frame, count)? });
    }
    let clip = FrameClipboard { layers, count, carried: Default::default() };
    if clip.is_empty() {
        return Err(EngineError::State("no frames there to copy".into()));
    }
    let elements: Vec<Element> = clip.layers.iter().flat_map(|l| l.keys.iter().flat_map(|k| k.elements.iter().map(|e| (**e).clone()))).collect();
    let sounds: Vec<anicraft_doc::SoundId> = clip.layers.iter().flat_map(|l| l.keys.iter().filter_map(|k| k.sound.as_ref().map(|f| f.sound))).collect();
    let carried = crate::transfer::carry(s, &elements, sounds);
    Ok(FrameClipboard { carried, ..clip })
}

fn copy_frames(s: &mut Session, p: &Value) -> Result<Value> {
    s.frame_clipboard = collect_frames(s, p)?;
    Ok(json!({"copied": s.frame_clipboard.count, "layers": s.frame_clipboard.layers.len()}))
}

fn cut_frames(s: &mut Session, p: &Value) -> Result<Value> {
    let clip = collect_frames(s, p)?;
    remove_frame(s, p)?;
    s.frame_clipboard = clip;
    Ok(json!({"cut": s.frame_clipboard.count, "layers": s.frame_clipboard.layers.len()}))
}

/// Cuts `layer` at `frame` with a keyframe, as Insert Keyframe does, with what was playing there
/// carrying on from it: a graphic at the frame it was showing, a Stream sound at its place.
fn cut_at(doc: &Document, layer: &mut Layer, frame: u32) -> Result<()> {
    let Some(k) = layer.keyframe_at(frame).filter(|k| k.start < frame).cloned() else { return Ok(()) };
    // (A sound that has ended by then, or is gone from the library, has nothing to carry on.)
    let halves = k.sound.as_ref().filter(|f| f.sync == SoundSync::Stream).and_then(|f| cut_stream(doc, &k, f, frame).ok());
    insert_keyframe_at(layer, frame, true)?;
    if let Some(new) = layer.keyframe_starting_at(frame).and_then(|i| layer.keyframe_mut(i)) {
        play_graphics_on(&mut new.elements, frame - k.start, &graphic_lengths(doc));
    }
    if let Some((before, after, _)) = halves {
        for (at, half) in [(k.start, before), (frame, after)] {
            if let Some(k) = layer.keyframe_starting_at(at).and_then(|i| layer.keyframe_mut(i)) {
                k.sound = Some(half);
            }
        }
    }
    Ok(())
}

/// Clears `from..to` of the layer at `row` for `keys` to take its place. The layer is cut at
/// both ends, so what lies outside stays; frames the keys don't cover are left blank rather than
/// taken away.
fn clear_for(s: &mut Session, row: usize, keys: &[Arc<Keyframe>], from: u32, to: u32) -> Result<()> {
    let Some(mut slot) = s.timeline().layers.get(row).cloned() else { return Ok(()) };
    let layer = Arc::make_mut(&mut slot);
    // The far end first: it is a copy of what shows there, which a cut before it could change.
    for edge in [to, from] {
        cut_at(&s.doc, layer, edge)?;
    }
    layer.keyframes.retain(|k| k.start < from || k.start >= to);
    let mut next = from;
    for (start, end) in keys.iter().map(|k| (k.start, k.end())).chain([(to, to)]) {
        if next < start {
            layer.keyframes.push(Arc::new(Keyframe::new(next, start - next)));
        }
        next = next.max(end);
    }
    if let Some(l) = crate::editing::edited_mut(&mut s.doc, s.scene, &s.editing)?.layers.get_mut(row) {
        *l = slot;
    }
    Ok(())
}

/// Pastes the copied frames: inserted, or with `over` in place of as many frames.
fn paste(s: &mut Session, p: &Value, over: bool) -> Result<Value> {
    if s.frame_clipboard.is_empty() {
        return Err(EngineError::State("no frames have been copied".into()));
    }
    let (top, frame) = target(s, p)?;
    let top = top.unwrap_or(s.layer);
    let clip = s.frame_clipboard.clone();
    // Pasted over, frames may reach the last one there is, `MAX_FRAME` itself.
    let too_long = if over { frame.saturating_add(clip.count) > MAX_FRAME + 1 } else { frame.max(s.frame_count()).saturating_add(clip.count) > MAX_FRAME };
    if too_long {
        return Err(EngineError::State("the timeline would grow past its maximum length".into()));
    }
    let mut row = s.timeline().layers.iter().position(|l| l.id == top).ok_or_else(|| EngineError::State(format!("no layer with id {}", top.0)))?;
    let map = crate::transfer::bring(s, &clip.carried);
    let mut remap: HashMap<ElementId, ElementId> = HashMap::new();
    let mut pasted = Vec::new();
    for sl in &clip.layers {
        // Missing layers below are created, named after the copied ones.
        if s.timeline().layers.get(row).is_none() {
            if s.timeline().layers.len() >= 1000 {
                return Err(EngineError::State("too many layers (limit 1000)".into()));
            }
            let id = LayerId(s.doc.alloc_id());
            let mut l = Layer::new(id, sl.name.clone());
            if !sl.keys.is_empty() {
                // The pasted keys are its frames (no stray blank frame at 1).
                l.keyframes.clear();
            }
            crate::editing::edited_mut(&mut s.doc, s.scene, &s.editing)?.layers.push(Arc::new(l));
        }
        let mut keys = Vec::with_capacity(sl.keys.len());
        for k in &sl.keys {
            let mut k = (**k).clone();
            k.start += frame;
            map.keyframe(&mut k);
            for e in &mut k.elements {
                let old = e.id;
                let new = *remap.entry(old).or_insert_with(|| ElementId(s.doc.alloc_id()));
                Arc::make_mut(e).id = new;
            }
            if let Some(m) = k.motion.as_mut() {
                m.target = *remap.entry(m.target).or_insert_with(|| ElementId(s.doc.alloc_id()));
            }
            keys.push(Arc::new(k));
        }
        if over {
            clear_for(s, row, &keys, frame, frame + clip.count)?;
        }
        let Some(layer) = crate::editing::edited_mut(&mut s.doc, s.scene, &s.editing).ok().and_then(|tl| tl.layers.get_mut(row).map(Arc::make_mut)) else { continue };
        crate::cmds_camera::keys_fit(layer.kind, keys.iter().map(|k| &**k))?;
        if !over {
            if layer.keyframe_index_at(frame).is_some() {
                insert_keyframe_at(layer, frame, true)?;
            }
            shift_after(layer, frame, i64::from(clip.count));
        }
        layer.keyframes.extend(keys);
        layer.normalize();
        pasted.push(layer.id.0);
        row += 1;
    }
    s.selection.clear();
    Ok(json!({"pasted": clip.count, "layers": pasted}))
}
