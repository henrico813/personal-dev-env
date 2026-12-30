//! Builds the generated pages from the code. Read `write_pages` first.
//! No file here may name the commands layer, so each caller passes
//! clap's command tree in.

pub mod flags;

use std::fs;
use std::io;
use std::path::Path;

use crate::shared::HubError;

/// Writes each generated page whose text changed. `root` is the `hub/`
/// folder. Returns one line per page, `wrote <path>` or
/// `unchanged <path>`.
///
/// # Errors
///
/// `HubError::File` when a page cannot be read or written, such as when
/// `docs/reference/` is missing.
pub fn write_pages(root: &Path, cli: clap::Command) -> Result<Vec<String>, HubError> {
    let flags_page = flags::build_flags_page(cli);
    let flags_line = write_stale_page(root, flags::FLAGS_PAGE, &flags_page)?;
    Ok(vec![flags_line])
}

/// Writes `text` whole to `page`, a path under `root`, when the file
/// differs, and returns the page's line. A missing file counts as
/// empty.
fn write_stale_page(root: &Path, page: &str, text: &str) -> Result<String, HubError> {
    let path = root.join(page);
    let on_disk = match fs::read_to_string(&path) {
        Ok(on_disk) => on_disk,
        Err(source) if source.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => return Err(HubError::File { path, source }),
    };
    let is_stale = on_disk != text;
    if !is_stale {
        return Ok(format!("unchanged {page}"));
    }
    fs::write(&path, text).map_err(|source| HubError::File { path, source })?;
    Ok(format!("wrote {page}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `make docs` is the one fix the stale page failure names. It must
    /// write a missing page with the built text and say `unchanged` only
    /// for a page that matches, or it would leave a stale page behind.
    #[test]
    fn write_pages_rewrites_only_stale_pages() {
        let root = std::env::temp_dir().join(format!("hub-write-pages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("docs/reference")).unwrap();
        let cli = clap::Command::new("hub").subcommand(clap::Command::new("park"));

        let first = write_pages(&root, cli.clone());
        let written = fs::read_to_string(root.join(flags::FLAGS_PAGE));
        let second = write_pages(&root, cli.clone());
        // Nothing above panics on a failed write, so a failing run
        // still removes its folder.
        let _ = fs::remove_dir_all(&root);

        assert_eq!(first.unwrap(), ["wrote docs/reference/flags.md"]);
        assert_eq!(written.unwrap(), flags::build_flags_page(cli));
        assert_eq!(second.unwrap(), ["unchanged docs/reference/flags.md"]);
    }
}
