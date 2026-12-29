//! The `zugzip` command.
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::{Error, Options, Stats, pack_stream, unpack_stream};

const HELP: &str = "\
Packs Lichess game files into about a quarter of the published size, and gives back exactly the same text.

Usage:
  zugzip pack FILE [options]     FILE.pgn or FILE.pgn.zst -> FILE.pgn.zug
  zugzip unpack FILE [options]   FILE.pgn.zug -> FILE.pgn
  zugzip test FILE               unpack without saving, to check the file

FILE may be - for standard input; the result then goes to standard output.

Options:
  -o, --output PATH   where to save; - for standard output
  -t, --threads N     blocks at the same time (default: one for each processor)
  -b, --block MB      text in each block, from 1 to 1024 (default 64); larger packs better and takes more memory
      --no-check      do not unpack each block after packing it, which takes about half of the time
  -f, --force         replace a file that is already there
  -q, --quiet         say nothing but errors
  -h, --help          this text
  -V, --version       the version
";

#[derive(Default)]
struct Request {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    options: Options,
    force: bool,
    quiet: bool,
}

fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Request, String> {
    let mut request = Request::default();
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or(format!("{argument} needs a value"));
        let number = |text: String, most: usize| {
            text.parse().ok().filter(|n| (1..=most).contains(n)).ok_or(format!("{argument}: cannot use '{text}'"))
        };
        match argument.as_str() {
            "-o" | "--output" => request.output = Some(value()?.into()),
            "-t" | "--threads" => request.options.threads = number(value()?, 1024)?,
            "-b" | "--block" => request.options.block_size = number(value()?, 1024)? << 20,
            "--no-check" => request.options.check = false,
            "-f" | "--force" => request.force = true,
            "-q" | "--quiet" => request.quiet = true,
            text if text.starts_with('-') && text.len() > 1 => return Err(format!("unknown option {text}")),
            text if request.input.is_none() => request.input = Some(text.into()),
            text => return Err(format!("one file at a time: {text}")),
        }
    }
    Ok(request)
}

fn add_extension(path: &Path, extension: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(extension);
    name.into()
}

