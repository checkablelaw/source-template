//! The command line.

use crate::Readers;
use crate::answer::{digests_json, edition_json, list_json, parts_json};
use crate::date::is_day;
use crate::diagnostics::Diagnostics;
use crate::inputs::{Inputs, read_path};
use crate::manifest::MAX_MESSAGE;
use crate::manifest::{preview, preview_of};
use crate::records;
use crate::source::{Source, one_line};
use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str =
    "Checks a Source's frozen files, tries its reader and builds its package. Offline.
Run manifest in the Source root. Run the other checks in datasets/<name>.

  check-inputs
      check every frozen file against your own and the publisher's digest, and both readings
  restore-plan --json
      list missing XML files or described relation files without running a reader or downloading anything
  restore-check [--place]
      check the whole dataset with missing files from stdin; --place writes checked program or relation inputs
  restore-verify --id <path> [--check]
      verify standard input against retrieval.toml and create the missing file unless --check
  lookup <work> <article> <YYYY-MM-DD> [--paragraph <number>] [--as-known-on <YYYY-MM-DD>]
      try the reader on one article and day
  build-package <empty-folder>
      write the package
  read edition|list|parts|digests [<file>]
      print what [reader] makes of one file, or of standard input, without any check

With profile = \"document\" or \"relation\" in Source.toml, where nothing has a day in force:

  lookup <id> [<number>...] [--kind <kind>] [--language <code>] [--snapshot <sha256>] [--text]
      one document, or one passage of it (document)
  lookup <id> --paragraphs [--text]
      every paragraph of it in order, numbered or not (document)
  links <id>
      every link held from and to this identifier
  history <id> [--kind <kind>] [--language <code>]
      what changed between the snapshots held

  manifest
      resolve Source.toml and each Dataset.toml and print the packages in order
  manifest --stdin
      read one Source.toml or a JSON object with format and files, without opening files
  version
      this core's version and the profiles it knows";

/// How a Source puts its own readers in place.
pub type SetReaders<'a> = Box<dyn FnOnce(&mut Readers) + 'a>;

pub enum Failure {
    Usage(String),
    Source(String),
}

/// The whole program. `own` replaces the readers that `[reader]` describes, so a reader of your
/// own only changes how a file is read and never what is checked.
pub fn run(own: impl FnOnce(&mut Readers)) -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let print = |answer: String| {
        let written = std::io::stdout().write_all(format!("{answer}\n").as_bytes());
        written.map_err(|error| Failure::Source(format!("standard output: {error}")))
    };
    // The only answer that refuses on standard output, because a machine reads it.
    if arguments == ["manifest", "--stdin"] {
        let answer = standard_input(MAX_MESSAGE + 1).map(|data| preview_of(&data));
        let (answer, code) = match answer {
            Ok(Ok(answer)) => (answer, ExitCode::SUCCESS),
            Ok(Err(refused)) => (refused, ExitCode::FAILURE),
            Err(problem) => {
                eprintln!("{problem}");
                return ExitCode::FAILURE;
            }
        };
        return print(answer.line()).map_or(ExitCode::FAILURE, |_| code);
    }
    let target = std::env::var_os("CHECKABLE_DIAGNOSTICS")
        .map(std::path::PathBuf::from)
        .filter(|path| {
            path.is_absolute()
                && matches!(
                    arguments.first().map(String::as_str),
                    Some("check-inputs" | "build-package")
                )
        });
    let diagnostics = target
        .as_ref()
        .map(|_| Diagnostics::enabled())
        .unwrap_or_default();
    let done = execute(Path::new("."), &arguments, own, diagnostics.clone()).and_then(print);
    if let Some(path) = target {
        let failure = done.as_ref().err().map(|error| match error {
            Failure::Source(message) | Failure::Usage(message) => message.as_str(),
        });
        // A missing side report cannot change the verification result or its output.
        let _ = diagnostics.write(&path, failure, Path::new("Dataset.toml").is_file());
    }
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

#[cfg(test)]
pub fn command(
    root: &Path,
    arguments: &[String],
    own: impl FnOnce(&mut Readers),
) -> Result<String, Failure> {
    execute(root, arguments, own, Diagnostics::default())
}

