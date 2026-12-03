//! Code snippets (#732): small pieces of ActionScript 3.0 an artist can drop into a frame
//! script, built-in and their own.
//!
//! A snippet is a name, a one-line description, a topic, a language and some code. The
//! built-ins are AniCraft's own, written for this feature: each one compiles in the
//! ActionScript 3.0 subset the player runs (ADR 0052), which a test checks. A snippet that acts
//! on an instance writes [`PLACEHOLDER`] where the instance's name goes; `snippets.insert`
//! fills it in and refuses one without a name.
//!
//! Snippets are grouped by language (`ActionScript 3.0`, the one the player runs) and then by
//! topic. The built-ins are read-only. Your own belong to the session, like brushes (ADR 0068),
//! survive New and Open, and the desktop app keeps them in its preferences; a snippet file moves
//! them between computers (`snippets.export`/`_import`, JSON through [`crate::vfs`]).

use crate::{EngineError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Most snippets of the user's own.
pub const MAX_USER_SNIPPETS: usize = 200;
/// Longest snippet name, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// Longest topic name, in characters.
pub const MAX_TOPIC_CHARS: usize = 40;
/// Longest one-line description kept.
pub const MAX_DESCRIPTION_CHARS: usize = 200;
/// Largest snippet code, in bytes.
pub const MAX_CODE_BYTES: usize = 64 * 1024;
/// Largest snippet file read.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// What a snippet file says it is.
pub const FILE_FORMAT: &str = "anicraft-snippets";
pub const FILE_VERSION: u32 = 1;
/// Where an instance's name goes in a snippet's code.
pub const PLACEHOLDER: &str = "{{instance}}";
/// The topic a snippet of the user's has until it is given another.
pub const DEFAULT_TOPIC: &str = "My snippets";
/// The language key the player runs (ADR 0013).
pub const DEFAULT_LANGUAGE: &str = "actionscript3";

/// The languages snippets are grouped by: `(key, name)`.
pub const LANGUAGES: [(&str, &str); 1] = [("actionscript3", "ActionScript 3.0")];

/// The built-ins' topics, in the order the library shows them.
pub const TOPICS: [&str; 4] = ["Timeline Navigation", "Actions", "Events", "Animation"];

/// A built-in snippet: AniCraft's own, written for this feature.
#[derive(Clone, Copy, Debug)]
pub struct Builtin {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub topic: &'static str,
    pub code: &'static str,
}

impl Builtin {
    pub fn needs_instance(&self) -> bool {
        self.code.contains(PLACEHOLDER)
    }
}

/// The built-in snippets, in the order the library shows them.
pub const BUILTIN: [Builtin; 14] = [
    Builtin {
        key: "stop",
        name: "Stop at this frame",
        description: "Holds the playhead on this frame.",
        topic: "Timeline Navigation",
        code: "stop();",
    },
    Builtin {
        key: "play",
        name: "Play from here",
        description: "Carries on playing from here.",
        topic: "Timeline Navigation",
        code: "play();",
    },
    Builtin {
        key: "goto_play",
        name: "Go to a frame and play",
        description: "Jumps to a frame and plays on. Change 1 to the frame you want.",
        topic: "Timeline Navigation",
        code: "gotoAndPlay(1);",
    },
    Builtin {
        key: "goto_stop",
        name: "Go to a frame and stop",
        description: "Jumps to a frame and holds it. Change 1 to the frame you want.",
        topic: "Timeline Navigation",
        code: "gotoAndStop(1);",
    },
    Builtin {
        key: "next_frame",
        name: "Go to the next frame",
        description: "Moves the playhead on one frame.",
        topic: "Timeline Navigation",
        code: "nextFrame();",
    },
    Builtin {
        key: "prev_frame",
        name: "Go to the previous frame",
        description: "Moves the playhead back one frame.",
        topic: "Timeline Navigation",
        code: "prevFrame();",
    },
    Builtin {
        key: "trace",
        name: "Trace a message",
        description: "Writes a message to Output while the movie plays.",
        topic: "Actions",
        code: "trace(\"Hello from AniCraft\");",
    },
    Builtin {
        key: "toggle_visible",
        name: "Toggle an instance's visibility",
        description: "Shows or hides an instance each time this frame runs.",
        topic: "Actions",
        code: "{{instance}}.visible = !{{instance}}.visible;",
    },
    Builtin {
        key: "click_goto",
        name: "Click an instance to go to a frame",
        description: "When the instance is clicked, goes to frame 1 and stops. Change 1 to your frame.",
        topic: "Events",
        code: "{{instance}}.addEventListener(MouseEvent.CLICK, onClick);\n\nfunction onClick(e:MouseEvent):void {\n    gotoAndStop(1);\n}",
    },
    Builtin {
        key: "key_press",
        name: "Key press handler",
        description: "Listens for a key press on the stage. Space plays; change 32 to another key code.",
        topic: "Events",
        code: "stage.addEventListener(KeyboardEvent.KEY_DOWN, onKeyDown);\n\nfunction onKeyDown(e:KeyboardEvent):void {\n    if (e.keyCode == 32) {\n        play();\n    }\n}",
    },
    Builtin {
        key: "enter_frame",
        name: "Run code on every frame",
        description: "Runs code on every frame. Add your code inside the function.",
        topic: "Events",
        code: "addEventListener(Event.ENTER_FRAME, eachFrame);\n\nfunction eachFrame(e:Event):void {\n    trace(currentFrame);\n}",
    },
    Builtin {
        key: "move_enter_frame",
        name: "Move an instance every frame",
        description: "Moves an instance 2 pixels right on every frame.",
        topic: "Animation",
        code: "{{instance}}.addEventListener(Event.ENTER_FRAME, moveEachFrame);\n\nfunction moveEachFrame(e:Event):void {\n    {{instance}}.x = {{instance}}.x + 2;\n}",
    },
    Builtin {
        key: "fade_out",
        name: "Fade an instance out",
        description: "Fades an instance out and stops the listener once it is invisible.",
        topic: "Animation",
        code: "{{instance}}.addEventListener(Event.ENTER_FRAME, fadeOut);\n\nfunction fadeOut(e:Event):void {\n    {{instance}}.alpha = {{instance}}.alpha - 0.02;\n    if ({{instance}}.alpha <= 0) {\n        {{instance}}.removeEventListener(Event.ENTER_FRAME, fadeOut);\n    }\n}",
    },
    Builtin {
        key: "spin",
        name: "Turn an instance every frame",
        description: "Turns an instance 4 degrees on every frame.",
        topic: "Animation",
        code: "{{instance}}.addEventListener(Event.ENTER_FRAME, spin);\n\nfunction spin(e:Event):void {\n    {{instance}}.rotation = {{instance}}.rotation + 4;\n}",
    },
];

/// A snippet as the library lists it: a built-in's key or a user snippet's name for `id`.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub description: String,
    /// A [`LANGUAGES`] key.
    pub language: String,
    pub topic: String,
    pub code: String,
    pub needs_instance: bool,
    pub builtin: bool,
}

