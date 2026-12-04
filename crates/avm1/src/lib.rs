//! Clean-room ActionScript 1.0 & 2.0 (AVM1) compiler and SWF v19 bytecode emitter.
//!
//! Produces verified AVM1 action streams for SWF `DoAction` (tag 12), `DoInitAction` (tag 59),
//! `DefineButton2` `BUTTONCONDACTION` records, and `PlaceObject2`/`PlaceObject3` `CLIPACTIONS`.

#![forbid(unsafe_code)]

mod ast;
pub mod bytecode;
mod codegen;
mod lex;
mod parse;
pub mod verify;

/// One compiled `on (...) { ... }` handler for `DefineButton2` (`BUTTONCONDACTION`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonHandler {
    /// SWF v19 16-bit `BUTTONCONDACTION` condition + keyPress bitfield.
    pub cond_flags: u16,
    /// Verified AVM1 action bytes, terminated by `0x00` (`ActionEndFlag`).
    pub actions: Vec<u8>,
}

/// One compiled `onClipEvent (...) { ... }` handler for `PlaceObject2`/`PlaceObject3` `CLIPACTIONS`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipHandler {
    /// SWF 6+ 32-bit `CLIPEVENTFLAGS` bitfield.
    pub event_flags: u32,
    /// Optional key code when `ClipEventKeyPress` (`0x0002_0000`) is set.
    pub key_code: Option<u8>,
    /// Verified AVM1 action bytes, terminated by `0x00` (`ActionEndFlag`).
    pub actions: Vec<u8>,
}

/// Compile an AS1/AS2 frame script into verified AVM1 bytecode (for `DoAction` tag 12).
pub fn compile_frame_script(source: &str) -> Result<Vec<u8>, String> {
    let stmts = parse::parse_program(source)?;
    let bytes = codegen::compile_stmts(&stmts);
    let issues = verify::verify(&bytes);
    if !issues.is_empty() {
        return Err(format!("AVM1 verification failed: {}", issues.join("; ")));
    }
    Ok(bytes)
}

/// Compile button `on (...) { ... }` handlers into `BUTTONCONDACTION` entries.
pub fn compile_button_handlers(source: &str) -> Result<Vec<ButtonHandler>, String> {
    let handlers = parse::parse_button_handlers(source)?;
    let mut out = Vec::with_capacity(handlers.len());
    for h in handlers {
        let actions = codegen::compile_stmts(&h.body);
        let issues = verify::verify(&actions);
        if !issues.is_empty() {
            return Err(format!("AVM1 button handler verification failed: {}", issues.join("; ")));
        }
        out.push(ButtonHandler { cond_flags: h.cond_flags, actions });
    }
    Ok(out)
}

/// Compile MovieClip `onClipEvent (...) { ... }` handlers into `CLIPACTIONRECORD` entries.
pub fn compile_clip_handlers(source: &str) -> Result<Vec<ClipHandler>, String> {
    let handlers = parse::parse_clip_handlers(source)?;
    let mut out = Vec::with_capacity(handlers.len());
    for h in handlers {
        let actions = codegen::compile_stmts(&h.body);
        let issues = verify::verify(&actions);
        if !issues.is_empty() {
            return Err(format!("AVM1 clip handler verification failed: {}", issues.join("; ")));
        }
        out.push(ClipHandler { event_flags: h.event_flags, key_code: h.key_code, actions });
    }
    Ok(out)
}

/// Compile an AS2 `.as` class file into verified AVM1 `DoInitAction` bytecode.
///
/// Returns `(class_name, actions)`.
pub fn compile_as2_class(source: &str) -> Result<(String, Vec<u8>), String> {
    let class = parse::parse_as2_class(source)?;
    let name = class.name.clone();
    let actions = codegen::compile_class(&class);
    let issues = verify::verify(&actions);
    if !issues.is_empty() {
        return Err(format!("AVM1 class verification failed: {}", issues.join("; ")));
    }
    Ok((name, actions))
}

/// Verify an AVM1 action byte stream structurally. Returns a list of problems (empty = valid).
pub fn verify(bytes: &[u8]) -> Vec<String> {
    verify::verify(bytes)
}
