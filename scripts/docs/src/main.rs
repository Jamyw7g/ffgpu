//! Convert a list of chapters to NUL-delimited HTML without changing the compiler's dependencies.
use std::{env, error::Error, fs, io::Write};

fn main() -> Result<(), Box<dyn Error>> {
    let options = markdown::Options::gfm();
    let mut out = std::io::stdout().lock();
    for path in env::args_os().skip(1) {
        let source = fs::read_to_string(path)?;
        let html = markdown::to_html_with_options(&source, &options)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        out.write_all(html.as_bytes())?;
        out.write_all(&[0])?;
    }
    Ok(())
}
