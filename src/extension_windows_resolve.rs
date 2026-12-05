//! Windows executable identity for third-party extensions:
//! path classification, bare-name resolution through an explicit
//! startup-PATH scan, PE verification, and MSVC command-line
//! quoting. Pure logic (no Win32 calls): unit-tested on every
//! platform. The spawn side consumes `resolve_windows_executable`
//! and `build_windows_command_line` only.
//!
//! Provenance: mirrors the reviewed mcp-revolver resolution and
//! quoting helpers; the strict bare-name policy (absolute or
//! explicit-PATH `.exe`, never PATHEXT/script) is shared.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::extension::ExtensionFailure;

/// Reports whether `raw` starts with a Windows drive prefix
/// (`C:`). Pure byte logic; unit-tested on every platform.
pub fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Reports whether `raw` is an ambiguous drive-relative
/// (`C:app.exe`) or root-relative (`\dir\app.exe`) path that
/// depends on ambient per-drive state. Refused at spawn.
pub fn is_ambiguous_windows_relative_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if has_windows_drive_prefix(raw) {
        return !matches!(bytes.get(2), Some(b'\\' | b'/'));
    }
    if matches!(bytes.first(), Some(b'\\' | b'/')) {
        // UNC / verbatim / device paths begin with two separators.
        return !matches!(bytes.get(1), Some(b'\\' | b'/'));
    }
    false
}

/// Reports whether `raw` is strictly absolute (drive-anchored
/// `C:\...` or UNC `\\server\share...`).
pub fn is_strictly_absolute_windows_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if has_windows_drive_prefix(raw) {
        return matches!(bytes.get(2), Some(b'\\' | b'/'));
    }
    bytes.len() > 2
        && matches!(bytes[0], b'\\' | b'/')
        && matches!(bytes[1], b'\\' | b'/')
}

/// Script and shortcut extensions that never resolve as primary
/// executables: invoke through an interpreter `.exe` instead.
/// `PATHEXT` is never consulted.
pub const DISALLOWED_WINDOWS_EXTENSIONS: &[&str] =
    &["bat", "cmd", "pif", "ps1", "vbs", "js"];

/// Normalizes a bare Windows command name to the single `.exe`
/// filename probed in `PATH`. Refuses script/shortcut extensions
/// and any other explicit non-`.exe` extension.
pub fn resolve_windows_bare_candidate_name(
    command: &str,
) -> Result<String, ExtensionFailure> {
    let refused = |reason: String| ExtensionFailure::Start(reason);
    if let Some(ext) = Path::new(command).extension().and_then(OsStr::to_str) {
        if ext.eq_ignore_ascii_case("exe") {
            return Ok(command.to_string());
        }
        return Err(refused(format!(
            "{command}: Windows extensions must be native PE '.exe' \
             binaries; '.{ext}' files are not supported (invoke via an \
             interpreter .exe instead)"
        )));
    }
    Ok(format!("{command}.exe"))
}

/// Scans `path_var` startup `PATH` entries for `probe`, skipping
/// ambiguous entries. Empty entries resolve against `cwd`.
/// Returns the first regular-file candidate; PE verification
/// happens at the spawn step, not here.
pub fn search_startup_path(
    probe: &str,
    path_var: &OsStr,
    cwd: &Path,
) -> Option<PathBuf> {
    use std::env::split_paths;
    for dir in split_paths(path_var) {
        if !dir.as_os_str().is_empty()
            && is_ambiguous_windows_relative_path(&dir.to_string_lossy())
        {
            continue;
        }
        let base = if dir.as_os_str().is_empty() {
            cwd.to_path_buf()
        } else if dir.is_absolute() {
            dir
        } else {
            cwd.join(dir)
        };
        let candidate = base.join(probe);
        if candidate.is_absolute() && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Verifies `path` is a regular file with a valid PE header
/// (`MZ` plus `PE\0\0` at `e_lfanew`). Fail-closed: every
/// unreadable, truncated, or non-PE file refuses before spawn.
pub fn verify_windows_pe_file(
    display: &str,
    path: &Path,
) -> Result<(), ExtensionFailure> {
    let refused = |detail: String| {
        ExtensionFailure::Start(format!("{display}: {detail}"))
    };
    let metadata = std::fs::metadata(path).map_err(|source| {
        refused(format!("cannot stat executable: {source}"))
    })?;
    if !metadata.is_file() {
        return Err(refused("not a regular file".to_string()));
    }
    if metadata.len() < 64 {
        return Err(refused("too small to be a PE binary".to_string()));
    }
    let bytes = std::fs::read(path).map_err(|source| {
        refused(format!("cannot read executable: {source}"))
    })?;
    if bytes.len() < 64 || &bytes[0..2] != b"MZ" {
        return Err(refused("missing MZ header".to_string()));
    }
    let e_lfanew = u32::from_le_bytes(
        bytes[0x3c..0x40].try_into().expect("sliced above"),
    ) as usize;
    if e_lfanew > bytes.len().saturating_sub(4) || e_lfanew > 16 * 1024 * 1024
    {
        return Err(refused("bad e_lfanew".to_string()));
    }
    if &bytes[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return Err(refused("missing PE signature".to_string()));
    }
    Ok(())
}

/// Resolves a registered program to a verified absolute PE path:
/// absolute paths verify directly, ambiguous relative paths
/// refuse, separator-bearing paths resolve against the current
/// directory, and bare names scan startup `PATH`.
pub fn resolve_windows_executable(
    program: &str,
) -> Result<PathBuf, ExtensionFailure> {
    if is_strictly_absolute_windows_path(program) {
        let path = PathBuf::from(program);
        verify_windows_pe_file(program, &path)?;
        return Ok(path);
    }
    if is_ambiguous_windows_relative_path(program) {
        return Err(ExtensionFailure::Start(format!(
            "{program}: drive-relative and root-relative paths are \
             refused; use an absolute path or a bare name"
        )));
    }
    if program.contains(['/', '\\']) {
        let cwd = std::env::current_dir().map_err(|source| {
            ExtensionFailure::Start(format!("cannot read cwd: {source}"))
        })?;
        let path = cwd.join(program);
        verify_windows_pe_file(program, &path)?;
        return Ok(path);
    }
    let probe = resolve_windows_bare_candidate_name(program)?;
    let path_var = std::env::var_os("PATH").ok_or_else(|| {
        ExtensionFailure::Start(format!(
            "{program}: bare command cannot be resolved without PATH"
        ))
    })?;
    let cwd = std::env::current_dir().map_err(|source| {
        ExtensionFailure::Start(format!("cannot read cwd: {source}"))
    })?;
    let path =
        search_startup_path(&probe, &path_var, &cwd).ok_or_else(|| {
            ExtensionFailure::Start(format!(
                "{program}: executable not found in PATH"
            ))
        })?;
    verify_windows_pe_file(program, &path)?;
    Ok(path)
}

/// Quotes one argument with MSVC / `CommandLineToArgvW` rules.
/// Pure logic; unit-tested on every platform.
pub fn quote_windows_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_string();
    }
    let needs_quotes = arg.chars().any(|ch| {
        matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C' | '"')
    });
    if !needs_quotes {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds the full `lpCommandLine` (`argv[0]` plus arguments)
/// with MSVC quoting.
pub fn build_windows_command_line(
    executable: &str,
    args: &[String],
) -> String {
    let mut cmd = quote_windows_arg(executable);
    for arg in args {
        cmd.push(' ');
        cmd.push_str(&quote_windows_arg(arg));
    }
    cmd
}
