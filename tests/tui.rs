//! End-to-end tests for the terminal front end: a real ratatui
//! `TestBackend` renders the `Gui` shell, and key handling is driven
//! through the same `handle_key` the live loop uses.

#[cfg(feature = "tui")]
mod tui_tests {
    use atto_studio::format::TokenKind;
    use atto_studio::gui::{Gui, GuiEvent};
    use atto_studio::tui::{handle_key, render_gui, style_for};
    use crossterm::event::{KeyCode, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

    fn temp_file(name: &str, contents: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("atto-studio-tui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn buffer_text(backend: &TestBackend) -> String {
        backend
            .buffer()
            .content()
            .iter()
            .collect::<Vec<_>>()
            .chunks(backend.buffer().area.width as usize)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_title_tabs_editor_and_status() {
        let path = temp_file("simple.atto", "fnc main(): int {\n  return 42;\n}\n");
        let mut gui = Gui::new();
        gui.handle(GuiEvent::OpenFile(path)).unwrap();
        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_gui(&gui, area, frame.buffer_mut());
            })
            .unwrap();
        let text = buffer_text(terminal.backend());
        assert!(text.contains("Atto Studio"), "{text}");
        assert!(text.contains("file-1"), "{text}");
        assert!(text.contains("fnc main(): int {"), "{text}");
        assert!(text.contains("return 42;"), "{text}");
        assert!(text.contains("opened"), "{text}");
    }

    #[test]
    fn keyword_spans_are_styled() {
        let path = temp_file("styled.atto", "fnc main(): int {\n  return 42;\n}\n");
        let mut gui = Gui::new();
        gui.handle(GuiEvent::OpenFile(path)).unwrap();
        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_gui(&gui, area, frame.buffer_mut());
            })
            .unwrap();
        // Row 2 is the first editor row; column 8 is the first source char.
        let cell = terminal.backend().buffer().cell((8, 2)).unwrap();
        assert_eq!(cell.symbol(), "f");
        let expected = style_for(TokenKind::Keyword);
        assert_eq!(cell.style().fg, expected.fg);
        assert!(cell.style().add_modifier.contains(expected.add_modifier));
    }

    #[test]
    fn keys_insert_save_and_quit() {
        let path = temp_file("keys.atto", "fnc main(): int {\nreturn 42;\n}\n");
        let mut gui = Gui::new();
        gui.handle(GuiEvent::OpenFile(path.clone())).unwrap();
        assert!(!handle_key(&mut gui, KeyCode::Char('x'), KeyModifiers::NONE).unwrap());
        assert!(gui.render().render_text().contains('x'));
        assert!(!handle_key(&mut gui, KeyCode::Char('s'), KeyModifiers::CONTROL).unwrap());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("return 42;"));
        assert!(handle_key(&mut gui, KeyCode::Char('q'), KeyModifiers::CONTROL).unwrap());
        assert!(gui.quit_requested());
    }

    #[test]
    fn check_key_populates_diagnostics() {
        let path = temp_file("broken.atto", "fnc main(): int {\n  return 42;\n");
        let mut gui = Gui::new();
        gui.handle(GuiEvent::OpenFile(path)).unwrap();
        handle_key(&mut gui, KeyCode::Char('c'), KeyModifiers::CONTROL).unwrap();
        assert!(!gui.diagnostics().is_empty());
    }
}
