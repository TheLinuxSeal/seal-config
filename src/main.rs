mod folder;
mod lsp;

use sealconf::{ConfigFile, ConfigFiles, Data, Diagnostic, Error, Format, Node, Source};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Usage:
  sealconf build <TEMPLATE> <CONFIG> [-f <FORMAT>] [--origins] [-o <FILE>]
      Compiles a config. FORMAT is compiled (the default), json, yaml, toml or nix.
      Prints the result unless -o is given. With --origins, the result has three parts:
      `config`, the `files` that were read, and `origins`, which has the same shape as
      `config` and says which file sets each value, counted from 0.
  sealconf check <TEMPLATE> [CONFIG]
      Checks a template, or a config against its template.
  sealconf parse [--ast] <template|config> <FILE>
      Checks only a file's syntax. --ast also prints its syntax tree.
  sealconf lsp
      Runs a language server, for editors.";

/// Errors printed before the rest are only counted.
const MAX_SHOWN: usize = 20;

#[derive(Default)]
struct Args {
    positional: Vec<OsString>,
    ast: bool,
    origins: bool,
    format: Option<OsString>,
    output: Option<PathBuf>,
}

/// Returns `None` if an option is unknown, repeated or has no value.
fn parse_args(args: impl Iterator<Item = OsString>) -> Option<Args> {
    let mut parsed = Args::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        let repeated = match arg.to_str() {
            Some("--ast") => std::mem::replace(&mut parsed.ast, true),
            Some("--origins") => std::mem::replace(&mut parsed.origins, true),
            Some("-f" | "--format") => parsed.format.replace(args.next()?).is_some(),
            Some("-o" | "--output") => parsed.output.replace(args.next()?.into()).is_some(),
            Some(option) if option.starts_with('-') => return None,
            _ => {
                parsed.positional.push(arg);
                false
            }
        };
        if repeated {
            return None;
        }
    }
    Some(parsed)
}

fn main() -> ExitCode {
    if std::env::args_os().any(|arg| arg == "--help" || arg == "-h") {
        return print(&format!("{USAGE}\n"));
    }
    if std::env::args_os().skip(1).eq(["lsp"]) {
        return lsp::serve();
    }
    let result = parse_args(std::env::args_os().skip(1)).and_then(|args| run(&args));
    match result {
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Some(Ok(output)) => print(&output),
        Some(Err(errors)) => {
            for error in errors.iter().take(MAX_SHOWN) {
                eprintln!("{error}");
            }
            if errors.len() > MAX_SHOWN {
                eprintln!("... and {} more errors", errors.len() - MAX_SHOWN);
            }
            ExitCode::FAILURE
        }
    }
}

/// Text to print on success, or a list of error messages.
type Outcome = Result<String, Vec<String>>;

/// Runs a command. Returns `None` if the arguments make no sense.
fn run(args: &Args) -> Option<Outcome> {
    let (command, files) = args.positional.split_first()?;
    let files: Vec<&Path> = files.iter().map(Path::new).collect();
    let builds = args.format.is_some() || args.output.is_some() || args.origins;
    match (command.to_str()?, files.as_slice()) {
        ("build", [template, config]) if !args.ast => {
            let format = match args.format.as_ref().map(|format| format.to_str()) {
                None | Some(Some("compiled")) => None,
                Some(name) => Some(Format::from_name(name?)?),
            };
            if args.origins && format.is_none() {
                return None;
            }
            Some(build(template, config, format, args))
        }
        ("check", [template]) if !args.ast && !builds => Some(check_template(template)),
        ("check", [template, config]) if !args.ast && !builds => {
            let ok = |_| format!("{}: OK\n", config.display());
            Some(load(template, config).map(ok))
        }
        ("parse", [kind, file]) if !builds => match kind.to_str() {
            Some("template") => Some(parse(file, true, args.ast)),
            Some("config") => Some(parse(file, false, args.ast)),
            _ => None,
        },
        _ => None,
    }
}

fn read(file: &Path) -> Result<String, Vec<String>> {
    let bytes = std::fs::read(file).map_err(|e| vec![format!("{}: {e}", file.display())])?;
    let text = sealconf::decode(&bytes).map_err(|e| located(file, &e))?;
    Ok(text.to_string())
}

fn located(file: &Path, error: &Error) -> Vec<String> {
    vec![format!("{}:{error}", file.display())]
}

