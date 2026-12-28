//! Asks a reader that is a program of its own, in any language.

use crate::json::Value;
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Runs `<command> <kind>` with the file on standard input, and reads the JSON it prints.
pub fn ask(command: &[String], kind: &str, data: &[u8]) -> Result<Value, String> {
    let name = format!("'{} {kind}'", command.join(" "));
    let around = std::env::var_os("CHECKABLE_RUN_WITH");
    // The commands run in the Source's folder, so a shorter path could be a program of the maker.
    if around
        .as_ref()
        .is_some_and(|path| !Path::new(path).is_absolute())
    {
        return Err(format!(
            "{name} can't start: CHECKABLE_RUN_WITH isn't a full path"
        ));
    }
    let mut words = command.iter().map(OsString::from);
    let first = around.or_else(|| words.next()).unwrap_or_default();
    // The program's own error text can quote the law, so it's left out and the author runs it again.
    let mut child = Command::new(first)
        .env_remove("CHECKABLE_DIAGNOSTICS")
        .args(words)
        .arg(kind)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{name} can't start: {error}"))?;
    let stdin = child.stdin.take();
    let output = std::thread::scope(|scope| {
        // A program that refuses a file early may close its input before it has all of it.
        scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(data)));
        child.wait_with_output()
    });
    let output = output.map_err(|error| format!("{name}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{name} stopped with {}. Run it yourself with the file on standard input to see why",
            output.status
        ));
    }
    Value::parse(&output.stdout)
        .map_err(|problem| format!("{name} printed no usable JSON: {problem}"))
}
