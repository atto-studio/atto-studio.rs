//! Native window front end for Atto Studio (requires the `native`
//! feature).
//!
//! Usage: `atto-studio-native [--smoke [N]] <file.atto>...`
//! Keys: type to insert, `Escape` quit, `F1` format, `F2` check,
//! `F3` save (format-on-save). `--smoke` renders N frames (default
//! 3) and exits, for display smoke tests; without it the window
//! runs until closed or `Escape` is pressed.

use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut smoke_frames: Option<usize> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--smoke" {
            let count = args
                .next()
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(3);
            smoke_frames = Some(count.max(1));
        } else if arg == "--help" || arg == "-h" {
            eprintln!("usage: atto-studio-native [--smoke [N]] <file.atto>...");
            return Ok(());
        } else {
            files.push(PathBuf::from(arg));
        }
    }
    if files.is_empty() {
        eprintln!("usage: atto-studio-native [--smoke [N]] <file.atto>...");
        return Ok(());
    }
    atto_studio::native::run_native(&files, smoke_frames)
}
