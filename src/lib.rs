//! ai2cdr: convert Adobe Illustrator (.ai) drawings to CorelDRAW (.cdr) files.

pub mod ai;
pub mod cdr;
pub mod model;
pub mod svg;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub use cdr::Stats;
pub use model::Drawing;

/// Result of converting one file.
#[derive(Debug, Clone)]
pub struct Report {
    pub output: PathBuf,
    pub stats: Stats,
    pub page_inches: (f64, f64),
    pub warnings: Vec<String>,
}

/// Convert in memory: .ai bytes in, .cdr bytes out.
pub fn convert_bytes(ai: &[u8]) -> Result<(Vec<u8>, Drawing, Stats)> {
    let drawing = ai::read_ai(ai)?;
    let (cdr, stats) = cdr::write_cdr(&drawing, cdr::seed_for(ai))?;
    Ok((cdr, drawing, stats))
}

/// Default output path: same folder and name, `.cdr` extension.
pub fn default_output(input: &Path) -> PathBuf {
    input.with_extension("cdr")
}

/// Convert a file on disk.
pub fn convert_file(input: &Path, output: &Path) -> Result<Report> {
    let bytes = std::fs::read(input).with_context(|| format!("cannot read {}", input.display()))?;
    let (cdr, drawing, stats) =
        convert_bytes(&bytes).with_context(|| format!("cannot convert {}", input.display()))?;
    std::fs::write(output, cdr).with_context(|| format!("cannot write {}", output.display()))?;
    Ok(Report {
        output: output.to_path_buf(),
        stats,
        page_inches: (drawing.width / 72.0, drawing.height / 72.0),
        warnings: drawing.warnings,
    })
}