impl Entry {
    pub fn json(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "language": self.language,
            "topic": self.topic,
            "code": self.code,
            "needs_instance": self.needs_instance,
            "builtin": self.builtin,
        })
    }
}

/// A snippet of the user's own, as a file and the preferences keep it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSnippet {
    pub name: String,
    pub description: String,
    pub language: String,
    pub topic: String,
    pub code: String,
    pub needs_instance: bool,
}

impl Default for UserSnippet {
    fn default() -> Self {
        UserSnippet {
            name: String::new(),
            description: String::new(),
            language: DEFAULT_LANGUAGE.to_string(),
            topic: DEFAULT_TOPIC.to_string(),
            code: String::new(),
            needs_instance: false,
        }
    }
}

impl UserSnippet {
    /// The values cleaned for the library: one-line names and topics, code inside its limit,
    /// `needs_instance` read from the code, and a language this build knows.
    pub fn sanitized(mut self) -> UserSnippet {
        self.name = clean_name(&self.name).unwrap_or_default();
        self.description = clean_line(&self.description, MAX_DESCRIPTION_CHARS);
        self.topic = clean_topic(&self.topic);
        if !is_language(&self.language) {
            self.language = DEFAULT_LANGUAGE.to_string();
        }
        if self.code.len() > MAX_CODE_BYTES {
            let mut end = MAX_CODE_BYTES;
            while end > 0 && !self.code.is_char_boundary(end) {
                end -= 1;
            }
            self.code.truncate(end);
        }
        self.needs_instance = self.code.contains(PLACEHOLDER);
        self
    }

    fn entry(&self) -> Entry {
        Entry {
            id: self.name.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            language: self.language.clone(),
            topic: self.topic.clone(),
            code: self.code.clone(),
            needs_instance: self.needs_instance,
            builtin: false,
        }
    }
}

