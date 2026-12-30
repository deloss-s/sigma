//! Every command with its name and keys. The menus, the shortcuts and the search all read this list.

use egui::{Key, Modifiers};

use super::canvas::Tool;
use crate::editor::{Edge, Order};
use crate::model::BoolOp;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    New,
    Open,
    SaveCopy,
    ImportFile,
    PlaceImage,
    CloseTab,
    ExportSelection,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PasteHere,
    CopySvg,
    CopyPng,
    CopyProps,
    PasteProps,
    Duplicate,
    Delete,
    SelectAll,
    SelectNone,
    SelectChildren,
    SelectParent,
    NextSibling,
    PreviousSibling,
    Rename,
    ZoomIn,
    ZoomOut,
    Zoom100,
    ZoomFit,
    ZoomSelection,
    PixelGrid,
    LayoutGrids,
    Rulers,
    SnapObjects,
    SnapPixels,
    HidePanels,
    Theme,
    Group,
    Ungroup,
    FrameSelection,
    AutoLayout,
    Component,
    Detach,
    ResetInstance,
    MainComponent,
    Mask,
    Bool(BoolOp),
    Flatten,
    OutlineStroke,
    EditObject,
    FlipH,
    FlipV,
    Rotate90,
    ShowHide,
    LockUnlock,
    SwapFillStroke,
    RemoveFill,
    RemoveStroke,
    Order(Order),
    Align(Edge),
    DistributeH,
    DistributeV,
    TidyUp,
    Bold,
    Italic,
    Underline,
    Strike,
    Bigger,
    Smaller,
    Tool(Tool),
    QuickActions,
    Shortcuts,
}

use Cmd::*;

pub struct Entry {
    pub cmd: Cmd,
    pub name: &'static str,
    /// Written as on a Mac: ⌘ ⇧ ⌥ ⌃ and the key. Several variants go with a space between.
    pub keys: &'static str,
    pub group: &'static str,
}

const fn e(cmd: Cmd, name: &'static str, keys: &'static str, group: &'static str) -> Entry {
    Entry { cmd, name, keys, group }
}

