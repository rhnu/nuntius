use std::process::ExitCode;

use anyhow::Result;
use nuntius_media::{latex, tarot};

fn main() -> Result<ExitCode> {
    match std::env::args_os().nth(1).as_deref() {
        Some(arg) if arg == latex::WORKER_ARGUMENT => Ok(ExitCode::from(latex::run_worker())),
        Some(arg) if arg == "--font-license" => {
            println!("Noto Serif SC (formula rendering)\n{}", latex::FONT_LICENSE);
            println!("Noto Sans SC (tarot rendering)\n{}", tarot::FONT_LICENSE);
            Ok(ExitCode::SUCCESS)
        },
        None => nuntius::start(),
        _ => anyhow::bail!("usage: nuntius [--font-license]"),
    }
}
