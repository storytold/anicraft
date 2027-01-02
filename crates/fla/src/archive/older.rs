//! The parts of the object graph that only files from before Flash 8 (or after it) store
//! differently: action settings, and the fields of older layers and instances (ADR 0147).
//!
//! An action block stands on keyframes, buttons and movie clips alike:
//!
//! ```text
//! u32 version (0 Flash 5, 1 MX, 4 MX 2004 and 8, 5 CS3) · u32 kind (0 a list of actions,
//! 1 a script, 2 none; version 0 ends here when there are none) · u32 id · u32 n · n × action ·
//! 4 bytes (version 5) · the script (kind 1: a string)
//! ```
//!
//! Flash 5's Normal Mode kept a list of actions instead of a script. Each is a u32 type and
//! that type's own values. The text Flash showed for them isn't in the file, so [`super::steps`]
//! writes it out again from the values.

use super::steps::{self, Arg};
use super::{Bad, InstanceRec, InstanceClass, LayerRec, Parser, R};
use crate::layout::{INSTANCE_FLASH5, INSTANCE_MX, LAYER_FLASH5};

/// Most actions in one list.
const MAX_ACTIONS: u32 = 1 << 16;
/// The newest action block version read.
const ACTIONS_CS3: u32 = 5;
/// The first byte of a Flash 5 movie clip's own settings, and of a button's.
const SPRITE_EXTRAS_FLASH5: u8 = 0x03;
const BUTTON_EXTRAS_FLASH5: u8 = 0x05;

/// A Flash 4 keyframe's block of one action, around its type: the count and a kind byte before
/// it, and the start of the settings after it.
const FLASH4_ONE: [u8; 5] = [1, 0, 0, 0, 9];
const FLASH4_SETTINGS: [u8; 7] = [1, 0, 0x80, 0xC1, 0, 0, 0];
/// The Flash 4 actions seen: play and stop. They have no settings of their own.
const FLASH4_PLAIN: [u32; 2] = [0x01, 0x02];

/// What an action block holds.
#[derive(Default)]
pub(super) struct Actions {
    pub(super) script: String,
    /// The script was rebuilt from a list of actions.
    pub(super) rebuilt: bool,
    /// Listed actions the rebuilt script can only name.
    pub(super) unknown: usize,
}

/// One value of a listed action.
enum Value {
    Word,
    Text,
}

/// The values behind each action type seen, in order.
fn values(action: u32) -> Option<&'static [Value]> {
    use Value::{Text, Word};
    Some(match action {
        0x00 => &[Word, Word, Text, Text, Word],
        0x01 | 0x02 | 0x04 | 0x0C | 0x0E | 0x10 | 0x12 | 0x13 | 0x33 => &[],
        0x0A => &[Word, Text, Text, Word],
        0x0B => &[Word, Word, Word],
        0x0D => &[Word, Word],
        0x0F | 0x11 | 0x1C | 0x29 => &[Word, Text],
        0x18 => &[Word, Text, Word, Text, Word],
        0x32 => &[Word, Text, Word],
        _ => return None,
    })
}

impl Parser<'_> {
    pub(super) fn actions(&mut self) -> R<Actions> {
        let (version, kind) = (self.u32()?, self.u32()?);
        if version == 0 && kind == 2 {
            return Ok(Actions::default());
        }
        if version > ACTIONS_CS3 || kind > 2 {
            return Err(Bad);
        }
        self.skip(4)?; // an id
        let n = self.u32()?;
        if n > MAX_ACTIONS {
            return Err(Bad);
        }
        let mut listed = Vec::new();
        for _ in 0..n {
            let action = self.u32()?;
            let args = values(action)
                .ok_or(Bad)?
                .iter()
                .map(|value| match value {
                    Value::Word => self.u32().map(Arg::Word),
                    Value::Text => self.string().map(Arg::Text),
                })
                .collect::<R<Vec<_>>>()?;
            listed.push((action, args));
        }
        if version >= ACTIONS_CS3 {
            self.skip(4)?;
        }
        if kind == 1 {
            return Ok(Actions { script: self.string()?, ..Actions::default() });
        }
        if listed.is_empty() {
            return Ok(Actions::default());
        }
        let (script, unknown) = steps::script(&listed);
        Ok(Actions { script, rebuilt: true, unknown })
    }

    /// The script of a Flash 4 keyframe that only plays or stops. The rest of its block isn't
    /// decoded, so the caller finds the next record itself; any other block gives `None`.
    pub(super) fn flash4_action(&mut self) -> Option<String> {
        let before = self.snap();
        let read = (|| -> R<u32> {
            let head = self.take(FLASH4_ONE.len())? == FLASH4_ONE;
            let action = self.u32()?;
            let known = head && FLASH4_PLAIN.contains(&action) && self.take(FLASH4_SETTINGS.len())? == FLASH4_SETTINGS;
            if known { Ok(action) } else { Err(Bad) }
        })();
        self.restore(before);
        read.ok().map(|action| steps::script(&[(action, Vec::new())]).0)
    }

    /// A layer's type and the layer it sits under, for the layer kind `version`. Flash 4 and 5
    /// name a guide and a mask apart; a layer under both keeps the guide, which sits under the
    /// mask itself.
    pub(super) fn layer_place(&mut self, version: u8, rec: &mut LayerRec) -> R<()> {
        let kind = self.u8()?;
        if version != LAYER_FLASH5 {
            rec.kind = kind;
            rec.parent = self.obj(None)?;
            return self.skip(2);
        }
        let guide = self.obj(None)?;
        let mask = self.obj(None)?;
        rec.kind = match (self.u8()?, kind) {
            (0, 1) => 1,
            (0, _) => 0, // 2: a guided layer, which its parent says
            _ => 4,
        };
        rec.parent = guide.or(mask);
        Ok(())
    }

    /// The end of an instance of kind `version` from Flash MX or before, after its library item
    /// id, and its class's own settings.
    pub(super) fn older_instance_end(&mut self, version: u8, rec: &mut InstanceRec) -> R<()> {
        self.skip(2)?;
        if version == INSTANCE_FLASH5 {
            self.skip(11)?;
        }
        match rec.class {
            InstanceClass::Graphic => return Ok(()),
            // Only Flash 5's own settings were seen.
            _ if version == INSTANCE_MX => return Err(Bad),
            _ => {}
        }
        let want = if rec.class == InstanceClass::Button { BUTTON_EXTRAS_FLASH5 } else { SPRITE_EXTRAS_FLASH5 };
        if self.u8()? != want {
            return Err(Bad);
        }
        let actions = self.actions()?;
        rec.script = actions.script;
        if rec.class == InstanceClass::Button {
            rec.track_as_menu = self.u8()? != 0;
            return Ok(());
        }
        let name = self.string()?;
        if !name.trim().is_empty() {
            rec.name = name;
        }
        self.skip(4)?; // 1 on every one seen
        self.string().map(|_| ()) // empty on every one seen
    }
}
