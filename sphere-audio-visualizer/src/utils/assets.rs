use std::{env, path::PathBuf};

/// Returns the path of a file or directory in the `assets` directory, which is looked up in
/// the working directory and next to the executable.
///
/// # Panics
///
/// Panics if it does not exist, the application can't run without it.
pub fn asset_path(name: &str) -> PathBuf {
    let executable_dir = env::current_exe()
        .ok()
        .and_then(|executable| Some(executable.parent()?.to_path_buf()));
    let candidates: Vec<_> = [Some(PathBuf::from(".")), executable_dir]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("assets").join(name))
        .collect();

    candidates
        .iter()
        .find(|path| path.exists())
        .unwrap_or_else(|| panic!("asset {name} not found, looked for {candidates:?}"))
        .clone()
}