fn parse(file: &Path, is_template: bool, show_ast: bool) -> Outcome {
    let src = read(file)?;
    let ast = if is_template {
        sealconf::parse_template(&src).map(|ast| format!("{ast:#?}\n"))
    } else {
        sealconf::parse_config(&src).map(|ast| format!("{ast:#?}\n"))
    }
    .map_err(|e| located(file, &e))?;
    if show_ast {
        return Ok(ast);
    }
    Ok(format!("{}: syntax OK\n", file.display()))
}

fn check_template(template: &Path) -> Outcome {
    sealconf::parse_template(&read(template)?)
        .and_then(|ast| sealconf::check_template(&ast))
        .map_err(|e| located(template, &e))?;
    Ok(format!("{}: OK\n", template.display()))
}

struct Loaded {
    root: Node,
    origins: Node,
    template: String,
    config: ConfigFiles,
}

fn load(template_file: &Path, config_file: &Path) -> Result<Loaded, Vec<String>> {
    let (template, config) = (read(template_file)?, read(config_file)?);
    // Imports are relative to the real file. Something like a pipe has no real path.
    let real = sealconf::real_path(config_file).unwrap_or_else(|_| config_file.to_path_buf());
    let config = ConfigFiles::read(real, &config, sealconf::read_import);
    let name = |file| show_file(&config, file, config_file);
    let show = |diagnostic: &Diagnostic| {
        let file = match diagnostic.source {
            Source::Template => template_file.to_path_buf(),
            Source::Config(file) => name(file),
        };
        let mut text = format!("{}:{}", file.display(), diagnostic.error);
        for note in &diagnostic.notes {
            text += &format!("\n  note: {}:{}", name(note.file).display(), note.error);
        }
        text
    };
    let (root, origins) = sealconf::load_with_origins(&template, &config)
        .map_err(|errors| errors.iter().map(show).collect::<Vec<_>>())?;
    Ok(Loaded {
        root,
        origins,
        template,
        config,
    })
}

/// The path to show for a file of a config. Files in the config's folder are shown
/// relative to it, in the way that the user wrote it.
fn show_file(config: &ConfigFiles, file: usize, config_file: &Path) -> PathBuf {
    let files = config.files();
    if file == 0 {
        return config_file.to_path_buf();
    }
    let path = &files[file].path;
    let inside = files[0]
        .path
        .parent()
        .and_then(|folder| path.strip_prefix(folder).ok());
    match inside {
        Some(inside) => config_file.with_file_name("").join(inside),
        None => path.clone(),
    }
}

/// Adds the files and the origins to a result.
fn with_origins(loaded: &Loaded) -> Node {
    let files = loaded.config.files();
    let folder = files[0].path.parent().unwrap_or(Path::new(""));
    let show = |file: &ConfigFile| {
        let path = relative(&file.path, folder);
        Data::String(path.to_string_lossy().replace('\\', "/"))
    };
    Node::Object(vec![
        ("config".into(), loaded.root.clone()),
        (
            "files".into(),
            Node::Value(Data::List(files.iter().map(show).collect())),
        ),
        ("origins".into(), loaded.origins.clone()),
    ])
}

/// The path from a folder to a file. Both must be real paths.
fn relative(path: &Path, folder: &Path) -> PathBuf {
    let up = folder.ancestors().enumerate();
    let found = up.into_iter().find_map(|(count, folder)| {
        let rest = path.strip_prefix(folder).ok()?;
        Some(
            std::iter::repeat_n("..", count)
                .collect::<PathBuf>()
                .join(rest),
        )
    });
    found.unwrap_or_else(|| path.to_path_buf())
}

fn build(template: &Path, config: &Path, format: Option<Format>, args: &Args) -> Outcome {
    let loaded = load(template, config)?;
    let text = if let Some(format) = format {
        let export = sealconf::export(&loaded.root, format).map_err(|errors| {
            let show = |e: &String| format!("{}: cannot export: {e}", config.display());
            errors.iter().map(show).collect::<Vec<_>>()
        })?;
        for warning in &export.warnings {
            eprintln!("warning: {warning}");
        }
        match args.origins {
            true => {
                let all = sealconf::export(&with_origins(&loaded), format);
                all.map_err(|_| vec!["cannot export the names of the files".to_string()])?
                    .text
            }
            false => export.text,
        }
    } else {
        sealconf::to_compiled(&loaded.root, &loaded.template, &loaded.config)
    };
    let Some(output) = &args.output else {
        return Ok(text);
    };
    std::fs::write(output, text).map_err(|e| vec![format!("{}: {e}", output.display())])?;
    Ok(format!("wrote {}\n", output.display()))
}

/// Unlike `print!`, a closed pipe is a failure instead of a panic.
fn print(text: &str) -> ExitCode {
    let mut stdout = std::io::stdout();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
