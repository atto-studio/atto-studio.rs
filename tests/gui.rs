//! Desktop end-to-end tests for the window shell: scripted events drive
//! the [`Gui`] exactly as a native front end would, and assertions run
//! against the rendered frame. No native windowing is involved.

use atto_studio::gui::{run_script, Gui, GuiEvent, WindowSize};
use atto_studio::{CloseDecision, TabId};
use std::path::PathBuf;

fn temp_file(name: &str, contents: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atto-studio-gui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, contents).unwrap();
    path
}

#[test]
fn open_render_and_highlight() {
    let path = temp_file("simple.atto", "fnc main(): int {\n  return 42;\n}\n");
    let frame = run_script(&[GuiEvent::OpenFile(path.clone())]).unwrap();
    let text = frame.render_text();
    assert!(text.contains("Atto Studio"), "{text}");
    assert!(text.contains("1 | fnc main(): int {"), "{text}");
    assert!(text.contains("2 |   return 42;"), "{text}");
    assert!(!frame.spans.is_empty());
    assert!(frame.spans.iter().any(|s| s.text == "fnc"));
}

#[test]
fn edit_check_and_save_formats_on_save() {
    let path = temp_file("messy.atto", "fnc main(): int {\nreturn 42;\n}\n");
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(path.clone())).unwrap();
    gui.handle(GuiEvent::Check).unwrap();
    assert!(gui.diagnostics().is_empty());
    gui.handle(GuiEvent::Save).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    #[cfg(feature = "canonical-format")]
    assert_eq!(saved, "fnc main() -> int {\n  return 42;\n}\n");
    #[cfg(not(feature = "canonical-format"))]
    assert_eq!(saved, "fnc main(): int {\n  return 42;\n}\n");
    assert!(gui.status().contains("saved"));
}

#[test]
fn check_flags_unbalanced_delimiters_in_gutter() {
    let path = temp_file("broken.atto", "fnc main(): int {\n  return 42;\n");
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(path)).unwrap();
    gui.handle(GuiEvent::Check).unwrap();
    assert!(!gui.diagnostics().is_empty());
    let frame = gui.render();
    assert!(
        frame.lines.iter().any(|l| l.starts_with('!')),
        "expected error gutter marker: {:?}",
        frame.lines
    );
}

#[test]
fn insert_text_is_revision_checked_and_visible() {
    let path = temp_file("edit.atto", "fnc main(): int {\n  return 42;\n}\n");
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(path)).unwrap();
    gui.handle(GuiEvent::InsertText("  // note\n".to_string()))
        .unwrap();
    let frame = gui.render();
    assert!(frame.render_text().contains("// note"));
}

#[test]
fn closing_dirty_tab_requires_decision() {
    let path = temp_file("dirty.atto", "fnc main(): int {\n  return 42;\n}\n");
    let mut gui = Gui::new();
    let tab = gui
        .handle(GuiEvent::OpenFile(path))
        .map(|()| gui.workspace().active_tab().unwrap())
        .unwrap();
    gui.handle(GuiEvent::InsertText("x".to_string())).unwrap();
    assert!(gui
        .handle(GuiEvent::CloseTab(tab.clone(), CloseDecision::Keep))
        .is_err());
    gui.handle(GuiEvent::CloseTab(tab, CloseDecision::Discard))
        .unwrap();
    assert!(gui.workspace().active_tab().is_none());
}

#[test]
fn activate_tab_and_resize_and_quit() {
    let first = temp_file("a.atto", "fnc a(): int {\n  return 1;\n}\n");
    let second = temp_file("b.atto", "fnc b(): int {\n  return 2;\n}\n");
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(first)).unwrap();
    gui.handle(GuiEvent::OpenFile(second)).unwrap();
    let first_tab = TabId::new("file-1").unwrap();
    gui.handle(GuiEvent::ActivateTab(first_tab)).unwrap();
    assert!(gui.render().render_text().contains("fnc a(): int"));
    gui.handle(GuiEvent::Resize(WindowSize::new(40, 10)))
        .unwrap();
    assert_eq!(gui.render().lines.len(), 10);
    gui.handle(GuiEvent::Quit).unwrap();
    assert!(gui.quit_requested());
}

#[test]
fn run_script_propagates_errors() {
    assert!(run_script(&[GuiEvent::Save]).is_err());
}