pub const ALL: &[Entry] = &[
    e(New, "New design file", "⌘N ⌘T", "File"),
    e(Open, "Open…", "⌘O", "File"),
    e(SaveCopy, "Save as…", "⌘⇧S", "File"),
    e(ImportFile, "Import image or SVG…", "", "File"),
    e(PlaceImage, "Place image…", "⌘⇧K", "File"),
    e(ExportSelection, "Export…", "⌘⇧E", "File"),
    e(CloseTab, "Close tab", "⌘W", "File"),
    e(Undo, "Undo", "⌘Z", "Edit"),
    e(Redo, "Redo", "⌘⇧Z", "Edit"),
    e(Cut, "Cut", "⌘X", "Edit"),
    e(Copy, "Copy", "⌘C", "Edit"),
    e(Paste, "Paste", "⌘V", "Edit"),
    e(PasteHere, "Paste in place", "⌘⇧V", "Edit"),
    e(CopySvg, "Copy as SVG", "", "Edit"),
    e(CopyPng, "Copy as PNG", "⌘⇧C", "Edit"),
    e(CopyProps, "Copy properties", "⌘⌥C", "Edit"),
    e(PasteProps, "Paste properties", "⌘⌥V", "Edit"),
    e(Duplicate, "Duplicate", "⌘D", "Edit"),
    e(Delete, "Delete", "⌫ ⌦", "Edit"),
    e(Rename, "Rename", "⌘R", "Edit"),
    e(SelectAll, "Select all", "⌘A", "Select"),
    e(SelectNone, "Select none", "", "Select"),
    e(SelectChildren, "Select children", "↩", "Select"),
    e(SelectParent, "Select parent", "⇧↩ \\", "Select"),
    e(NextSibling, "Select next sibling", "⇥", "Select"),
    e(PreviousSibling, "Select previous sibling", "⇧⇥", "Select"),
    e(ZoomIn, "Zoom in", "⌘+ ⌘= +", "View"),
    e(ZoomOut, "Zoom out", "⌘- -", "View"),
    e(Zoom100, "Zoom to 100%", "⌘0 ⇧0", "View"),
    e(ZoomFit, "Zoom to fit", "⇧1", "View"),
    e(ZoomSelection, "Zoom to selection", "⇧2", "View"),
    e(PixelGrid, "Pixel grid", "⇧'", "View"),
    e(LayoutGrids, "Layout guides", "⇧G", "View"),
    e(Rulers, "Rulers", "⇧R", "View"),
    e(SnapObjects, "Snap to objects", "", "View"),
    e(SnapPixels, "Snap to pixels", "⌘⇧'", "View"),
    e(HidePanels, "Show/hide panels", "⌘\\", "View"),
    e(Theme, "Light/dark theme", "", "View"),
    e(Group, "Group selection", "⌘G", "Object"),
    e(Ungroup, "Ungroup selection", "⌘⇧G ⌘⌫", "Object"),
    e(FrameSelection, "Frame selection", "⌘⌥G", "Object"),
    e(AutoLayout, "Add/remove auto layout", "⇧A", "Object"),
    e(Component, "Create component", "⌘⌥K", "Object"),
    e(Detach, "Detach instance", "⌘⌥B", "Object"),
    e(ResetInstance, "Reset instance", "", "Object"),
    e(MainComponent, "Go to main component", "", "Object"),
    e(Mask, "Use as mask", "⌃⌘M", "Object"),
    e(Bool(BoolOp::Union), "Union", "⌥⇧U", "Object"),
    e(Bool(BoolOp::Subtract), "Subtract", "⌥⇧S", "Object"),
    e(Bool(BoolOp::Intersect), "Intersect", "⌥⇧I", "Object"),
    e(Bool(BoolOp::Exclude), "Exclude", "⌥⇧E", "Object"),
    e(Flatten, "Flatten", "⌘E", "Object"),
    e(OutlineStroke, "Outline stroke", "⌘⌥O", "Object"),
    e(EditObject, "Edit object", "", "Object"),
    e(FlipH, "Flip horizontal", "⇧H", "Object"),
    e(FlipV, "Flip vertical", "⇧V", "Object"),
    e(Rotate90, "Rotate 90° right", "", "Object"),
    e(ShowHide, "Show/hide selection", "⌘⇧H", "Object"),
    e(LockUnlock, "Lock/unlock selection", "⌘⇧L", "Object"),
    e(SwapFillStroke, "Swap fill and stroke", "⇧X", "Object"),
    e(RemoveFill, "Remove fill", "⌥/", "Object"),
    e(RemoveStroke, "Remove stroke", "⇧/", "Object"),
    e(Order(Order::Front), "Bring to front", "] ⌘⌥]", "Arrange"),
    e(Order(Order::Forward), "Bring forward", "⌘]", "Arrange"),
    e(Order(Order::Backward), "Send backward", "⌘[", "Arrange"),
    e(Order(Order::Back), "Send to back", "[ ⌘⌥[", "Arrange"),
    e(Align(Edge::Left), "Align left", "⌥A", "Arrange"),
    e(Align(Edge::CenterX), "Align horizontal centers", "⌥H", "Arrange"),
    e(Align(Edge::Right), "Align right", "⌥D", "Arrange"),
    e(Align(Edge::Top), "Align top", "⌥W", "Arrange"),
    e(Align(Edge::CenterY), "Align vertical centers", "⌥V", "Arrange"),
    e(Align(Edge::Bottom), "Align bottom", "⌥S", "Arrange"),
    e(DistributeH, "Distribute horizontal spacing", "⌃⌥H", "Arrange"),
    e(DistributeV, "Distribute vertical spacing", "⌃⌥V", "Arrange"),
    e(TidyUp, "Tidy up", "⌃⌥T", "Arrange"),
    e(Bold, "Bold", "⌘B", "Text"),
    e(Italic, "Italic", "⌘I", "Text"),
    e(Underline, "Underline", "⌘U", "Text"),
    e(Strike, "Strikethrough", "⌘⇧X", "Text"),
    e(Bigger, "Increase font size", "⌘⇧.", "Text"),
    e(Smaller, "Decrease font size", "⌘⇧,", "Text"),
    e(Tool(self::Tool::Move), "Move", "V", "Tools"),
    e(Tool(self::Tool::Hand), "Hand", "H", "Tools"),
    e(Tool(self::Tool::Scale), "Scale", "K", "Tools"),
    e(Tool(self::Tool::Frame), "Frame", "F A", "Tools"),
    e(Tool(self::Tool::Rect), "Rectangle", "R", "Tools"),
    e(Tool(self::Tool::Line), "Line", "L", "Tools"),
    e(Tool(self::Tool::Arrow), "Arrow", "⇧L", "Tools"),
    e(Tool(self::Tool::Ellipse), "Ellipse", "O", "Tools"),
    e(Tool(self::Tool::Polygon), "Polygon", "", "Tools"),
    e(Tool(self::Tool::Star), "Star", "", "Tools"),
    e(Tool(self::Tool::Pen), "Pen", "P", "Tools"),
    e(Tool(self::Tool::Pencil), "Pencil", "⇧P", "Tools"),
    e(Tool(self::Tool::Text), "Text", "T", "Tools"),
    e(Tool(self::Tool::Pick), "Pick color", "I ⌃C", "Tools"),
    e(QuickActions, "Search actions…", "⌘K ⌘/", "Help"),
    e(Shortcuts, "Keyboard shortcuts", "⌃⇧?", "Help"),
];

