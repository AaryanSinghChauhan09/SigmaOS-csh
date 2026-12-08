#![forbid(unsafe_code)]
//! SigmaOS-csh — C shell command interpreter CLI.
//!
//! Usage:
//!   csh                     interactive REPL (reads stdin lines)
//!   csh -c "cmd args"       run one command
//!   csh parse "<line>"      show parsed Command (debug)
//!   csh history [--file P]  show saved history
//! Options: --histfile PATH (default $XDG_DATA_HOME/sigmaos/csh-history.json)

use sigmaos_csh::CShell;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

fn hist_path() -> PathBuf {
    std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share")
        })
        .join("sigmaos/csh-history.json")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut hist = hist_path();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--histfile" if i + 1 < args.len() => {
                hist = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            a => {
                rest.push(a.to_string());
                i += 1;
            }
        }
    }
    let mut shell = CShell::new();
    let _ = shell.load_history(&hist);
    let save = |s: &CShell| {
        let _ = s.save_history(&hist);
    };

    if rest.is_empty() {
        // REPL
        let stdin = std::io::stdin();
        let mut out = std::io::stdout().lock();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let line = line.trim().to_string();
            if line.is_empty() || line == "exit" || line == "quit" {
                break;
            }
            match shell.run_line(&line) {
                Ok(o) if !o.is_empty() => {
                    let _ = writeln!(out, "{o}");
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = writeln!(out, "error: {e}");
                }
            }
            let _ = out.flush();
        }
        save(&shell);
        return ExitCode::SUCCESS;
    }

    match rest[0].as_str() {
        "-c" => {
            let line = rest.get(1).cloned().unwrap_or_default();
            match shell.run_line(&line) {
                Ok(o) => {
                    println!("{o}");
                    save(&shell);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    save(&shell);
                    ExitCode::FAILURE
                }
            }
        }
        "parse" => {
            let line = rest.get(1).cloned().unwrap_or_default();
            match shell.parse_command(&line) {
                Ok(c) => {
                    println!("{c:#?}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "history" => {
            for (n, h) in shell.history().iter().enumerate() {
                println!("{:4} {}", n + 1, h);
            }
            ExitCode::SUCCESS
        }
        other => {
            // treat as a command line directly
            let line = std::iter::once(other.to_string())
                .chain(rest[1..].iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            match shell.run_line(&line) {
                Ok(o) => {
                    println!("{o}");
                    save(&shell);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    save(&shell);
                    ExitCode::FAILURE
                }
            }
        }
    }
}