pub(crate) fn execute(
    root: &Path,
    arguments: &[String],
    own: impl FnOnce(&mut Readers),
    diagnostics: Diagnostics,
) -> Result<String, Failure> {
    let mut own: Option<SetReaders> = Some(Box::new(own));
    let usage = |problem: &str| Failure::Usage(problem.into());
    let (command, arguments) = arguments.split_first().ok_or(usage("Give a command."))?;
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        return Ok(USAGE.into());
    }
    if command == "version" {
        let version = env!("CARGO_PKG_VERSION");
        return Ok(format!(
            "checkable-source {version}\tlaw, document, relation"
        ));
    }
    if command == "manifest" {
        return match arguments {
            [] => preview(root)
                .map(|answer| answer.line())
                .map_err(Failure::Source),
            _ => Err(usage("manifest takes nothing, or --stdin alone.")),
        };
    }
    if command == "restore-plan" && arguments == ["--json"] {
        return crate::restore::plan(root, false, false).map_err(Failure::Source);
    }
    if command == "restore-check" && (arguments.is_empty() || arguments == ["--place"]) {
        return crate::restore::plan(root, true, !arguments.is_empty()).map_err(Failure::Source);
    }
    if command == "restore-verify" {
        let [flag, id, rest @ ..] = arguments else {
            return Err(usage("Expected --id <path> [--check]"));
        };
        if flag != "--id" || !(rest.is_empty() || rest == ["--check"]) {
            return Err(usage("Expected --id <path> [--check]"));
        }
        return crate::restore::verify(root, id, !rest.is_empty()).map_err(Failure::Source);
    }
    let mut inputs = Inputs::settings(root).map_err(Failure::Source)?;
    inputs.diagnostics = diagnostics;
    if let Some(answer) = records::command(root, &inputs, command, arguments, &mut own)? {
        return Ok(answer);
    }
    let own = own.take().unwrap_or(Box::new(|_| {}));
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
        let manifest = inputs.manifest().map_err(Failure::Source)?;
        let wrong = |problem: String| format!("wrong_reader\tSource.toml\t{problem}");
        let settings = manifest
            .settings()
            .map_err(wrong)
            .map_err(Failure::Source)?;
        // `records::command` has already answered for a Source that isn't a law.
        Ok(settings.unwrap_or_default())
    };
    let source = |own: Box<dyn FnOnce(&mut Readers) + '_>| {
        let mut settings = settings()?;
        let shapes = std::mem::take(&mut settings.numbers);
        let mut readers = Readers::new(settings, true);
        own(&mut readers);
        Source::load(&inputs, readers, shapes).map_err(Failure::Source)
    };
    let lines = |lines: Vec<String>| lines.join("\n");
    let stopped = |source: &Source, problem: String| {
        Failure::Source(lines([vec![problem], source.unread()].concat()))
    };
    match (command.as_str(), &words[..]) {
        ("check-inputs", []) => {
            let source = source(Box::new(own))?;
            let check = || {
                source.require_clean_inputs()?;
                let found = [source.describe()?, source.statuses()?];
                let rests = [
                    source.archive_lines()?,
                    source.days()?,
                    source.absences()?,
                    source.rights(),
                ];
                Ok(lines([&found[..], &rests].concat().concat()))
            };
            check().map_err(|problem| stopped(&source, problem))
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
            look().map_err(|problem| stopped(&source, problem))
        }
        ("build-package", [out]) => {
            let source = source(Box::new(own))?;
            let build = || {
                let pin = source.build_package(Path::new(out))?;
                let built = format!("built {} in {out}", source.name()?);
                let found = [vec![built, format!("pin\t{pin}")], source.statuses()?];
                let rests = [
                    source.archive_lines()?,
                    source.days()?,
                    source.absences()?,
                    source.rights(),
                ];
                Ok(lines([&found[..], &rests].concat().concat()))
            };
            build().map_err(|problem| stopped(&source, problem))
        }
        ("read", [kind @ ("edition" | "list" | "parts" | "digests"), file @ ..])
            if file.len() < 2 =>
        {
            let mut readers = Readers::new(settings()?, false);
            own(&mut readers);
            let data = match file {
                [path] => read_path(root, path),
                _ => standard_input(usize::MAX),
            };
            let data = data.map_err(Failure::Source)?;
            let answer = match *kind {
                "edition" => readers
                    .read_edition(&data)
                    .map(|answer| edition_json(&answer)),
                "list" => (readers.list)(&data).map(|answer| list_json(&answer)),
                "digests" => (readers.digests)(&data).map(|answer| digests_json(&answer)),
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

pub(crate) fn standard_input(most: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let read = std::io::stdin().take(most as u64).read_to_end(&mut data);
    read.map(|_| data)
        .map_err(|error| format!("standard input: {error}"))
}