/// A name as kept: trimmed, one line, at most [`MAX_NAME_CHARS`] characters; `None` when empty.
pub fn clean_name(s: &str) -> Option<String> {
    let t = clean_line(s, MAX_NAME_CHARS);
    (!t.is_empty()).then_some(t)
}

/// A one-line string: control characters become spaces, runs are trimmed and it is cut to
/// `max` characters.
fn clean_line(s: &str, max: usize) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect::<String>().trim().to_string()
}

/// A topic as kept: one line and at most [`MAX_TOPIC_CHARS`] characters, else [`DEFAULT_TOPIC`].
pub fn clean_topic(s: &str) -> String {
    let t = clean_line(s, MAX_TOPIC_CHARS);
    if t.is_empty() { DEFAULT_TOPIC.to_string() } else { t }
}

/// Whether `key` is a language this build groups snippets by.
pub fn is_language(key: &str) -> bool {
    LANGUAGES.iter().any(|(k, _)| *k == key)
}

/// A language's name as the library shows it.
pub fn language_name(key: &str) -> Option<&'static str> {
    LANGUAGES.iter().find(|(k, _)| *k == key).map(|(_, n)| *n)
}

/// Whether two snippet names are the same (case doesn't matter).
fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether `name` is a built-in snippet's key or name.
pub fn is_builtin_name(name: &str) -> bool {
    BUILTIN.iter().any(|b| same_name(b.key, name) || same_name(b.name, name))
}

/// A built-in by key or name.
pub fn builtin(name: &str) -> Option<Entry> {
    BUILTIN.iter().find(|b| b.key == name || same_name(b.name, name)).map(|b| Entry {
        id: b.key.to_string(),
        name: b.name.to_string(),
        description: b.description.to_string(),
        language: DEFAULT_LANGUAGE.to_string(),
        topic: b.topic.to_string(),
        code: b.code.to_string(),
        needs_instance: b.needs_instance(),
        builtin: true,
    })
}

/// The user's own snippets, in the order they were saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SnippetLibrary {
    user: Vec<UserSnippet>,
}

/// A snippet file.
#[derive(Serialize, Deserialize)]
struct SnippetFile {
    format: String,
    version: u32,
    snippets: Vec<Value>,
}

impl SnippetLibrary {
    pub fn user(&self) -> &[UserSnippet] {
        &self.user
    }

    pub fn is_empty(&self) -> bool {
        self.user.is_empty()
    }

    /// The user's snippet called `name` (any case).
    pub fn find(&self, name: &str) -> Option<&UserSnippet> {
        self.user.iter().find(|s| same_name(&s.name, name))
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.user.iter().position(|s| same_name(&s.name, name))
    }

    /// A library from untrusted entries (preferences, a file): bad entries and names skipped,
    /// values cleaned, names made unique, at most [`MAX_USER_SNIPPETS`].
    pub fn from_values(values: impl IntoIterator<Item = Value>) -> SnippetLibrary {
        let mut lib = SnippetLibrary::default();
        for v in values.into_iter().take(MAX_USER_SNIPPETS * 4) {
            if let Ok(s) = serde_json::from_value::<UserSnippet>(v) {
                let _ = lib.add_unique(s);
            }
        }
        lib
    }

    /// The same library with every entry cleaned (after deserializing preferences).
    pub fn sanitized(self) -> SnippetLibrary {
        SnippetLibrary::from_values(self.user.into_iter().filter_map(|s| serde_json::to_value(s).ok()))
    }

    /// Saves `snippet`: `from` names one of the user's to replace (and perhaps rename); without
    /// it, a snippet of that name is replaced or a new one added. Returns its name and whether
    /// one was replaced. Built-ins are read-only, so their names are refused.
    pub fn save(&mut self, snippet: UserSnippet, from: Option<&str>) -> Result<(String, bool)> {
        let snippet = snippet.sanitized();
        let name = clean_name(&snippet.name).ok_or_else(|| EngineError::Param("a snippet needs a name".into()))?;
        if is_builtin_name(&name) {
            return Err(EngineError::Param(format!("'{name}' is a built-in snippet; save yours under another name")));
        }
        let replace = match from {
            Some(old) => Some(self.position(old).ok_or_else(|| EngineError::Param(format!("you have no snippet named '{old}'")))?),
            None => self.position(&name),
        };
        if let Some(i) = replace {
            if self.position(&name).is_some_and(|j| j != i) {
                return Err(EngineError::Param(format!("you already have a snippet named '{name}'")));
            }
            if let Some(slot) = self.user.get_mut(i) {
                *slot = UserSnippet { name: name.clone(), ..snippet };
            }
            return Ok((name, true));
        }
        if self.user.len() >= MAX_USER_SNIPPETS {
            return Err(EngineError::State(format!("you have {MAX_USER_SNIPPETS} snippets already; delete some first")));
        }
        self.user.push(UserSnippet { name: name.clone(), ..snippet });
        Ok((name, false))
    }

