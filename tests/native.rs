//! Native window front end tests (requires the `native` feature).

#![cfg(feature = "native")]

use atto_studio::gui::{Gui, GuiEvent};
use atto_studio::native::{
    glyph, handle_native_key, key_to_event, parse_script, render_frame_to_buffer, step_frame,
    COLOR_BACKGROUND, COLOR_BAR_BACKGROUND, COLOR_DIAGNOSTIC, COLOR_FOREGROUND, COLOR_IDENTIFIER,
    COLOR_KEYWORD, COLOR_NUMBER, COLOR_STRING,
};
use minifb::Key;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/atto-demo")
        .join(name)
}

#[test]
fn buffer_has_exact_size_and_background() {
    let gui = Gui::new();
    let buffer = render_frame_to_buffer(&gui.render(), 60, 16);
    assert_eq!(buffer.len(), 60 * 16);
    // Row 0 is the title bar: bar background, not editor background.
    assert_eq!(buffer[0], COLOR_BAR_BACKGROUND);
    // A blank editor row stays background.
    assert_eq!(buffer[8 * 60], COLOR_BACKGROUND);
}

#[test]
fn glyphs_draw_foreground_pixels_and_space_draws_none() {
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(fixture("simple.atto")))
        .unwrap();
    let buffer = render_frame_to_buffer(&gui.render(), 120, 64);
    let foreground = buffer.iter().filter(|&&px| px == COLOR_FOREGROUND).count();
    assert!(foreground > 20, "expected drawn text, got {foreground}");
    assert_eq!(glyph(' '), [0; 7]);
    assert_ne!(glyph('A'), glyph('B'));
    assert_ne!(glyph('A'), glyph('?'));
}

#[test]
fn diagnostic_gutter_line_is_red() {
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(fixture("simple.atto")))
        .unwrap();
    gui.handle(GuiEvent::InsertText("{".to_string())).unwrap();
    gui.handle(GuiEvent::Check).unwrap();
    let frame = gui.render();
    assert!(frame.lines.iter().any(|line| line.starts_with('!')));
    let buffer = render_frame_to_buffer(&frame, 120, 64);
    assert!(
        buffer.contains(&COLOR_DIAGNOSTIC),
        "diagnostic gutter should be drawn in red"
    );
}

#[test]
fn highlight_spans_color_frame_lines() {
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(fixture("simple.atto")))
        .unwrap();
    let frame = gui.render();
    assert!(!frame.spans.is_empty());
    let width = 120usize;
    let buffer = render_frame_to_buffer(&frame, width, 64);
    // `fnc` is source line 1, frame row 2, frame column 8; its
    // first glyph row is 0b11111, so pixel (48, 16) is keyword.
    assert_eq!(buffer[16 * width + 48], COLOR_KEYWORD);
    // `42` is source line 2, frame row 3, frame column 17; the
    // `4` glyph's first row is 0b00010, so pixel (105, 24) is number.
    assert_eq!(buffer[24 * width + 105], COLOR_NUMBER);
    // `main` (identifier) is drawn in the identifier colour.
    assert!(buffer.contains(&COLOR_IDENTIFIER));
    assert!(buffer.contains(&COLOR_KEYWORD));
    assert!(buffer.contains(&COLOR_NUMBER));
}

#[test]
fn highlight_spans_color_strings_in_temp_file() {
    let path = std::env::temp_dir().join(format!(
        "atto-studio-native-highlight-{}.atto",
        std::process::id()
    ));
    std::fs::write(
        &path,
        "fnc main(): int {\n  let s = \"hi\";\n  return 1;\n}\n",
    )
    .unwrap();
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(path.clone())).unwrap();
    let buffer = render_frame_to_buffer(&gui.render(), 120, 64);
    assert!(
        buffer.contains(&COLOR_STRING),
        "string literal should be green"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn key_mapping_covers_quit_format_check_save_and_typing() {
    assert_eq!(key_to_event(Key::Escape), Some(GuiEvent::Quit));
    assert_eq!(key_to_event(Key::F1), Some(GuiEvent::Format));
    assert_eq!(key_to_event(Key::F2), Some(GuiEvent::Check));
    assert_eq!(key_to_event(Key::F3), Some(GuiEvent::Save));
    assert_eq!(
        key_to_event(Key::A),
        Some(GuiEvent::InsertText("a".to_string()))
    );
    assert_eq!(key_to_event(Key::Backspace), None);
}

#[test]
fn native_keys_drive_the_gui_shell() {
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(fixture("simple.atto")))
        .unwrap();
    assert!(!handle_native_key(&mut gui, Key::A).unwrap());
    assert!(gui.render().render_text().contains('a'));
    assert!(handle_native_key(&mut gui, Key::Escape).unwrap());
    assert!(gui.quit_requested());
}

