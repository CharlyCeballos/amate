//! The command line: `amate file`, `amate file:line[:column]` and Notepad++'s `-n<line>`.

use std::ffi::OsString;
use std::path::PathBuf;

use amate_io::instance::Request;

/// One-based, as people write them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub files: Vec<(PathBuf, Option<Target>)>,
    pub unknown_options: Vec<String>,
}

impl Args {
    /// With the paths complete, since the request can come from a process that runs elsewhere.
    pub fn from_request(request: &Request) -> Self {
        let arguments = request.arguments.iter().cloned();
        let mut args = parse(arguments, |path| request.directory.join(path).exists());
        for (path, _) in &mut args.files {
            *path = request.directory.join(&*path);
        }
        args
    }
}

/// `exists` tells whether a path names something on disk; tests replace it.
fn parse(arguments: impl Iterator<Item = OsString>, exists: impl Fn(&str) -> bool) -> Args {
    let mut args = Args::default();
    let mut line_option = None;
    for argument in arguments {
        // Only paths that are not valid Unicode, which cannot carry a suffix or be an option.
        let Some(text) = argument.to_str() else {
            args.files.push((argument.into(), None));
            continue;
        };
        if exists(text) {
            args.files.push((text.into(), None));
        } else if let Some(line) = text.strip_prefix("-n").and_then(positive) {
            line_option = Some(Target { line, column: 1 });
        } else if text.starts_with('-') {
            args.unknown_options.push(text.to_owned());
        } else {
            args.files.push(split_target(text));
        }
    }
    if let Some(target) = line_option {
        for (_, file_target) in &mut args.files {
            file_target.get_or_insert(target);
        }
    }
    args
}

fn positive(text: &str) -> Option<usize> {
    text.parse().ok().filter(|number| *number > 0)
}

/// `C:\notes.txt` has a colon too, so only a numeric suffix after a non-empty path counts.
fn split_target(text: &str) -> (PathBuf, Option<Target>) {
    let split = |text: &str| -> Option<(String, usize)> {
        let (path, number) = text.rsplit_once(':')?;
        (!path.is_empty()).then_some((path.to_owned(), positive(number)?))
    };
    let Some((rest, last)) = split(text) else {
        return (text.into(), None);
    };
    match split(&rest) {
        Some((path, line)) => (path.into(), Some(Target { line, column: last })),
        None => (
            rest.into(),
            Some(Target {
                line: last,
                column: 1,
            }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_with(arguments: &[&str], existing: &[&str]) -> Args {
        parse(arguments.iter().map(OsString::from), |path| {
            existing.contains(&path)
        })
    }

    fn at(path: &str, line: usize, column: usize) -> (PathBuf, Option<Target>) {
        (path.into(), Some(Target { line, column }))
    }

    #[test]
    fn a_numeric_suffix_is_a_position() {
        let args = parse_with(
            &["a.rs:12", "b.rs:3:7", r"C:\x\c.txt:5", "d.txt"],
            &["d.txt"],
        );
        let expected = [
            at("a.rs", 12, 1),
            at("b.rs", 3, 7),
            at(r"C:\x\c.txt", 5, 1),
            ("d.txt".into(), None),
        ];
        assert_eq!(args.files, expected);
    }

    #[test]
    fn a_file_whose_name_looks_like_a_position_wins() {
        assert_eq!(
            parse_with(&["log:12"], &["log:12"]).files,
            [("log:12".into(), None)]
        );
        assert_eq!(parse_with(&["-n5"], &["-n5"]).files, [("-n5".into(), None)]);
    }

    #[test]
    fn paths_with_colons_that_are_not_positions_stay_whole() {
        for path in [r"C:\nuevo.txt", "a:b", "a.txt:0", ":5", "a.txt:"] {
            assert_eq!(
                parse_with(&[path], &[]).files,
                [(path.into(), None)],
                "{path}"
            );
        }
    }

    #[test]
    fn the_line_option_of_notepad_applies_to_the_files() {
        let args = parse_with(&["-n42", "a.txt", "b.txt:7"], &["a.txt"]);
        assert_eq!(args.files, [at("a.txt", 42, 1), at("b.txt", 7, 1)]);
    }

    #[test]
    fn unknown_options_are_reported_not_opened() {
        let args = parse_with(&["--wat", "-nx"], &[]);
        assert_eq!(args.unknown_options, ["--wat", "-nx"]);
        assert!(args.files.is_empty());
    }
}