pub fn entry(cmd: Cmd) -> &'static Entry {
    ALL.iter().find(|e| e.cmd == cmd).expect("every command is in the list")
}

/// The first of the keys, the way this system writes them.
pub fn keys(cmd: Cmd) -> String {
    let k = entry(cmd).keys.split(' ').next().unwrap_or("");
    if cfg!(target_os = "macos") {
        k.to_owned()
    } else {
        k.replace('⌃', "Ctrl+").replace('⌘', "Ctrl+").replace('⌥', "Alt+").replace('⇧', "Shift+").replace('⌫', "Backspace").replace('↩', "Enter").replace('⇥', "Tab")
    }
}

fn parse(s: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut rest = s;
    loop {
        let c = rest.chars().next()?;
        match c {
            '⌘' => m.command = true,
            '⇧' => m.shift = true,
            '⌥' => m.alt = true,
            '⌃' => m.ctrl = true,
            _ => break,
        }
        rest = &rest[c.len_utf8()..];
    }
    let key = match rest {
        "⌫" => Key::Backspace,
        "⌦" => Key::Delete,
        "↩" => Key::Enter,
        "⇥" => Key::Tab,
        "+" => Key::Plus,
        "=" => Key::Equals,
        "-" => Key::Minus,
        "]" => Key::CloseBracket,
        "[" => Key::OpenBracket,
        "\\" => Key::Backslash,
        "/" => Key::Slash,
        "'" => Key::Quote,
        "." => Key::Period,
        "," => Key::Comma,
        "?" => Key::Questionmark,
        k => Key::from_name(k)?,
    };
    Some((m, key))
}

/// With Shift some layouts report another sign for the same key.
fn same_key(want: Key, key: Key, physical: Option<Key>) -> bool {
    want == key
        || physical == Some(want)
        || matches!(
            (want, key),
            (Key::OpenBracket, Key::OpenCurlyBracket) | (Key::CloseBracket, Key::CloseCurlyBracket) | (Key::Slash, Key::Questionmark) | (Key::Num1, Key::Exclamationmark) | (Key::Backslash, Key::Pipe)
        )
}

pub fn find(m: Modifiers, key: Key, physical: Option<Key>) -> Option<Cmd> {
    // On a Mac ctrl and cmd are different keys, elsewhere one key sets both.
    let ctrl = |x: Modifiers| x.ctrl && (cfg!(target_os = "macos") || !x.command);
    let hits = |exact: bool| {
        ALL.iter().find(|e| {
            e.keys.split(' ').filter_map(parse).any(|(w, k)| {
                let mods = w.command == m.command && w.shift == m.shift && w.alt == m.alt && ctrl(w) == ctrl(m);
                mods && if exact { k == key } else { same_key(k, key, physical) }
            })
        })
    };
    hits(true).or_else(|| hits(false)).map(|e| e.cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_is_read_and_unique() {
        let mut seen = std::collections::HashMap::new();
        for e in ALL {
            for k in e.keys.split(' ').filter(|k| !k.is_empty()) {
                let p = parse(k).unwrap_or_else(|| panic!("{k} of {} is not understood", e.name));
                if let Some(old) = seen.insert(format!("{p:?}"), e.name) {
                    panic!("{k} is both {old} and {}", e.name);
                }
            }
        }
        let cmd = Modifiers { command: true, mac_cmd: true, ..Default::default() };
        assert_eq!(find(cmd, Key::G, None), Some(Group));
        assert_eq!(find(Modifiers::NONE, Key::V, None), Some(Tool(super::Tool::Move)));
    }
}
