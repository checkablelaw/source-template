//! The command line.

use crate::Readers;
use crate::answer::{edition_json, list_json, parts_json};
use crate::conf::Settings;
use crate::date::is_day;
use crate::source::{Source, one_line};
use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str =
    "Checks a Source's frozen files, tries its reader and builds its package. Offline.
Run it in the Source's folder.

  check-inputs
      check every frozen file against your own and the publisher's digest, and both readings
  lookup <work> <article> <YYYY-MM-DD> [--paragraph <number>] [--as-known-on <YYYY-MM-DD>]
      try the reader on one article and day
  build-package <empty-folder>
      write the package
  read edition|list|parts [<file>]
      print what reader.conf makes of one file, or of standard input, without any check";

pub enum Failure {
    Usage(String),
    Source(String),
}

/// The whole program. `own` replaces the readers that `reader.conf` describes, so a reader of your
/// own only changes how a file is read and never what is checked.
pub fn run(own: impl FnOnce(&mut Readers)) -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let done = command(Path::new("."), &arguments, own).and_then(|answer| {
        let written = std::io::stdout().write_all(format!("{answer}\n").as_bytes());
        written.map_err(|error| Failure::Source(format!("standard output: {error}")))
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Source(problem)) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
        Err(Failure::Usage(problem)) => {
            eprintln!("{problem}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

pub fn command(
    root: &Path,
    arguments: &[String],
    own: impl FnOnce(&mut Readers),
) -> Result<String, Failure> {
    let usage = |problem: &str| Failure::Usage(problem.into());
    let (command, arguments) = arguments.split_first().ok_or(usage("Give a command."))?;
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        return Ok(USAGE.into());
    }
    let mut words = Vec::new();
    let (mut paragraph, mut as_known_on) = (None, None);
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        let option = match argument.as_str() {
            "--paragraph" if command == "lookup" => &mut paragraph,
            "--as-known-on" if command == "lookup" => &mut as_known_on,
            option if option.starts_with("--") => {
                return Err(usage(&format!("{option} isn't an option of {command}.")));
            }
            word => {
                words.push(word);
                continue;
            }
        };
        let value = rest
            .next()
            .ok_or(usage(&format!("{argument} needs a value.")))?;
        *option = Some(value.as_str());
    }
    let settings = || {
        let text = std::fs::read_to_string(root.join("reader.conf"));
        let text = text.map_err(|error| error.to_string());
        let settings = text.and_then(|text| Settings::new(&text));
        settings.map_err(|problem| Failure::Source(format!("reader.conf: {}", one_line(&problem))))
    };
    let source = |own: Box<dyn FnOnce(&mut Readers) + '_>| {
        let mut settings = settings()?;
        let shapes = std::mem::take(&mut settings.numbers);
        let mut readers = Readers::new(settings, true);
        own(&mut readers);
        Source::load(root, readers, shapes).map_err(Failure::Source)
    };
    let lines = |lines: Vec<String>| lines.join("\n");
    match (command.as_str(), &words[..]) {
        ("check-inputs", []) => {
            let source = source(Box::new(own))?;
            let check = || {
                source.require_clean_inputs()?;
                let found = [source.describe()?, source.repeals()?];
                let rests = [source.days()?, source.absences()?];
                Ok(lines([found, rests].concat().concat()))
            };
            check().map_err(Failure::Source)
        }
        ("lookup", [work, article, as_of]) => {
            for day in [Some(*as_of), as_known_on].into_iter().flatten() {
                if !is_day(day) {
                    return Err(usage(&format!("{day} isn't a day written as YYYY-MM-DD.")));
                }
            }
            let source = source(Box::new(own))?;
            let look = || {
                source.require_clean_inputs()?;
                let answer = source.lookup(work, article, paragraph, as_of, as_known_on)?;
                Ok(answer.page())
            };
            look().map_err(Failure::Source)
        }
        ("build-package", [out]) => {
            let source = source(Box::new(own))?;
            let build = || {
                source.build_package(Path::new(out))?;
                let built = format!("built {} in {out}", source.name()?);
                let found = [vec![built], source.repeals()?];
                let rests = [source.days()?, source.absences()?];
                Ok(lines([found, rests].concat().concat()))
            };
            build().map_err(Failure::Source)
        }
        ("read", [kind @ ("edition" | "list" | "parts"), file @ ..]) if file.len() < 2 => {
            let mut readers = Readers::new(settings()?, false);
            own(&mut readers);
            let mut data = Vec::new();
            let read = match file {
                [path] => std::fs::read(path).map(|bytes| data = bytes),
                _ => std::io::stdin().read_to_end(&mut data).map(|_| ()),
            };
            let name = file.first().copied().unwrap_or("standard input");
            read.map_err(|error| Failure::Source(format!("{name}: {error}")))?;
            let answer = match *kind {
                "edition" => (readers.edition)(&data).map(|answer| edition_json(&answer)),
                "list" => (readers.list)(&data).map(|answer| list_json(&answer)),
                _ => (readers.parts)(&data).map(|answer| parts_json(&answer)),
            };
            let answer = answer.map(|json| json.line());
            answer.map_err(|problem| Failure::Source(one_line(&problem)))
        }
        _ => Err(usage(&format!(
            "{command} doesn't take these arguments, or isn't a command."
        ))),
    }
}
