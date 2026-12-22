//! Headless `atto-studio` CLI: check, format, highlight and run Atto code.
//!
//! This is the testable, GUI-free entry point. It uses the same bounded,
//! argv-only subprocess rules as the library. `run` requires the external
//! `attoc` and `node` programs (paths from `ATTOC` and `NODE`); it never
//! shells out.

use atto_studio::diagnostics::{check_source, has_errors};
use atto_studio::format::{format_source, is_formatted, tokenize};
use atto_studio::runner::{run_file, CheckVerdict};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str =
    "usage: atto-studio <check|fmt [--check]|highlight|run|gui> <file.atto> [args...]";

fn read_bounded(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|_| format!("cannot read {path}"))?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("file exceeds size limit".to_string());
    }
    String::from_utf8(bytes).map_err(|_| "file is not valid UTF-8".to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => cmd_check(&args[1..]),
        Some("fmt") => cmd_fmt(&args[1..]),
        Some("highlight") => cmd_highlight(&args[1..]),
        Some("run") => cmd_run(&args[1..]),
        Some("gui") => cmd_gui(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn cmd_check(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let source = match read_bounded(path) {
        Ok(source) => source,
        Err(err) => {
            eprintln!("atto-studio: {err}");
            return ExitCode::from(2);
        }
    };
    let diagnostics = check_source(&source);
    for diagnostic in &diagnostics {
        println!(
            "{}:{}: {} {}: {}",
            path, diagnostic.line, diagnostic.column, diagnostic.code, diagnostic.message
        );
    }
    if has_errors(&diagnostics) {
        return ExitCode::from(1);
    }
    // Authoritative check when attoc is configured.
    if let Ok(attoc) = std::env::var("ATTOC") {
        match atto_studio::runner::check_file(
            std::path::Path::new(&attoc),
            std::path::Path::new(path),
            30_000,
        ) {
            CheckVerdict::Accepted => {}
            CheckVerdict::Rejected => return ExitCode::from(1),
            CheckVerdict::NoVerdict => {
                eprintln!("atto-studio: attoc produced no verdict");
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}

fn cmd_fmt(args: &[String]) -> ExitCode {
    let check_only = args.first().map(String::as_str) == Some("--check");
    let path = if check_only {
        args.get(1)
    } else {
        args.first()
    };
    let Some(path) = path else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let source = match read_bounded(path) {
        Ok(source) => source,
        Err(err) => {
            eprintln!("atto-studio: {err}");
            return ExitCode::from(2);
        }
    };
    if check_only {
        return match is_formatted(&source) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(err) => {
                eprintln!("atto-studio: {err}");
                ExitCode::from(2)
            }
        };
    }
    match format_source(&source) {
        Ok(formatted) => {
            print!("{formatted}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("atto-studio: {err}");
            ExitCode::from(2)
        }
    }
}

fn cmd_highlight(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let source = match read_bounded(path) {
        Ok(source) => source,
        Err(err) => {
            eprintln!("atto-studio: {err}");
            return ExitCode::from(2);
        }
    };
    match tokenize(&source) {
        Ok(spans) => match serde_json::to_string(&spans) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(_) => ExitCode::from(2),
        },
        Err(err) => {
            eprintln!("atto-studio: {err}");
            ExitCode::from(2)
        }
    }
}

fn cmd_gui(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut gui = atto_studio::gui::Gui::new();
    if let Err(err) = gui.handle(atto_studio::gui::GuiEvent::OpenFile(PathBuf::from(path))) {
        eprintln!("atto-studio: {err:?}");
        return ExitCode::from(2);
    }
    if let Err(err) = gui.handle(atto_studio::gui::GuiEvent::Check) {
        eprintln!("atto-studio: {err:?}");
        return ExitCode::from(2);
    }
    println!("{}", gui.render().render_text());
    ExitCode::SUCCESS
}

fn cmd_run(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (Ok(attoc), Ok(node)) = (std::env::var("ATTOC"), std::env::var("NODE")) else {
        eprintln!("atto-studio: set ATTOC and NODE to run Atto code");
        return ExitCode::from(2);
    };
    let rest: Vec<&str> = args[1..].iter().map(String::as_str).collect();
    match run_file(
        std::path::Path::new(&attoc),
        std::path::Path::new(&node),
        PathBuf::from(path).as_path(),
        &rest,
        30_000,
    ) {
        Ok(outcome) => {
            print!("{}", outcome.stdout);
            eprint!("{}", outcome.stderr);
            ExitCode::from(u8::try_from(outcome.exit_code.unwrap_or(2)).unwrap_or(2))
        }
        Err(err) => {
            eprintln!("atto-studio: {err}");
            ExitCode::from(2)
        }
    }
}
