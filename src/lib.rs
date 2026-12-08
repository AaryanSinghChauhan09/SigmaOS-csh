#![forbid(unsafe_code)]
//! C shell (csh) command interpreter for SigmaOS.
//!
//! Basic shell command parser, history, and execution model. Dependency-free.

use std::collections::VecDeque;
use std::fmt;

/// Errors for shell operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellError {
    ParseError(String),
    EmptyCommand,
    UnknownCommand(String),
    Io(String),
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParseError(m) => write!(f, "parse error: {m}"),
            Self::EmptyCommand => write!(f, "empty command"),
            Self::UnknownCommand(c) => write!(f, "unknown command: {c}"),
            Self::Io(m) => write!(f, "io error: {m}"),
        }
    }
}

impl std::error::Error for ShellError {}

/// Parsed command.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Command {
    pub name: String,
    pub args: Vec<String>,
    pub redirects: Vec<Redirect>,
}

/// I/O redirection.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Redirect {
    pub target: String,
    pub append: bool,
    pub stderr: bool,
}

/// C shell interpreter.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CShell {
    history: VecDeque<String>,
    max_history: usize,
}

impl CShell {
    pub fn new() -> Self {
        Self {
            history: VecDeque::new(),
            max_history: 100,
        }
    }

    pub fn with_history_limit(mut self, limit: usize) -> Self {
        self.max_history = limit;
        self
    }

