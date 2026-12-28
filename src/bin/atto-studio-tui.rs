//! Interactive terminal front end for Atto Studio.
//!
//! Usage: `atto-studio-tui <file.atto>` (requires the `tui` feature).
//! Keys: type to insert, Ctrl-S save (format-on-save), Ctrl-F format,
//! Ctrl-C check, Ctrl-Q quit. The live terminal loop is not exercised
//! by CI; rendering and key handling are covered by `tests/tui.rs`
//! through ratatui's `TestBackend`.

use atto_studio::gui::{Gui, GuiEvent};
use atto_studio::tui::{handle_key, render_gui};
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

fn main() -> io::Result<()> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: atto-studio-tui <file.atto>");
        return Ok(());
    };
    let mut gui = Gui::new();
    if let Err(err) = gui.handle(GuiEvent::OpenFile(PathBuf::from(path))) {
        eprintln!("atto-studio-tui: {err:?}");
        return Ok(());
    }
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let result = run(&mut terminal, &mut gui);
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn run(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, gui: &mut Gui) -> io::Result<()> {
    loop {
        terminal.draw(|frame| {
            let area = frame.area();
            render_gui(gui, area, frame.buffer_mut());
        })?;
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match handle_key(gui, key.code, key.modifiers) {
                Ok(true) => break,
                Ok(false) => {}
                Err(err) => {
                    eprintln!("atto-studio-tui: {err:?}");
                    break;
                }
            }
        }
    }
    Ok(())
}