#[test]
fn parse_script_maps_names_and_rejects_unknown() {
    assert_eq!(
        parse_script("a,1,F2,Escape").unwrap(),
        vec![Key::A, Key::Key1, Key::F2, Key::Escape]
    );
    assert_eq!(
        parse_script(" enter , space ").unwrap(),
        vec![Key::Enter, Key::Space]
    );
    assert!(parse_script("").unwrap().is_empty());
    assert!(parse_script("Bogus").is_err());
    assert!(parse_script("!").is_err());
}

#[test]
fn step_frame_drives_state_and_pixels() {
    let mut gui = Gui::new();
    gui.handle(GuiEvent::OpenFile(fixture("simple.atto")))
        .unwrap();
    let before = render_frame_to_buffer(&gui.render(), 120, 64);
    // Typing changes both the shell state and the presented pixels.
    assert!(!step_frame(&mut gui, &[Key::A]).unwrap());
    assert!(gui.render().render_text().contains('a'));
    let after = render_frame_to_buffer(&gui.render(), 120, 64);
    assert_ne!(before, after, "inserted key must change the frame");
    // F2 (check) on a broken source surfaces a diagnostic gutter.
    let broken = std::env::temp_dir().join(format!(
        "atto-studio-native-step-{}.atto",
        std::process::id()
    ));
    std::fs::write(&broken, "fnc main(): int {\n  return 42;\n").unwrap();
    gui.handle(GuiEvent::OpenFile(broken.clone())).unwrap();
    assert!(!step_frame(&mut gui, &[Key::F2]).unwrap());
    assert!(gui.render().lines.iter().any(|line| line.starts_with('!')));
    let _ = std::fs::remove_file(broken);
    // Escape requests quit.
    assert!(step_frame(&mut gui, &[Key::Escape]).unwrap());
    assert!(gui.quit_requested());
}

#[test]
fn native_scripted_window() {
    if std::env::var_os("ATTO_STUDIO_NATIVE_SMOKE").is_none() {
        eprintln!("SKIP: set ATTO_STUDIO_NATIVE_SMOKE=1 to run the scripted native window e2e");
        return;
    }
    // Typing 'a' then quitting: the final frame printed by the
    // binary must show the inserted character, proving keys drove
    // the real window loop.
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_atto-studio-native"))
        .args([
            "--script",
            "a,Escape",
            fixture("simple.atto").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains('a'),
        "inserted key missing from final frame:\n{stdout}"
    );
    // F2 (check) on a broken source must surface a diagnostic
    // gutter in the final frame.
    let broken = std::env::temp_dir().join(format!(
        "atto-studio-native-scripted-{}.atto",
        std::process::id()
    ));
    std::fs::write(&broken, "fnc main(): int {\n  return 42;\n").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_atto-studio-native"))
        .args(["--script", "F2,Escape", broken.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&broken);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.lines().any(|line| line.starts_with('!')),
        "diagnostic gutter missing from final frame:\n{stdout}"
    );
}

#[test]
fn native_smoke_window() {
    if std::env::var_os("ATTO_STUDIO_NATIVE_SMOKE").is_none() {
        eprintln!("SKIP: set ATTO_STUDIO_NATIVE_SMOKE=1 to run the native window smoke test");
        return;
    }
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_atto-studio-native"))
        .args(["--smoke", "2", fixture("simple.atto").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