    /// Tokenize a line into words, honoring single/double quotes.
    fn tokenize(input: &str) -> Result<Vec<String>, ShellError> {
        let mut words = Vec::new();
        let mut cur = String::new();
        let mut chars = input.chars().peekable();
        let mut quote: Option<char> = None;
        let mut has_word = false;
        while let Some(c) = chars.next() {
            match quote {
                Some(q) => {
                    if c == q {
                        quote = None;
                    } else {
                        cur.push(c);
                    }
                }
                None => match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            cur.push(n);
                        }
                        has_word = true;
                    }
                    '\'' | '"' => {
                        quote = Some(c);
                        has_word = true;
                    }
                    c if c.is_whitespace() => {
                        if has_word || !cur.is_empty() {
                            words.push(std::mem::take(&mut cur));
                            has_word = false;
                        }
                    }
                    _ => {
                        cur.push(c);
                        has_word = true;
                    }
                },
            }
        }
        if quote.is_some() {
            return Err(ShellError::ParseError("unterminated quote".into()));
        }
        if has_word || !cur.is_empty() {
            words.push(cur);
        }
        Ok(words)
    }

    /// Extract trailing `>`, `>>`, `2>`, `2>>` redirections from tokens.
    fn extract_redirects(tokens: Vec<String>) -> (Vec<String>, Vec<Redirect>) {
        let words = tokens;
        let mut redirects = Vec::new();
        let mut out = Vec::new();
        let mut i = 0;
        while i < words.len() {
            let t = words[i].as_str();
            let parsed = match t {
                ">" | ">>" | "2>" | "2>>" => {
                    if i + 1 < words.len() {
                        Some(Redirect {
                            target: words[i + 1].clone(),
                            append: t == ">>" || t == "2>>",
                            stderr: t.starts_with('2'),
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            };
            match parsed {
                Some(r) => {
                    redirects.push(r);
                    i += 2;
                }
                None => {
                    out.push(words[i].clone());
                    i += 1;
                }
            }
        }
        (out, redirects)
    }

    pub fn parse_command(&self, input: &str) -> Result<Command, ShellError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ShellError::EmptyCommand);
        }
        let tokens = Self::tokenize(trimmed)?;
        if tokens.is_empty() {
            return Err(ShellError::EmptyCommand);
        }
        let (words, redirects) = Self::extract_redirects(tokens);
        if words.is_empty() {
            return Err(ShellError::EmptyCommand);
        }
        Ok(Command {
            name: words[0].clone(),
            args: words[1..].to_vec(),
            redirects,
        })
    }

    pub fn execute(&self, cmd: &Command) -> Result<String, ShellError> {
        let output = match cmd.name.as_str() {
            "echo" => cmd.args.join(" "),
            "pwd" => std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "/".into()),
            "ls" => {
                let dir = cmd.args.first().map(String::as_str).unwrap_or(".");
                match std::fs::read_dir(dir) {
                    Ok(rd) => {
                        let mut names: Vec<String> = rd
                            .filter_map(|e| e.ok())
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect();
                        names.sort();
                        names.join("\n")
                    }
                    Err(e) => return Err(ShellError::Io(format!("ls {dir}: {e}"))),
                }
            }
            "cat" => {
                if cmd.args.is_empty() {
                    return Err(ShellError::ParseError("cat requires a file".into()));
                }
                std::fs::read_to_string(&cmd.args[0])
                    .map_err(|e| ShellError::Io(format!("cat {}: {e}", cmd.args[0])))?
            }
            "help" => {
                "Available commands: echo, pwd, ls [dir], cat <file>, help, history".to_string()
            }
            "history" => self.history().join("\n"),
            _ => return Err(ShellError::UnknownCommand(cmd.name.clone())),
        };
        // Apply redirections (last one wins per stream).
        for r in &cmd.redirects {
            let res = if r.append {
                use std::io::Write;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&r.target)
                    .and_then(|mut f| writeln!(f, "{output}"))
            } else {
                std::fs::write(&r.target, format!("{output}\n"))
            };
            if let Err(e) = res {
                return Err(ShellError::Io(format!("redirect to {}: {e}", r.target)));
            }
        }
        if cmd.redirects.iter().any(|r| !r.stderr) {
            // stdout redirected: report what was written
            Ok(String::new())
        } else {
            Ok(output)
        }
    }

    pub fn run_line(&mut self, line: &str) -> Result<String, ShellError> {
        let cmd = self.parse_command(line)?;
        self.add_history(line);
        self.execute(&cmd)
    }

    pub fn add_history(&mut self, line: &str) {
        if self.history.len() >= self.max_history {
            self.history.pop_front();
        }
        self.history.push_back(line.to_string());
    }

    pub fn history(&self) -> Vec<&str> {
        self.history.iter().map(|s| s.as_str()).collect()
    }

    /// Persist command history as JSON.
    pub fn save_history(&self, path: impl AsRef<std::path::Path>) -> Result<(), ShellError> {
        let data = serde_json::to_string_pretty(&self.history)
            .map_err(|e| ShellError::Io(e.to_string()))?;
        std::fs::write(path, data).map_err(|e| ShellError::Io(e.to_string()))
    }

    /// Load persisted history.
    pub fn load_history(&mut self, path: impl AsRef<std::path::Path>) -> Result<(), ShellError> {
        let data = std::fs::read_to_string(path).map_err(|e| ShellError::Io(e.to_string()))?;
        let hist: Vec<String> =
            serde_json::from_str(&data).map_err(|e| ShellError::Io(e.to_string()))?;
        self.history = hist.into_iter().collect();
        while self.history.len() > self.max_history {
            self.history.pop_front();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_echo_aaa() {
        // Arrange
        let shell = CShell::new();

        // Act
        let cmd = shell.parse_command("echo hello world");

        // Assert
        assert!(cmd.is_ok());
        let c = cmd.unwrap();
        assert_eq!(c.name, "echo");
        assert_eq!(c.args, vec!["hello", "world"]);
    }

    #[test]
    fn test_execute_echo_aaa() {
        // Arrange
        let mut shell = CShell::new();

        // Act
        let output = shell.run_line("echo test123");

        // Assert
        assert_eq!(output.unwrap(), "test123");
        assert_eq!(shell.history().len(), 1);
    }

    #[test]
    fn test_unknown_command_aaa() {
        // Arrange
        let mut shell = CShell::new();

        // Act
        let res = shell.run_line("nonexistent");

        // Assert
        assert!(res.is_err());
    }
}
