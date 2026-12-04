//! Command line: ai2cdr [options] FILE.ai [FILE.ai ...]

use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
ai2cdr - convert Adobe Illustrator (.ai) files to CorelDRAW (.cdr)

USAGE:
    ai2cdr [OPTIONS] FILE.ai [FILE.ai ...]

Each FILE.ai is written next to itself as FILE.cdr (CorelDRAW X6 format,
opens in CorelDRAW X6 through 2025).

OPTIONS:
    -o, --output PATH   Output file (only with a single input)
    -f, --force         Overwrite existing .cdr files
        --svg           Also write FILE.preview.svg showing what was read
    -q, --quiet         Only print errors
    -h, --help          Show this help
    -V, --version       Show the version
";

fn main() -> ExitCode {
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut force = false;
    let mut svg = false;
    let mut quiet = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("-h" | "--help") => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                println!("ai2cdr {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            Some("-o" | "--output") => match args.next() {
                Some(p) => output = Some(PathBuf::from(p)),
                None => {
                    eprintln!("error: --output needs a path");
                    return ExitCode::from(2);
                }
            },
            Some("-f" | "--force") => force = true,
            Some("--svg") => svg = true,
            Some("-q" | "--quiet") => quiet = true,
            Some(s) if s.starts_with('-') && s.len() > 1 => {
                eprintln!("error: unknown option {s} (see --help)");
                return ExitCode::from(2);
            }
            _ => inputs.push(PathBuf::from(a)),
        }
    }
    if inputs.is_empty() {
        eprint!("{HELP}");
        return ExitCode::from(2);
    }
    if output.is_some() && inputs.len() > 1 {
        eprintln!("error: --output works with a single input file");
        return ExitCode::from(2);
    }

    let mut failed = 0;
    for input in &inputs {
        let out = output
            .clone()
            .unwrap_or_else(|| ai2cdr::default_output(input));
        if out.exists() && !force {
            eprintln!(
                "skip: {} already exists (use --force to overwrite)",
                out.display()
            );
            failed += 1;
            continue;
        }
        match ai2cdr::convert_file(input, &out) {
            Ok(r) => {
                if !quiet {
                    println!(
                        "ok: {} -> {} ({} curves, {} layers, page {:.2} x {:.2} in)",
                        input.display(),
                        r.output.display(),
                        r.stats.curves,
                        r.stats.layers,
                        r.page_inches.0,
                        r.page_inches.1
                    );
                    for w in &r.warnings {
                        println!("  warning: {w}");
                    }
                }
                if svg {
                    let p = input.with_extension("preview.svg");
                    let res = std::fs::read(input)
                        .map_err(anyhow::Error::from)
                        .and_then(|b| ai2cdr::ai::read_ai(&b))
                        .and_then(|d| Ok(std::fs::write(&p, ai2cdr::svg::to_svg(&d))?));
                    if let Err(e) = res {
                        eprintln!("  svg preview failed: {e:#}");
                    }
                }
            }
            Err(e) => {
                eprintln!("error: {e:#}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
