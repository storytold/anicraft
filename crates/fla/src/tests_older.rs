//! Documents of the versions before Flash 8, and of CS3 (ADR 0147), written here from the
//! grammar in [`crate::layout`], [`crate::archive`] and [`crate::contents`]: no byte of them is
//! taken from a real file.

use crate::archive::{self, Node};
use crate::layout::{ansi, Edition, CONTENTS_CS3, CONTENTS_FLASH4, CONTENTS_FLASH5, CONTENTS_MX, CONTENTS_MX2004};
use crate::tests::write;
use anicraft_doc::{Cap, Document, ElementKind, LayerKind, Paint, SymbolKind, TextKind};

/// One product's version bytes, as the writer below puts them down.
#[derive(Clone, Copy)]
struct Product {
    contents: u8,
    base: u8,
    page: u8,
    layer: u8,
    frame: u8,
    instance: u8,
    tail: u8,
}

const FLASH4: Product = Product { contents: CONTENTS_FLASH4, base: 1, page: 0x02, layer: 0x08, frame: 0x02, instance: 0x07, tail: 0x12 };
const FLASH5: Product = Product { contents: CONTENTS_FLASH5, base: 1, page: 0x03, layer: 0x08, frame: 0x02, instance: 0x08, tail: 0x15 };
const MX: Product = Product { contents: CONTENTS_MX, base: 1, page: 0x03, layer: 0x0A, frame: 0x02, instance: 0x0A, tail: 0x16 };
const MX2004: Product = Product { contents: CONTENTS_MX2004, base: 2, page: 0x05, layer: 0x0B, frame: 0x02, instance: 0x0E, tail: 0x17 };
const CS3: Product = Product { contents: CONTENTS_CS3, base: 5, page: 0x07, layer: 0x0B, frame: 0x06, instance: 0x13, tail: 0x1A };
const ALL: [Product; 5] = [FLASH4, FLASH5, MX, MX2004, CS3];