    /// Adds `snippet`, renaming it ("Name 2", "Name 3", …) if the name is taken or built-in.
    /// Returns its name. For files and preferences.
    pub fn add_unique(&mut self, snippet: UserSnippet) -> Result<String> {
        let snippet = snippet.sanitized();
        let base = clean_name(&snippet.name).ok_or_else(|| EngineError::Param("a snippet needs a name".into()))?;
        let taken = |lib: &SnippetLibrary, n: &str| is_builtin_name(n) || lib.position(n).is_some();
        let mut name = base.clone();
        let mut k = 2;
        while taken(self, &name) {
            if k > MAX_USER_SNIPPETS + 10 {
                return Err(EngineError::State("too many snippets of that name".into()));
            }
            let suffix = format!(" {k}");
            name = format!("{}{suffix}", base.chars().take(MAX_NAME_CHARS.saturating_sub(suffix.chars().count())).collect::<String>().trim_end());
            k += 1;
        }
        if self.user.len() >= MAX_USER_SNIPPETS {
            return Err(EngineError::State(format!("you have {MAX_USER_SNIPPETS} snippets already; delete some first")));
        }
        self.user.push(UserSnippet { name: name.clone(), ..snippet });
        Ok(name)
    }

    /// Deletes a snippet of the user's. Built-ins are read-only.
    pub fn delete(&mut self, name: &str) -> Result<UserSnippet> {
        if is_builtin_name(name) {
            return Err(EngineError::Param(format!("'{name}' is a built-in snippet: built-in snippets can't be deleted")));
        }
        let i = self.position(name).ok_or_else(|| EngineError::Param(format!("you have no snippet named '{name}'")))?;
        Ok(self.user.remove(i))
    }

    /// Every snippet the library lists, built-ins first.
    pub fn entries(&self) -> Vec<Entry> {
        let mut out: Vec<Entry> = BUILTIN
            .iter()
            .map(|b| Entry {
                id: b.key.to_string(),
                name: b.name.to_string(),
                description: b.description.to_string(),
                language: DEFAULT_LANGUAGE.to_string(),
                topic: b.topic.to_string(),
                code: b.code.to_string(),
                needs_instance: b.needs_instance(),
                builtin: true,
            })
            .collect();
        out.extend(self.user.iter().map(UserSnippet::entry));
        out
    }

    /// The snippet `id` names: a built-in's key or name, or one of the user's by name.
    pub fn entry(&self, id: &str) -> Option<Entry> {
        builtin(id).or_else(|| self.find(id).map(UserSnippet::entry))
    }

    /// A snippet file holding `snippets`.
    pub fn file_json(snippets: &[UserSnippet]) -> String {
        let f = SnippetFile { format: FILE_FORMAT.into(), version: FILE_VERSION, snippets: snippets.iter().filter_map(|s| serde_json::to_value(s).ok()).collect() };
        serde_json::to_string_pretty(&f).unwrap_or_default()
    }

    /// The snippets in a snippet file (bad entries skipped; values cleaned).
    pub fn parse_file(text: &str) -> Result<Vec<UserSnippet>> {
        let f: SnippetFile = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| EngineError::Param(format!("not a snippet file: {e}")))?;
        if f.format != FILE_FORMAT {
            return Err(EngineError::Param(format!("not a snippet file (its format is '{}')", f.format.chars().take(40).collect::<String>())));
        }
        if f.version > FILE_VERSION {
            return Err(EngineError::Param(format!("this snippet file is version {}, newer than this AniCraft reads ({FILE_VERSION})", f.version)));
        }
        Ok(f.snippets.into_iter().take(MAX_USER_SNIPPETS * 4).filter_map(|v| serde_json::from_value::<UserSnippet>(v).ok()).map(UserSnippet::sanitized).filter(|s| !s.name.is_empty()).collect())
    }
}

