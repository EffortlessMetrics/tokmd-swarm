//! Plan literal output exclusions before creating a run directory.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};

use crate::cli::RunArgs;
use crate::context_pack::bundle_scan_paths;
use tokmd_scan::__cli::{AnalysisScan, scan_for_analysis};
use tokmd_settings::ScanOptions;

mod members;

pub(super) fn prepare(
    args: &RunArgs,
    options: &ScanOptions,
    max_files: Option<usize>,
) -> Result<(AnalysisScan, PathBuf)> {
    let scan = |outputs: &[PathBuf]| {
        let paths = outputs.iter().map(PathBuf::as_path).collect::<Vec<_>>();
        scan_for_analysis(&args.paths, options, max_files, &paths)
    };

    if let Some(dir) = &args.output_dir {
        let inventory = scan(&bundle_outputs(dir, args)?)?;
        fs::create_dir_all(dir).context("Failed to create output directory")?;
        return Ok((inventory, dir.clone()));
    }

    let id = args
        .name
        .clone()
        .unwrap_or_else(|| format!("run-{}", super::now_ms()));
    let local = Path::new(".runs/tokmd");
    let outputs = previous_runs(local, args)?;
    let inventory = scan(&outputs)?;
    let dir = local.join(&id);
    if fs::create_dir_all(&dir).is_ok() {
        return Ok((inventory, dir));
    }

    // Only probe OS state after local creation fails. A previously populated
    // fallback inside the input tree needs its own exclusions before writing.
    let fallback = dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("tokmd/runs");
    let previous = previous_runs(&fallback, args)?;
    let inventory = if previous.is_empty() {
        inventory
    } else {
        drop(inventory);
        let mut all = outputs;
        all.extend(previous);
        scan(&all)?
    };
    let dir = fallback.join(id);
    fs::create_dir_all(&dir).context("Failed to create output directory")?;
    Ok((inventory, dir))
}

fn bundle_outputs(dir: &Path, args: &RunArgs) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        // Creating an unresolved prefix could turn a missing destination
        // into an existing input directory. Plain missing paths can still
        // fall back to the state directory if .runs is unavailable.
        if dir.components().any(|part| part == Component::ParentDir) {
            tokmd_scan::__cli::destination_path(dir)?;
        }
        return Ok(Vec::new());
    }
    if bundle_scan_paths(dir, &args.paths, &[]).is_none() {
        return Ok(vec![dir.to_owned()]);
    }
    let roots = args
        .paths
        .iter()
        .map(fs::canonicalize)
        .collect::<std::io::Result<Vec<_>>>()?;
    members::outputs(&dir.canonicalize()?, &roots, Some(args))
}

fn previous_runs(collection: &Path, args: &RunArgs) -> Result<Vec<PathBuf>> {
    if let Some(name) = &args.name {
        return bundle_outputs(&collection.join(name), args);
    }
    if !collection.is_dir() {
        return Ok(Vec::new());
    }
    if bundle_scan_paths(collection, &args.paths, &[]).is_none() {
        return Ok(vec![collection.to_owned()]);
    }

    // The collection also contains explicit inputs. A name can itself be
    // nested, so retain all source siblings and omit only recognized members.
    let roots = args
        .paths
        .iter()
        .map(fs::canonicalize)
        .collect::<std::io::Result<Vec<_>>>()?;
    mixed_collection_outputs(collection.canonicalize()?, &roots)
}

fn mixed_collection_outputs(collection: PathBuf, roots: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut pending = vec![collection];
    let mut outputs = Vec::new();
    while let Some(dir) = pending.pop() {
        // Discovery is best effort. The scanner owns errors for the paths it
        // actually selects, including ignored or unreadable subtrees.
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        // A previous run may have withdrawn its marker. Scanning its
        // remaining reports and backups would treat private data as source.
        crate::receipt_input::ensure_available(&dir)?;
        for entry in entries.flatten() {
            let path = entry.path();
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_dir && entry.file_name() == crate::bundle_generation::STAGE {
                outputs.push(path);
                continue;
            }
            if !is_dir
                || entry.file_name() == ".git"
                || !roots
                    .iter()
                    .any(|root| path.starts_with(root) || root.starts_with(&path))
            {
                continue;
            }
            if completed_run(&path) {
                outputs.extend(members::outputs(&path, roots, None)?);
            }
            pending.push(path);
        }
    }
    outputs.sort();
    outputs.dedup();
    Ok(outputs)
}

fn completed_run(dir: &Path) -> bool {
    let marker = dir.join("receipt.json");
    if !marker.symlink_metadata().is_ok_and(|meta| meta.is_file())
        || !dir
            .join("export.jsonl")
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file())
    {
        return false;
    }
    // Generated markers contain only a version, a timestamp and three
    // fixed names. Bound discovery even for unrelated files of that name.
    let Ok(file) = fs::File::open(marker) else {
        return false;
    };
    let reader = std::io::BufReader::new(file.take(1024));
    serde_json::from_reader::<_, tokmd_types::RunReceipt>(reader).is_ok_and(|receipt| {
        receipt.lang_file == "lang.json"
            && receipt.module_file == "module.json"
            && receipt.export_file == "export.jsonl"
    })
}