/// A stream writer for one product.
struct W {
    p: Product,
    out: Vec<u8>,
    classes: Vec<(&'static str, u16)>,
    count: u16,
}

type Objects<'a> = &'a dyn Fn(&mut W);

fn nothing(_: &mut W) {}

impl W {
    fn new(p: Product) -> W {
        W { p, out: vec![0x01], classes: Vec::new(), count: 1 }
    }
    fn bytes(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }
    fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn wide(&self) -> bool {
        self.p.base >= 2
    }
    /// A length and characters, without a string's marker.
    fn bare(&mut self, s: &str) {
        self.out.push(s.chars().count() as u8);
        self.chars(s);
    }
    fn chars(&mut self, s: &str) {
        for c in s.chars() {
            if self.wide() { self.u16(c as u16) } else { self.out.push(c as u8) }
        }
    }
    fn string(&mut self, s: &str) {
        if self.wide() {
            self.bytes(&[0xFF, 0xFE, 0xFF]);
        }
        self.bare(s);
    }
    fn object(&mut self, class: &'static str, kind: u8, point: Option<(i32, i32)>, flag: u8, children: Objects) {
        if let Some(&(_, n)) = self.classes.iter().find(|(c, _)| *c == class) {
            self.u16(0x8000 | n);
        } else {
            self.bytes(&[0xFF, 0xFF, 1, 0]);
            self.u16(class.len() as u16);
            self.bytes(class.as_bytes());
            self.classes.push((class, self.count));
            self.count += 1;
        }
        self.count += 1;
        self.bytes(&[self.p.base, flag]);
        children(self);
        self.u16(0);
        let (x, y) = point.unwrap_or((i32::MIN, i32::MIN));
        self.u32(x as u32);
        self.u32(y as u32);
        if self.p.base >= 4 {
            self.u16(0);
        }
        self.out.push(kind);
    }
    fn page(mut self, layers: Objects) -> Vec<u8> {
        self.object("CPicPage", self.p.page, None, 0, layers);
        if self.p.base >= 4 {
            self.bytes(&[0; 12]);
        }
        self.out
    }
    /// A layer; `place` writes what follows its colours (its type and the layer above it).
    fn layer(&mut self, name: &str, place: Objects, frames: Objects) {
        self.object("CPicLayer", self.p.layer, None, 0, frames);
        self.string(name);
        self.bytes(&[0; 3]);
        self.u32(u32::MAX);
        self.bytes(&[0x4F, 0xFF, 0x4F, 0xFF]);
        self.u32(0);
        self.u32(1);
        place(self);
    }
    /// A normal layer's place.
    fn normal(&mut self) {
        self.bytes(if self.p.layer == 0x08 { &[0, 0, 0, 0, 0, 0] } else { &[0, 0, 0, 1, 0] });
    }
    fn matrix(&mut self, tx: i32, ty: i32) {
        for v in [65_536, 0, 0, 65_536, tx, ty] {
            self.u32(v as u32);
        }
    }
    /// A 100 × 100 px square of a solid fill and one of a gradient below it, both stroked.
    fn squares(&mut self) {
        let older = self.p.base < 4;
        self.matrix(0, 0);
        self.out.push(if self.p.tail == 0x12 { 0x04 } else { 0x05 });
        self.u32(8);
        self.u16(2);
        self.bytes(&[0x20, 0x40, 0x60, 0xFF, 0x00, 0x00]);
        self.bytes(&[0, 0, 0, 0xFF, 0x12, 0x00]);
        self.matrix(1000, 3000);
        self.out.push(2);
        if !older {
            self.bytes(&[0; 8]);
        }
        self.bytes(&[0, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0x80]);
        self.u16(1);
        self.bytes(&[0, 0, 0, 0xFF, 40, 0]);
        // A dashed line: 6 px dashes and 4 px gaps.
        self.bytes(&[120, 0, 80, 0]);
        if !older {
            self.bytes(&[0; 6]);
            self.bytes(&[0, 0, 0, 0xFF, 0, 0]);
        }
        for (fill, y) in [(1u8, 0i32), (2, 2000)] {
            // The styles and a pen move back to this square's corner, then four sides.
            let sides = [(2000, 0), (0, 2000), (-2000, 0), (0, -2000)];
            for (i, (dx, dy)) in sides.into_iter().enumerate() {
                if i == 0 {
                    self.bytes(&[0xC0 | 0x20 | 0x02, 1, 0, fill]);
                    self.u32(0);
                    self.u32((if fill == 1 { 0 } else { y * 256 }) as u32);
                } else {
                    self.out.push(0x20);
                }
                self.u32((dx * 256) as u32);
                self.u32((dy * 256) as u32);
            }
        }
        self.out.push(0);
        self.hints();
    }
    fn empty(&mut self) {
        self.matrix(0, 0);
        self.out.push(if self.p.tail == 0x12 { 0x04 } else { 0x05 });
        self.bytes(&[0; 9]);
        self.hints();
    }
    fn hints(&mut self) {
        if self.p.tail != 0x12 {
            self.u32(0);
        }
    }
    /// No actions, as each version says so.
    fn no_actions(&mut self) {
        match self.p.base {
            1 => {
                self.u32(0);
                self.u32(2);
            }
            _ => self.script(""),
        }
    }
    fn script(&mut self, s: &str) {
        let version = match self.p.base {
            1 => 1,
            5 => 5,
            _ => 4,
        };
        for v in [version, 1, 77, 0] {
            self.u32(v);
        }
        if version == 5 {
            self.u32(0);
        }
        self.string(s);
    }
    /// A keyframe: its objects, its artwork, its duration, label and actions.
    fn frame(&mut self, duration: u16, tween: u8, label: &str, artwork: Objects, actions: Objects, objects: Objects) {
        self.object("CPicFrame", self.p.frame, None, 0, objects);
        artwork(self);
        self.out.push(self.p.tail);
        self.u16(duration);
        self.bytes(&[tween, 0x06, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0x3F, 0, 0]);
        self.string(label);
        actions(self);
        if self.p.tail == 0x12 {
            self.bytes(&[0; 9]);
            return;
        }
        self.bytes(&[0; 12]); // eight bytes, then the label's kind: a name
        self.u16(0);
        self.u32(0);
        self.u16(0);
        self.string("");
        self.bytes(&vec![0; match self.p.tail { 0x15 => 8, 0x16 | 0x17 => 12, _ => 20 }]);
    }
    /// An instance of library item `item`, half transparent.
    fn instance(&mut self, class: &'static str, item: u16, tx: i32) {
        self.object(class, self.p.instance, Some((tx, 0)), 0, &nothing);
        self.matrix(tx, 0);
        self.bytes(&[3, 0, 2, 0, 1]);
        for v in [128u16, 0, 256, 0, 256, 0, 256, 0] {
            self.u16(v);
        }
        self.bytes(&[4, 0, 50, 0, 0, 0, 0, 0]);
        self.string("");
        self.u16(item);
        match self.p.instance {
            0x07 | 0x0A => self.bytes(&[0; 2]),
            0x08 => self.bytes(&[0; 13]),
            0x0E => self.bytes(&[0; 5]),
            _ => self.bytes(&[0, 0, 0, 0, 0, 0, 1, 0, 0]),
        }
    }
    /// A text of this version's kind: its flags, variable and one run.
    fn text(&mut self, flags: u16, variable: &str, text: &str, link: &str) {
        let (kind, block) = match self.p.contents {
            CONTENTS_FLASH5 => (0x05, 0x05),
            CONTENTS_MX => (0x09, 0x07),
            CONTENTS_MX2004 => (0x0C, 0x0A),
            _ => (0x0D, 0x0C),
        };
        self.object("CPicText", kind, None, 0, &nothing);
        self.matrix(0, 0);
        for v in [0, 4000, 0, 600] {
            self.u32(v);
        }
        self.bytes(&[0, 0]);
        self.u16(flags);
        self.u32(0);
        self.string(variable);
        self.u16(text.chars().count() as u16);
        self.out.push(block);
        self.u16(480);
        self.bare("Arial");
        self.bytes(&[0xFF, 0x99, 0x00, 0xFF]);
        self.bytes(&[0, 0, 1, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        self.bare(link);
        match block {
            0x05 => {}
            0x07 => self.bytes(&[0; 4]),
            0x0A => self.bytes(&[0; 5]),
            _ => self.bytes(&[0, 0, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        }
        self.chars(text);
        self.u16(0);
        if kind >= 0x09 {
            self.string("");
            self.bytes(&[0; 8]);
        }
        if kind >= 0x0C {
            self.string("");
            self.string("");
        }
        if kind >= 0x0D {
            self.bytes(&[0; 3]);
        }
    }
}

const FOLDER: (u32, u32) = (0x3A00_0001, 7);

/// The identity block of an item in `parent`.
fn identity(w: &mut W, e: Edition, parent: (u32, u32), id: (u32, u32)) {
    for v in [e.identity, 1, parent.0, parent.1, 1, id.0, id.1] {
        w.u32(v);
    }
}

/// What a sound's record adds behind the class's version byte.
struct SoundItem<'a> {
    stream: &'a str,
    name: &'a str,
    format: u8,
    samples: u32,
}

/// `Contents`: one scene, a movie clip in a folder, and maybe a sound.
fn contents(p: Product, sound: Option<SoundItem>) -> Vec<u8> {
    let e = Edition::of(p.contents).expect("a version read");
    let mut w = W::new(p);
    w.out = vec![p.contents, 1, 0, 0, 0, 0xFF, 0xFF, 1, 0, 13, 0];
    w.bytes(b"CDocumentPage");
    for (i, (stream, label, kind, parent)) in [("Page 1", "Sc\u{e8}ne", 0u8, (0, 0)), ("Symbol 9", "h\u{e9}ros", 2, FOLDER)].into_iter().enumerate() {
        if i > 0 {
            w.bytes(&[0x01, 0x80]);
        }
        w.out.push(e.page);
        w.bare(stream);
        w.string(label);
        w.u32(9);
        w.out.push(kind);
        w.string("");
        w.u32(1);
        identity(&mut w, e, parent, (0x3A00_0000, i as u32 + 1));
        w.bytes(&[0; 9]);
    }
    if let Some(s) = sound {
        sound_record(&mut w, e, &s);
    }
    w.u32(e.folder);
    w.string("cast");
    identity(&mut w, e, (0, 0), FOLDER);
    w.u32(1);
    w.u32(e.settings.unwrap_or_default());
    w.bytes(&[0; 40]);
    // The stage: 320 × 240 px, #336699, 15 fps.
    for v in [0u32, 6400, 0, 4800] {
        w.u32(v);
    }
    w.bytes(&[0; 23]);
    w.bytes(&[0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]);
    w.bytes(&[0x33, 0x66, 0x99, 0xFF, 0xC0, 0xC0, 0xC0, 0xFF]);
    w.u32(15 << 16);
    w.bytes(&[0; 12]);
    w.out
}

fn sound_record(w: &mut W, e: Edition, s: &SoundItem) {
    w.bytes(&[0xFF, 0xFF, 1, 0, 11, 0]);
    w.bytes(b"CMediaSound");
    w.out.push(e.media);
    w.bare(s.stream);
    w.string(s.name);
    w.u16(4);
    w.string(".\\tone.wav");
    w.u32(1);
    identity(w, e, (0, 0), (0x3A00_0009, 9));
    w.u32(0);
    if let Some(settings) = e.settings {
        w.u32(settings);
        if settings == 0 {
            w.bytes(&[0; 3]);
        } else {
            w.out.push(0);
            (0..3).for_each(|_| w.string(""));
            if settings > 3 {
                w.out.push(0);
            }
            w.u32(if settings > 3 { 2 } else { 1 });
            (0..2).for_each(|_| w.string(""));
            w.bytes(&[0; 8]);
            for v in [1, 0, u32::MAX] {
                w.u32(v);
            }
            if settings > 3 {
                w.out.push(0);
            }
            if settings > 5 {
                w.string("");
                w.out.push(0);
            }
        }
        w.u32(1);
    }
    w.bytes(&[0x07, s.format, 0]);
    w.u32(s.samples);
}

/// The symbol: the two squares for three frames, a keyframe, then an empty one.
fn symbol(p: Product) -> Vec<u8> {
    W::new(p).page(&|w| w.layer("art", &W::normal, &|w| {
        w.frame(3, 0, "", &W::squares, &W::no_actions, &nothing);
        w.frame(2, 0, "", &W::empty, &W::no_actions, &nothing);
    }))
}

/// The scene: a tweened instance of the symbol, and its last keyframe.
fn scene(p: Product) -> Vec<u8> {
    W::new(p).page(&|w| w.layer("h\u{e9}ros", &W::normal, &|w| {
        w.frame(4, 1, "d\u{e9}but", &W::empty, &W::no_actions, &|w| w.instance("CPicSymbol", 9, 200));
        w.frame(6, 0, "", &W::empty, &W::no_actions, &|w| w.instance("CPicSymbol", 9, 2200));
    }))
}

fn open(p: Product, page: Vec<u8>) -> (Document, crate::Report) {
    crate::import(&write(&[("Contents", contents(p, None)), ("Page 1", page), ("Symbol 9", symbol(p))])).expect("opens")
}

#[test]
fn a_document_of_every_version_opens_whole() {
    for p in ALL {
        let (doc, report) = open(p, scene(p));
        let v = format!("Contents {:#04x}", p.contents);
        assert!(report.skipped.is_empty(), "{v}: {:?}", report.skipped);
        assert_eq!((doc.stage.width, doc.stage.height, doc.stage.fps), (320, 240, 15.0), "{v}");
        assert_eq!((doc.stage.background.g * 255.0).round(), 102.0, "{v}");
        assert_eq!(doc.scenes.len(), 1, "{v}");
        assert_eq!(doc.scenes[0].name, "Sc\u{e8}ne", "{v}: 8-bit and UTF-16 names both read");
        let hero = &doc.library[0];
        assert_eq!((hero.name.as_str(), hero.kind), ("h\u{e9}ros", SymbolKind::MovieClip), "{v}");
        assert_eq!(doc.library_tree.folders.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["cast"], "{v}");

        let layer = &doc.scenes[0].timeline.layers[0];
        assert_eq!(layer.name, "h\u{e9}ros", "{v}");
        assert_eq!(layer.keyframes.iter().map(|k| (k.start, k.duration)).collect::<Vec<_>>(), [(0, 4), (4, 6)], "{v}");
        assert_eq!(layer.keyframes[0].label, "d\u{e9}but", "{v}");
        assert!(layer.keyframes[0].tween.is_some() && layer.keyframes[1].tween.is_none(), "{v}");
        let e = &layer.keyframes[1].elements[0];
        assert!(matches!(e.kind, ElementKind::Symbol { symbol, first_frame: 3, .. } if symbol == hero.id), "{v}: {:?}", e.kind);
        assert_eq!(e.transform.m[4], 110.0, "{v}");
        assert_eq!(e.color, anicraft_doc::ColorEffect::Alpha(0.5), "{v}");
    }
}

#[test]
fn older_fills_and_strokes_read_with_their_gradient_dashes_and_round_ends() {
    for p in ALL {
        let (doc, _) = open(p, scene(p));
        let k = &doc.library[0].timeline.layers[0].keyframes;
        assert_eq!(k.iter().map(|k| k.duration).collect::<Vec<_>>(), [3, 2]);
        let shapes: Vec<_> = k[0].elements.iter().map(|e| match &e.kind {
            ElementKind::Shape(s) => s,
            other => panic!("not a shape: {other:?}"),
        }).collect();
        assert_eq!(shapes.len(), 3, "two fills and a stroke");
        assert!(matches!(&shapes[0].fill, Some(Paint::Solid(c)) if (c.b * 255.0).round() == 96.0));
        let Some(Paint::Radial { stops, .. }) = &shapes[1].fill else { panic!("{:?}", shapes[1].fill) };
        assert_eq!(stops.len(), 2);
        assert_eq!((stops[1].color.a * 255.0).round(), 128.0);
        let b = shapes[1].path.bounds();
        assert_eq!((b.min.y, b.max.y), (100.0, 200.0), "the second square sits below the first");
        let stroke = shapes[2].stroke.as_ref().expect("a stroke");
        assert_eq!(stroke.width, 2.0);
        assert!(stroke.style.dash.is_some());
        // Before Flash 8 every line end was round; Flash 8's own cap byte says none here.
        assert_eq!(stroke.style.cap, if p.base < 4 { Cap::Round } else { Cap::Butt });
    }
}

/// Flash 5's own "stop" and "go to and play" in a list.
fn listed_actions(w: &mut W) {
    for v in [0, 0, 5, 2, 0x02] {
        w.u32(v);
    }
    w.u32(0x00);
    w.u32(1);
    w.u32(1);
    w.string("Scene 2");
    w.string("start");
    w.u32(0);
}

#[test]
fn flash_5_action_lists_become_scripts() {
    let page = W::new(FLASH5).page(&|w| w.layer("a", &W::normal, &|w| {
        w.frame(1, 0, "one", &W::empty, &listed_actions, &nothing);
        w.frame(1, 0, "two", &W::empty, &W::no_actions, &|w| {
            w.instance("CPicSprite", 9, 0);
            w.out.push(0x03);
            listed_actions(w);
            w.string("player");
            w.u32(1);
            w.string("");
            w.instance("CPicButton", 9, 0);
            w.out.push(0x05);
            listed_actions(w);
            w.out.push(0);
        });
    }));
    let (doc, report) = open(FLASH5, page);
    let k = &doc.scenes[0].timeline.layers[0].keyframes;
    assert_eq!(k.iter().map(|k| k.label.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(k[1].elements.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["player", ""]);
    let script = source(&k[0]);
    assert!(script.starts_with("// Rebuilt by AniCraft"), "a list isn't passed off as the author's text: {script}");
    assert!(script.contains("\nstop();\n") && script.contains("\"Scene 2\", \"start\""), "{script}");
    // Going to another scene was never seen in a file, so it is named, not guessed.
    assert_eq!(report.skipped.get(UNKNOWN_STEPS), Some(&1));
    assert_eq!(report.kept.get("frame scripts rebuilt from a list of actions"), Some(&1));
    assert_eq!(report.skipped.get("scripts on instances (left out; frame scripts are kept)"), Some(&2));
    assert_eq!(report.skipped.len(), 2, "{:?}", report.skipped);
}

#[test]
fn a_flash_4_keyframe_that_only_plays_or_stops_keeps_its_action() {
    for (action, text) in [(1u32, "\nplay();\n"), (2, "\nstop();\n")] {
        let block = |w: &mut W| {
            w.u32(1);
            w.out.push(9);
            w.u32(action);
            w.bytes(&[1, 0, 0x80, 0xC1]);
            w.bytes(&[0; 40]);
        };
        let page = W::new(FLASH4).page(&|w| w.layer("a", &W::normal, &|w| {
            w.frame(5, 0, "one", &W::squares, &block, &nothing);
            w.frame(2, 0, "two", &W::empty, &W::no_actions, &nothing);
        }));
        let (doc, report) = open(FLASH4, page);
        let k = &doc.scenes[0].timeline.layers[0].keyframes;
        assert!(source(&k[0]).ends_with(text), "{}", source(&k[0]));
        assert_eq!(k.iter().map(|k| (k.start, k.duration, k.elements.len())).collect::<Vec<_>>(), [(0, 5, 3), (5, 2, 0)]);
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    }
}

/// A keyframe's kept script, as text.
fn source(k: &anicraft_doc::Keyframe) -> &str {
    match &k.script {
        Some(anicraft_doc::FrameScript::Source(s)) => &s.text,
        other => panic!("no script kept: {other:?}"),
    }
}

/// One value of a listed action.
enum V {
    N(u32),
    S(&'static str),
}

/// The script made of a list of `steps`, and what the import said.
fn rebuilt(steps: &[(u32, &[V])]) -> (String, crate::Report) {
    let list = |w: &mut W| {
        for v in [0, 0, 5, steps.len() as u32] {
            w.u32(v);
        }
        for (action, values) in steps {
            w.u32(*action);
            for v in *values {
                match v {
                    V::N(n) => w.u32(*n),
                    V::S(s) => w.string(s),
                }
            }
        }
    };
    let page = W::new(FLASH5).page(&|w| w.layer("a", &W::normal, &|w| w.frame(1, 0, "", &W::empty, &list, &nothing)));
    let (doc, report) = open(FLASH5, page);
    (source(&doc.scenes[0].timeline.layers[0].keyframes[0]).to_string(), report)
}

#[test]
fn a_rebuilt_script_keeps_the_authors_blocks_and_words() {
    use V::{N, S};
    let (script, report) = rebuilt(&[
        (0x18, &[N(0), S("greeting"), N(0), S("say \"hi\""), N(0)]),
        (0x18, &[N(0), S("this.n"), N(0), S("n+1"), N(1)]),
        (0x0F, &[N(0), S("(n<>5)&&ready")]),
        (0x32, &[N(0), S("this.lamp"), N(1)]),
        (0x00, &[N(0), N(1), S(""), S("second"), N(1)]),
        (0x33, &[]),
        (0x11, &[N(0), S("n>9")]),
        (0x00, &[N(0), N(2), S(""), S("first"), N(0)]),
        (0x10, &[]),
        (0x00, &[N(0), N(0), S(""), S("15"), N(1)]),
        (0x12, &[]),
        (0x1C, &[N(0), S("done")]),
    ]);
    let body = script.split_once('\n').expect("a heading").1;
    assert_eq!(body, r#"greeting = "say \"hi\"";
this.n = n+1;
if ((n<>5)&&ready) {
    with (this.lamp) {
        gotoAndPlay("second");
    }
} else if (n>9) {
    gotoAndStop(first);
} else {
    gotoAndPlay(15);
}
// done
"#);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
}

#[test]
fn an_action_not_known_is_named_in_the_script_and_counted() {
    use V::{N, S};
    let (script, report) = rebuilt(&[
        (0x29, &[N(1), S("odd")]),
        (0x0B, &[N(0), N(64), N(0)]), // a button event no studied file has
        (0x02, &[]),
        (0x0C, &[]),
        (0x01, &[]),
    ]);
    assert!(script.contains("type 0x29, values 1, \"odd\""), "{script}");
    assert!(script.contains("type 0x0b") && !script.contains("on ("), "an unknown event isn't guessed: {script}");
    assert_eq!(script.matches('{').count(), script.matches('}').count(), "{script}");
    assert!(script.ends_with("\nplay();\n"), "the steps after it are kept: {script}");
    assert_eq!(report.skipped.get(UNKNOWN_STEPS), Some(&2));
}

#[test]
fn a_hostile_list_of_blocks_stays_small() {
    use V::{N, S};
    let open: (u32, &[V]) = (0x0F, &[N(0), S("a")]);
    let (script, _) = rebuilt(&[open; 5000]);
    assert!(script.len() < 5000 * 64, "{} bytes", script.len());
    let (script, _) = rebuilt(&[(0x12, &[] as &[V]); 50]); // closers alone
    assert!(script.ends_with("}\n"));
}

/// A blank line of the list compiles to nothing.
#[test]
fn an_empty_action_is_a_note_not_a_gap() {
    use V::{N, S};
    let (script, report) = rebuilt(&[(0x02, &[]), (0x29, &[N(1), S("")])]);
    assert!(script.contains("stop();\n// (An empty action"), "{script}");
    assert_eq!(report.skipped.get(UNKNOWN_STEPS), None);
}

const UNKNOWN_STEPS: &str = "actions AniCraft doesn't know (named in a comment in the rebuilt script)";

#[test]
fn a_keyframe_whose_actions_do_not_decode_keeps_its_place_and_artwork() {
    let unknown = |w: &mut W| {
        for v in [1, 0x109, 3, 9, 9, 9] {
            w.u32(v);
        }
    };
    for p in [FLASH4, FLASH5, MX] {
        let page = W::new(p).page(&|w| w.layer("a", &W::normal, &|w| {
            w.frame(5, 0, "one", &W::squares, &unknown, &nothing);
            w.frame(2, 0, "two", &W::empty, &unknown, &nothing);
        }));
        let (doc, report) = open(p, page);
        let k = &doc.scenes[0].timeline.layers[0].keyframes;
        assert_eq!(k.iter().map(|k| (k.start, k.duration, k.elements.len())).collect::<Vec<_>>(), [(0, 5, 3), (5, 2, 0)]);
        assert_eq!(report.skipped.get("frame actions stored as a list, from Flash 5 and earlier (left out)"), Some(&2));
    }
}

#[test]
fn scripts_from_before_actionscript_3_are_kept_as_what_they_are() {
    for p in [MX, MX2004] {
        let page = W::new(p).page(&|w| w.layer("a", &W::normal, &|w| w.frame(1, 0, "", &W::empty, &|w| w.script("stop();"), &nothing)));
        let (doc, report) = open(p, page);
        assert!(doc.scenes[0].timeline.layers[0].keyframes[0].script.is_some());
        assert_eq!(report.kept.get(&format!("frame scripts in {}", anicraft_doc::Language::ActionScript1or2.label())), Some(&1));
    }
}

#[test]
fn flash_5_layers_name_their_guide_and_their_mask() {
    // Bottom first: a masked layer written with its mask in place, then the mask, a guided
    // layer written with its guide in place, then the guide.
    let place = |kind: u8, guide: Objects, mask: Objects, is_mask: u8, w: &mut W| {
        w.out.push(kind);
        guide(w);
        mask(w);
        w.out.push(is_mask);
    };
    let none: Objects = &|w: &mut W| w.u16(0);
    let blank: Objects = &|w: &mut W| w.frame(1, 0, "", &W::empty, &W::no_actions, &nothing);
    let mut numbers = Vec::new();
    let mask: Objects = &|w| w.layer("mask", &|w| place(0, none, none, 1, w), &nothing);
    let guide: Objects = &|w| w.layer("guide", &|w| place(1, none, none, 0, w), &nothing);
    let mut w = W::new(FLASH5);
    // The parents' object numbers: read once, then referred to.
    for _ in 0..2 {
        let refs = numbers.clone();
        let seen = std::cell::RefCell::new(Vec::new());
        w = W::new(FLASH5);
        let layers: Objects = &|w| {
            w.layer("masked", &|w| place(0, none, &|w| {
                seen.borrow_mut().push(w.count);
                mask(w);
            }, 0, w), blank);
            w.u16(refs.first().copied().unwrap_or(1));
            w.layer("guided", &|w| place(2, &|w| {
                seen.borrow_mut().push(w.count);
                guide(w);
            }, none, 0, w), blank);
            w.u16(refs.get(1).copied().unwrap_or(1));
        };
        w.object("CPicPage", FLASH5.page, None, 0, layers);
        numbers = seen.into_inner();
    }
    let (doc, report) = open(FLASH5, w.out);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let layers = &doc.scenes[0].timeline.layers;
    let find = |n: &str| layers.iter().find(|l| l.name == n).unwrap_or_else(|| panic!("no {n}"));
    assert_eq!((find("mask").kind, find("guide").kind), (LayerKind::Mask, LayerKind::Guide));
    assert_eq!(find("masked").parent, Some(find("mask").id));
    assert_eq!(find("guided").parent, Some(find("guide").id));
}

fn texts(doc: &Document) -> Vec<anicraft_doc::TextBlock> {
    doc.scenes[0].timeline.layers[0].keyframes[0].elements.iter().filter_map(|e| match &e.kind {
        ElementKind::Text(t) => Some((**t).clone()),
        _ => None,
    }).collect()
}

#[test]
fn texts_of_every_version_read_with_their_run_link_and_field() {
    for p in [FLASH5, MX, MX2004, CS3] {
        let page = W::new(p).page(&|w| w.layer("a", &W::normal, &|w| w.frame(1, 0, "", &W::empty, &W::no_actions, &|w| {
            w.text(0, "", "d\u{e9}j\u{e0} vu", "page.html");
            if p.base < 4 {
                w.text(0x83, "score", "10", "");
                w.text(0x41, "name", "you", "");
            }
        })));
        let graph = archive::parse(&page).expect("parses");
        let decoded = graph.nodes.iter().filter(|n| matches!(n, Node::Text(_))).count();
        assert_eq!((decoded, graph.resyncs), (if p.base < 4 { 3 } else { 1 }, 0), "{:#04x}", p.contents);
        if anicraft_text::Fonts::get().resolve("").is_none() {
            continue; // no fonts here: texts can't be laid out
        }
        let (doc, report) = open(p, page);
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
        let t = texts(&doc);
        assert_eq!(t[0].text, "d\u{e9}j\u{e0} vu");
        assert!(t[0].field.is_none());
        // Static text starts at its box's corner before Flash 8 (CS3's texts are Flash 8's kind,
        // with a margin); a field keeps its margin inside its box.
        let margin = if p.base < 4 { 0.0 } else { crate::text::GUTTER };
        let at: Vec<_> = doc.scenes[0].timeline.layers[0].keyframes[0].elements.iter().map(|e| e.transform.translation()).collect();
        assert_eq!(at[0], anicraft_geom::Vec2::new(margin, margin), "{:#04x}", p.contents);
        assert!(at[1..].iter().all(|p| *p == anicraft_geom::Vec2::ZERO), "{at:?}");
        let run = &t[0].styled_runs()[0].style;
        assert_eq!((run.size, run.bold, run.url.as_str()), (24.0, true, "page.html"));
        if p.base < 4 {
            let (score, name) = (t[1].field.as_ref().expect("a field"), t[2].field.as_ref().expect("a field"));
            assert_eq!((score.kind, score.variable.as_str(), score.selectable, score.border), (TextKind::Dynamic, "score", false, false));
            assert_eq!((name.kind, name.variable.as_str(), name.selectable, name.border), (TextKind::Input, "name", true, true));
        }
    }
}

#[test]
fn a_group_with_a_moved_point_that_ends_in_a_text_reads_whole() {
    for p in [MX, MX2004, CS3] {
        let page = W::new(p).page(&|w| w.layer("a", &W::normal, &|w| w.frame(1, 0, "", &W::empty, &W::no_actions, &|w| {
            w.object("CPicShape", w.p.frame, Some((300, 400)), 0, &|w| w.text(0, "", "Hi", ""));
            w.squares();
            w.instance("CPicSymbol", 9, 0);
        })));
        let graph = archive::parse(&page).expect("parses");
        assert_eq!(graph.resyncs, 0);
        let group = graph.nodes.iter().find_map(|n| match n {
            Node::Shape(s) => Some(s),
            _ => None,
        }).expect("the group");
        assert!(matches!(group.members.as_slice(), [m] if matches!(graph.node(*m), Some(Node::Text(_)))));
        assert!(group.record.is_some());
        assert!(graph.nodes.iter().any(|n| matches!(n, Node::Instance(_))), "and what follows the group");
    }
}

#[test]
fn a_group_with_a_moved_point_ends_after_an_unread_member() {
    // Flash 4's artwork has no list of cubic hints after it, so none is asked for.
    for p in ALL {
        let page = W::new(p).page(&|w| w.layer("a", &W::normal, &|w| w.frame(1, 0, "", &W::empty, &W::no_actions, &|w| {
            w.object("CPicShape", w.p.frame, Some((300, 400)), 0, &|w| {
                w.instance("CPicSymbol", 9, 0);
                w.object("CPicNewer", 0x7E, None, 0, &nothing);
                w.bytes(&[0x7E; 5]);
            });
            w.squares();
            w.instance("CPicSymbol", 9, 0);
        })));
        let graph = archive::parse(&page).expect("parses");
        let group = graph.nodes.iter().find_map(|n| match n {
            Node::Shape(s) => Some(s),
            _ => None,
        });
        let group = group.unwrap_or_else(|| panic!("{:#04x}: the group", p.contents));
        assert_eq!((group.members.len(), group.record.is_some()), (2, true), "{:#04x}", p.contents);
        assert_eq!(graph.nodes.iter().filter(|n| matches!(n, Node::Instance(_))).count(), 2, "{:#04x}: and what follows the group", p.contents);
    }
}

#[test]
fn a_file_may_hold_symbols_last_saved_by_an_older_version() {
    // CS3 saves only what changed: its scene is its own, the symbol still Flash 5's.
    let file = write(&[("Contents", contents(CS3, None)), ("Page 1", scene(CS3)), ("Symbol 9", symbol(FLASH5))]);
    let (doc, report) = crate::import(&file).expect("opens");
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(doc.library[0].timeline.layers[0].keyframes[0].elements.len(), 3);
}

#[test]
fn one_stream_never_mixes_two_versions() {
    let mut page = scene(FLASH5);
    let at = page.windows(9).position(|w| w == b"CPicLayer").expect("a layer") + 9;
    assert_eq!(page[at], 1);
    page[at] = 2;
    assert!(archive::parse(&page).is_err());
}

#[test]
fn sounds_come_in_from_every_settings_layout() {
    for p in ALL {
        let item = SoundItem { stream: "Media 4", name: "tone", format: 0x0E, samples: 4 };
        let file = write(&[("Contents", contents(p, Some(item))), ("Page 1", scene(p)), ("Symbol 9", symbol(p)), ("Media 4", vec![1, 0, 2, 0, 3, 0, 4, 0])]);
        let (doc, report) = crate::import(&file).expect("opens");
        assert!(report.skipped.is_empty(), "{:#04x}: {:?}", p.contents, report.skipped);
        assert_eq!((doc.sounds.len(), doc.sounds[0].name.as_str(), doc.sounds[0].frames), (1, "tone", 4));
    }
}

#[test]
fn a_name_that_counts_its_closing_nul_still_finds_its_stream() {
    let item = SoundItem { stream: "Media 4\0", name: "tone", format: 0x0E, samples: 1 };
    let file = write(&[("Contents", contents(MX, Some(item))), ("Page 1", scene(MX)), ("Symbol 9", symbol(MX)), ("Media 4", vec![1, 0])]);
    let (doc, _) = crate::import(&file).expect("opens");
    assert_eq!(doc.sounds.len(), 1);
}

#[test]
fn eight_bit_characters_read_as_windows_1252() {
    assert_eq!(ansi(b"caf\xe9 \x80 \x93ok\x94 \x99"), "caf\u{e9} \u{20ac} \u{201c}ok\u{201d} \u{2122}");
}

#[test]
fn a_version_never_seen_is_refused_by_its_number() {
    let mut c = contents(MX, None);
    c[0] = 0x2A;
    let e = crate::import(&write(&[("Contents", c), ("Page 1", scene(MX))])).expect_err("refused");
    assert!(e.to_string().contains("0x2a"), "{e}");
}

#[test]
fn older_documents_cut_short_or_damaged_anywhere_never_panic() {
    for p in ALL {
        let page = W::new(p).page(&|w| w.layer("a", &W::normal, &|w| {
            w.frame(2, 1, "x", &W::squares, &W::no_actions, &|w| {
                w.instance("CPicSymbol", 9, 0);
                if p.contents != CONTENTS_FLASH4 {
                    w.text(0, "", "Hi", "");
                }
            });
            w.frame(1, 0, "", &W::empty, &W::no_actions, &nothing);
        }));
        for cut in 0..page.len() {
            let _ = archive::parse(&page[..cut]);
        }
        for at in 0..page.len() {
            for v in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
                let mut d = page.clone();
                d[at] = v;
                let _ = archive::parse(&d);
            }
        }
        let c = contents(p, None);
        for at in 1..c.len() {
            let mut d = c.clone();
            d[at] ^= 0xFF;
            for d in [d, c[..at].to_vec()] {
                let _ = crate::import(&write(&[("Contents", d), ("Page 1", page.clone())]));
            }
        }
    }
}