/// A topic's snippets, as the library shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct TopicGroup {
    pub name: String,
    pub snippets: Vec<Entry>,
}

/// A language's topics, as the library shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct LanguageGroup {
    /// A [`LANGUAGES`] key.
    pub key: String,
    pub name: String,
    pub topics: Vec<TopicGroup>,
}

/// Every snippet grouped by language and topic: the built-ins' topics in their order, then
/// the user's topics by name, and built-ins before the user's own within a topic.
pub fn tree(lib: &SnippetLibrary) -> Vec<LanguageGroup> {
    let all = lib.entries();
    let mut out = Vec::with_capacity(LANGUAGES.len());
    for (key, name) in LANGUAGES {
        let in_language: Vec<&Entry> = all.iter().filter(|e| e.language == key).collect();
        let mut topics: Vec<String> = TOPICS.iter().map(|t| (*t).to_string()).collect();
        let mut others: Vec<String> = in_language.iter().map(|e| e.topic.clone()).filter(|t| !topics.contains(t)).collect();
        others.sort_by_key(|t| t.to_lowercase());
        others.dedup_by(|a, b| same_name(a, b));
        topics.extend(others);
        let mut groups = Vec::new();
        for topic in topics {
            let snippets: Vec<Entry> = in_language.iter().filter(|e| e.topic == topic).map(|e| (*e).clone()).collect();
            if !snippets.is_empty() {
                groups.push(TopicGroup { name: topic, snippets });
            }
        }
        out.push(LanguageGroup { key: key.to_string(), name: name.to_string(), topics: groups });
    }
    out
}

