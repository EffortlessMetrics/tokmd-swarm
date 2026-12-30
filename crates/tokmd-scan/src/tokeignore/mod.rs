//! # tokmd-scan::tokeignore
//!
//! **Tier 1 (Template Generation)**
//!
//! Template generation for `.tokeignore` files. Provides profile-based templates
//! for common project types.
//!
//! ## What belongs here
//! * `.tokeignore` template content by profile
//! * Template writing to disk or stdout
//! * Force overwrite logic
//!
//! ## What does NOT belong here
//! * Parsing or applying ignore patterns (tokei handles this)
//! * Scanning logic
//! * Modifying existing `.tokeignore` files (only create/overwrite)

#![deny(clippy::print_stdout, clippy::let_underscore_must_use, unused_must_use)]

use std::fs;
use std::path::PathBuf;

use anyhow::{Result, bail};

mod templates;

/// Template selection profile for `.tokeignore` generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitProfile {
    Default,
    Rust,
    Node,
    Mono,
    Python,
    Go,
    Cpp,
}

/// CLI-independent init options for creating `.tokeignore` templates.
#[derive(Debug, Clone)]
pub struct InitArgs {
    pub dir: PathBuf,
    pub force: bool,
    pub print: bool,
    pub template: InitProfile,
    pub non_interactive: bool,
}

pub fn init_tokeignore(args: &InitArgs) -> Result<Option<PathBuf>> {
    let template = templates::template(args.template);

    if args.print {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        out.write_all(template.as_bytes())?;
        out.flush()?;
        return Ok(None);
    }

    let dir: PathBuf = args.dir.clone();
    if !dir.exists() {
        bail!("Directory does not exist: {}", dir.display());
    }

    let path = dir.join(".tokeignore");
    if path.exists() && !args.force {
        bail!(
            "{} already exists. Use --force to overwrite, or --print to just view the template.",
            path.display()
        );
    }

    fs::write(&path, template)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;

    fn make_args(profile: InitProfile, print: bool, force: bool, dir: PathBuf) -> InitArgs {
        InitArgs {
            dir,
            force,
            print,
            template: profile,
            non_interactive: true,
        }
    }

    #[test]
    fn test_init_writes_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let args = make_args(InitProfile::Default, false, false, dir.path().to_path_buf());
        let result = init_tokeignore(&args)?;
        assert!(result.is_some());
        let path = result.context("expected a written .tokeignore path")?;
        assert!(path.exists());
        let content = fs::read_to_string(&path)?;
        assert!(content.contains("# .tokeignore"));
        Ok(())
    }

    #[test]
    fn test_init_rust_profile_writes_rust_template() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let args = make_args(InitProfile::Rust, false, false, dir.path().to_path_buf());
        let result = init_tokeignore(&args)?;
        let path = result.context("expected a written .tokeignore path")?;
        let content = fs::read_to_string(path)?;
        assert!(content.contains("(Rust)"));
        Ok(())
    }

    #[test]
    fn test_init_refuses_overwrite_without_force() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join(".tokeignore"), "existing")?;
        let args = make_args(InitProfile::Default, false, false, dir.path().to_path_buf());
        let result = init_tokeignore(&args);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("already exists"));
        Ok(())
    }

    #[test]
    fn test_init_overwrites_with_force() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join(".tokeignore"), "old content")?;
        let args = make_args(InitProfile::Default, false, true, dir.path().to_path_buf());
        let result = init_tokeignore(&args)?;
        assert!(result.is_some());
        let content = fs::read_to_string(dir.path().join(".tokeignore"))?;
        assert!(content.contains("# .tokeignore"));
        Ok(())
    }

    #[test]
    fn test_init_print_returns_none() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let args = make_args(InitProfile::Default, true, false, dir.path().to_path_buf());
        let result = init_tokeignore(&args)?;
        assert!(result.is_none());
        Ok(())
    }

    #[test]
    fn test_init_nonexistent_dir_errors() {
        let args = make_args(
            InitProfile::Default,
            false,
            false,
            PathBuf::from("/nonexistent/dir/that/does/not/exist"),
        );
        let result = init_tokeignore(&args);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("does not exist"));
    }
}
