//! Native window front end for Atto Studio (requires the `native`
//! feature).
//!
//! Usage: `atto-studio-native [--smoke [N]] [--script <keys>] <file.atto>...`
//! Keys: type to insert, `Escape` quit, `F1` format, `F2` check,
//! `F3` save (format-on-save). `--smoke` renders N frames (default
//! 3) and exits, for display smoke tests; `--script` applies a
//! comma-separated key script (e.g. `a,F2,Escape`) one key per
//! frame through the real window loop, then prints the final
//! frame and exits. Without either flag the window runs until
//! closed or `Escape` is pressed.

use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut smoke_frames: Option<usize> = None;
    let mut script: Option<Vec<minifb::Key>> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--smoke" {
            let count = args
                .next()
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(3);
            smoke_frames = Some(count.max(1));
        } else if arg == "--script" {
            let Some(value) = args.next() else {
                eprintln!(
                    "usage: atto-studio-native [--smoke [N]] [--script <keys>] <file.atto>..."
                );
                return Ok(());
            };
            match atto_studio::native::parse_script(&value) {
                Ok(keys) => script = Some(keys),
                Err(err) => {
                    eprintln!("{err}");
                    return Ok(());
                }
            }
        } else if arg == "--help" || arg == "-h" {
            eprintln!("usage: atto-studio-native [--smoke [N]] [--script <keys>] <file.atto>...");
            return Ok(());
        } else {
            files.push(PathBuf::from(arg));
        }
    }
    if files.is_empty() {
        eprintln!("usage: atto-studio-native [--smoke [N]] [--script <keys>] <file.atto>...");
        return Ok(());
    }
    if let Some(keys) = script {
        let report = atto_studio::native::run_native_scripted(&files, &keys)?;
        println!("{}", report.final_frame.render_text());
        return Ok(());
    }
    atto_studio::native::run_native(&files, smoke_frames)
}