/// `text` with `code` inserted at character index `at`, on lines of its own, and the index just
/// after the inserted code (where the caret goes).
pub fn insert_at(text: &str, code: &str, at: usize) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let at = at.min(chars.len());
    let mut out = String::with_capacity(text.len() + code.len() + 2);
    out.extend(&chars[..at]);
    let mut prefix = 0;
    if at > 0 && chars.get(at - 1) != Some(&'\n') {
        out.push('\n');
        prefix = 1;
    }
    out.push_str(code);
    let caret = at + prefix + code.chars().count();
    if at < chars.len() && chars.get(at) != Some(&'\n') && !code.ends_with('\n') {
        out.push('\n');
    }
    out.extend(&chars[at..]);
    (out, caret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_snippet_compiles_in_the_actionscript_subset() {
        let codes: Vec<&str> = BUILTIN.iter().map(|b| b.code).collect();
        for b in BUILTIN {
            let code = b.code.replace(PLACEHOLDER, "hero");
            anicraft_doc::actions::as3::compile(&code).unwrap_or_else(|p| panic!("{} does not compile: {p:?}", b.key));
            assert!(b.needs_instance() == b.code.contains(PLACEHOLDER), "{}", b.key);
            assert!(!b.name.is_empty() && !b.description.is_empty() && TOPICS.contains(&b.topic), "{}", b.key);
            assert_eq!(codes.iter().filter(|c| **c == b.code).count(), 1, "{} repeats another snippet's code", b.key);
        }
        assert_eq!(BUILTIN.len(), 14);
        let keys: Vec<&str> = BUILTIN.iter().map(|b| b.key).collect();
        assert_eq!(keys.iter().collect::<std::collections::BTreeSet<_>>().len(), keys.len(), "keys are unique");
        for key in ["stop", "play", "goto_play", "goto_stop", "click_goto", "key_press", "enter_frame", "move_enter_frame", "trace"] {
            assert!(builtin(key).is_some(), "{key}");
        }
    }

    #[test]
    fn insertion_is_on_its_own_lines_and_returns_the_caret() {
        let (text, caret) = insert_at("", "stop();", 0);
        assert_eq!((text.as_str(), caret), ("stop();", 7));
        let (text, caret) = insert_at("play();", "stop();", 7);
        assert_eq!(text, "play();\nstop();");
        assert_eq!(caret, text.chars().count(), "the caret is after the code, before a line added after it");
        let (text, caret) = insert_at("stop();\nplay();", "trace(1);", 0);
        assert_eq!(text, "trace(1);\nstop();\nplay();");
        assert_eq!(caret, 9);
    }

    #[test]
    fn saving_renaming_and_deleting_user_snippets() {
        let mut lib = SnippetLibrary::default();
        let mine = |name: &str, code: &str| UserSnippet { name: name.into(), code: code.into(), ..UserSnippet::default() };
        assert!(!lib.save(mine("  My stop \n", "stop();"), None).unwrap().1);
        let saved = lib.user().first().expect("one saved snippet");
        assert_eq!(saved.name, "My stop");
        assert!(lib.save(mine("my STOP", "play();"), None).unwrap().1, "same name replaces");
        assert_eq!(lib.user().len(), 1);
        assert!(lib.save(mine("Stop at this frame", "stop();"), None).is_err(), "a built-in's name");
        assert!(lib.save(mine(" ", "stop();"), None).is_err());
        let (name, replaced) = lib.save(mine("My stop", "stop();"), Some("my stop")).unwrap();
        assert_eq!((name.as_str(), replaced), ("My stop", true));
        assert!(lib.save(mine("Other", "stop();"), Some("missing")).is_err());
        let (name, replaced) = lib.save(mine("Other", "play();"), Some("My stop")).unwrap();
        assert_eq!((name.as_str(), replaced, lib.user().len()), ("Other", true, 1), "renamed in place");
        assert!(lib.save(mine("Other", "stop();"), Some("Other")).is_ok(), "replacing itself is fine");
        assert_eq!((lib.user()[0].name.as_str(), lib.user()[0].needs_instance), ("Other", false));
        assert_eq!(lib.add_unique(mine("Other", "trace(1);")).unwrap(), "Other 2");
        assert_eq!(lib.add_unique(mine("stop", "trace(2);")).unwrap(), "stop 2", "a built-in's key gets a number");
        assert!(lib.delete("Stop at this frame").is_err(), "built-ins are read-only");
        assert_eq!(lib.delete("other 2").unwrap().name, "Other 2");
        assert!(lib.delete("Other 2").is_err());
    }

    #[test]
    fn snippet_files_round_trip_and_reject_junk() {
        let mut lib = SnippetLibrary::default();
        let a = UserSnippet { name: "A".into(), topic: "My snippets".into(), code: "{{instance}}.visible = true;".into(), needs_instance: true, description: "Shows it.".into(), ..UserSnippet::default() };
        lib.add_unique(a.clone()).unwrap();
        lib.add_unique(UserSnippet { name: "B".into(), code: "stop();".into(), ..UserSnippet::default() }).unwrap();
        let text = SnippetLibrary::file_json(lib.user());
        assert_eq!(SnippetLibrary::parse_file(&text).unwrap(), lib.user());
        assert_eq!(SnippetLibrary::parse_file(&format!("\u{feff}{text}")).unwrap(), lib.user());
        assert!(SnippetLibrary::parse_file("{}").is_err());
        assert!(SnippetLibrary::parse_file(r#"{"format": "other", "version": 1, "snippets": []}"#).is_err());
        assert!(SnippetLibrary::parse_file(r#"{"format": "anicraft-snippets", "version": 99, "snippets": []}"#).is_err());
        let got = SnippetLibrary::parse_file(r#"{"format": "anicraft-snippets", "version": 1, "snippets": [7, {"name": ""}, {"name": "Old", "code": "play();", "topic": "", "language": "other", "description": "  Two\nlines  "}]}"#).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].topic.as_str(), got[0].language.as_str(), got[0].description.as_str()), (DEFAULT_TOPIC, DEFAULT_LANGUAGE, "Two lines"));
        // Preferences: the library as a list; a built-in's name is renamed.
        let lib = SnippetLibrary::from_values(serde_json::from_str::<Vec<Value>>(&serde_json::to_string(lib.user()).unwrap()).unwrap());
        assert_eq!(lib.user().len(), 2);
    }

    #[test]
    fn the_tree_groups_by_language_and_topic() {
        let mut lib = SnippetLibrary::default();
        lib.add_unique(UserSnippet { name: "Mine".into(), topic: "Tricks".into(), code: "stop();".into(), ..UserSnippet::default() }).unwrap();
        let tree = tree(&lib);
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].name, "ActionScript 3.0");
        let topics: Vec<&str> = tree[0].topics.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(topics, ["Timeline Navigation", "Actions", "Events", "Animation", "Tricks"]);
        assert!(tree[0].topics[0].snippets.iter().all(|s| s.builtin));
        assert_eq!(tree[0].topics[4].snippets[0].id, "Mine");
    }
}