fn ends_with(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Where the result goes when nobody says.
fn default_output(input: &Path, packs: bool) -> Result<PathBuf, String> {
    if packs {
        let text = if ends_with(input, "zst") { input.with_extension("") } else { input.into() };
        Ok(add_extension(&text, ".zug"))
    } else if ends_with(input, "zug") {
        Ok(input.with_extension(""))
    } else {
        Err(format!("{}: the name does not end in .zug; say where to save with -o", input.display()))
    }
}

fn amount(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} bytes"),
        1000..1_000_000 => format!("{:.1} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

/// A file being written under another name, which takes its own name when it is whole.
struct Draft {
    file: BufWriter<File>,
    path: PathBuf,
    /// The other name; none for devices and pipes, which are written directly.
    draft: Option<PathBuf>,
}

impl Draft {
    fn new(path: &Path, force: bool) -> Result<Self, String> {
        let special = std::fs::metadata(path).is_ok_and(|found| !found.is_file() && !found.is_dir());
        // Windows says nothing about its null device.
        if special || cfg!(windows) && path.as_os_str().eq_ignore_ascii_case("nul") {
            let file = File::options().write(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok(Self { file: BufWriter::new(file), path: path.into(), draft: None });
        }
        if !force && path.exists() {
            return Err(format!("{} already exists; use --force to replace it", path.display()));
        }
        let draft = add_extension(path, ".part");
        let file = File::create(&draft).map_err(|e| format!("{}: {e}", draft.display()))?;
        Ok(Self { file: BufWriter::with_capacity(1 << 20, file), path: path.into(), draft: Some(draft) })
    }

    fn finish(self) -> io::Result<()> {
        let file = self.file.into_inner().map_err(io::IntoInnerError::into_error)?;
        if let Some(draft) = self.draft {
            file.sync_all()?;
            drop(file);
            std::fs::rename(draft, self.path)?;
        }
        Ok(())
    }

    fn give_up(self) {
        if let Some(draft) = self.draft {
            drop(self.file);
            let _ = std::fs::remove_file(draft);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Pack,
    Unpack,
    Test,
}

fn work(
    action: Action,
    input: impl Read + Send,
    output: &mut dyn Write,
    request: &Request,
    progress: impl FnMut(&Stats),
) -> Result<Stats, Error> {
    let mut output = output;
    if action == Action::Pack {
        pack_stream(input, &mut output, &request.options, progress)
    } else {
        unpack_stream(input, &mut output, &request.options, progress)
    }
}

fn act(action: Action, request: &Request, out: &mut dyn Write, errors: &mut dyn Write) -> Result<(), String> {
    let input = request.input.as_deref().ok_or("which file?")?;
    let dash = Path::new("-");
    let output = match &request.output {
        _ if action == Action::Test => None,
        Some(path) => Some(path.clone()),
        None if input == dash => Some(dash.into()),
        None => Some(default_output(input, action == Action::Pack)?),
    };
    let source: Box<dyn Read + Send> = if input == dash {
        Box::new(io::stdin())
    } else {
        Box::new(File::open(input).map_err(|e| format!("{}: {e}", input.display()))?)
    };
    let mut draft = match &output {
        Some(path) if path != dash => Some(Draft::new(path, request.force)?),
        _ => None,
    };

    let start = Instant::now();
    let live = !request.quiet && io::stderr().is_terminal();
    let progress = |stats: &Stats| {
        if live {
            let _ = write!(errors, "\r{} of text, {} packed ", amount(stats.text_bytes), amount(stats.packed_bytes));
            let _ = errors.flush();
        }
    };
    let result = match (&mut draft, &output) {
        (Some(draft), _) => work(action, source, &mut draft.file, request, progress),
        (None, Some(_)) => work(action, source, out, request, progress),
        (None, None) => work(action, source, &mut io::sink(), request, progress),
    };
    if live {
        let _ = write!(errors, "\r{:60}\r", "");
    }
    let stats = match (result, draft) {
        (Ok(stats), Some(draft)) => draft.finish().map(|()| stats).map_err(Error::Io),
        (Ok(stats), None) => Ok(stats),
        (Err(error), draft) => {
            draft.into_iter().for_each(Draft::give_up);
            Err(error)
        }
    };
    let stats = stats.map_err(|e| format!("{}: {e}", input.display()))?;
    if request.quiet {
        return Ok(());
    }
    // What the person reads goes to standard error, so it never mixes with the result.
    let seconds = start.elapsed().as_secs_f64();
    let (text, packed) = (amount(stats.text_bytes), amount(stats.packed_bytes));
    let _ = match action {
        Action::Pack => {
            let odd = if stats.odd > 0 { format!(", {} pieces kept as text", stats.odd) } else { String::new() };
            writeln!(errors, "{text} of text -> {packed} in {seconds:.1} s: {} games{odd}", stats.games)
        }
        Action::Unpack => writeln!(errors, "{packed} -> {text} of text in {seconds:.1} s, checksums right"),
        Action::Test => writeln!(errors, "{}: whole, {text} of text", input.display()),
    };
    Ok(())
}

/// Runs the command and returns its exit code: 0 for success, 1 for a failure, 2 for wrong arguments.
pub fn run(arguments: impl IntoIterator<Item = String>, out: &mut dyn Write, errors: &mut dyn Write) -> u8 {
    let mut arguments = arguments.into_iter();
    let command = arguments.next().unwrap_or_default();
    let rest: Vec<String> = arguments.collect();
    if matches!(command.as_str(), "-h" | "--help" | "help") || rest.iter().any(|a| a == "-h" || a == "--help") {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    if matches!(command.as_str(), "-V" | "--version") {
        let _ = writeln!(out, "zugzip {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let action = match command.as_str() {
        "pack" => Action::Pack,
        "unpack" => Action::Unpack,
        "test" => Action::Test,
        _ => {
            let _ = write!(errors, "{HELP}");
            return 2;
        }
    };
    let request = match parse(rest.into_iter()) {
        Ok(request) => request,
        Err(why) => {
            let _ = writeln!(errors, "zugzip: {why}");
            return 2;
        }
    };
    match act(action, &request, out, errors) {
        Ok(()) => 0,
        Err(why) => {
            let _ = writeln!(errors, "zugzip: {why}");
            1
        }
    }
}
