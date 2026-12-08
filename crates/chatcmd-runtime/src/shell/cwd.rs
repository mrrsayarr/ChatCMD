use super::{ShellRuntime, io_error};
use crate::{RuntimeError, RuntimeResult};
use std::path::{Path, PathBuf};

impl ShellRuntime {
    /// Canonicalize the requested directory. The canonical (verbatim on
    /// Windows) form is kept for authorization and session identity; only
    /// the path handed to the spawned process is converted in
    /// [`checked_spawn_cwd`].
    pub(super) fn resolve_cwd(
        &self,
        requested: Option<&Path>,
        _additional_scopes: &[PathBuf],
    ) -> RuntimeResult<PathBuf> {
        let path = requested
            .or_else(|| self.inner.config.roots.first().map(PathBuf::as_path))
            .ok_or_else(|| {
                RuntimeError::new(
                    "workspace_root_required",
                    "no working directory or configured root",
                )
            })?;
        path.canonicalize().map_err(io_error)
    }
}

/// Path to pass as the child process working directory.
///
/// On Windows this converts a canonical verbatim path to its normal Win32
/// equivalent only when that conversion is provably the same directory:
/// short local paths (`\\?\C:\…` → `C:\…`) and short UNC paths
/// (`\\?\UNC\srv\share\…` → `\\srv\share\…`) with no special components.
/// Anything else (long paths, device paths, reserved device names,
/// trailing dot/space components, `.`/`..`, ADS-style colons, …) is returned
/// unchanged — never a different directory.
///
/// Verified locally: `cmd.exe` rejects a verbatim current directory
/// ("UNC paths are not supported. Defaulting to Windows directory.") and
/// runs in `C:\Windows`, which also breaks npm/node children, while a
/// normal local path works everywhere. PowerShell and node tolerate both.
pub(super) fn checked_spawn_cwd(executable: &Path, canonical_cwd: &Path) -> RuntimeResult<PathBuf> {
    let spawn_cwd = spawn_cwd(canonical_cwd);
    #[cfg(windows)]
    if is_cmd_executable(executable) && !is_normal_drive_path(&spawn_cwd) {
        // cmd.exe cannot use a verbatim, UNC, long or special-name current
        // directory and would silently fall back to `C:\Windows`. Refuse
        // to spawn in the wrong directory instead.
        return Err(RuntimeError::new(
            "shell_working_directory_unsupported",
            format!(
                "cmd.exe cannot start in working directory '{}'; use a local drive \
                 path of at most {MAX_NORMAL_PATH_UNITS} characters without reserved \
                 device names or trailing dot/space components, or use another shell",
                canonical_cwd.display()
            ),
        ));
    }
    #[cfg(not(windows))]
    let _ = executable;
    Ok(spawn_cwd)
}

#[cfg(not(windows))]
fn spawn_cwd(canonical_cwd: &Path) -> PathBuf {
    canonical_cwd.to_path_buf()
}

/// MAX_PATH is 260 UTF-16 code units including the NUL terminator, so a
/// converted normal path may use at most 259.
#[cfg(windows)]
const MAX_NORMAL_PATH_UNITS: usize = 259;

#[cfg(windows)]
fn spawn_cwd(canonical_cwd: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    let units: Vec<u16> = canonical_cwd.as_os_str().encode_wide().collect();
    const SEP: u16 = b'\\' as u16;
    if units.len() < 4 || units[..4] != [SEP, SEP, b'?' as u16, SEP] {
        return canonical_cwd.to_path_buf();
    }
    // Local verbatim: \\?\X:\rest -> X:\rest
    if units.len() >= 7 && is_ascii_alpha(units[4]) && units[5] == b':' as u16 && units[6] == SEP {
        let normal = &units[4..];
        if normal.len() <= MAX_NORMAL_PATH_UNITS && components_safe(&units[7..], false) {
            return PathBuf::from(std::ffi::OsString::from_wide(normal));
        }
        return canonical_cwd.to_path_buf();
    }
    // UNC verbatim: \\?\UNC\server\share\rest -> \\server\share\rest
    if units.len() >= 8 && eq_ignore_ascii_case(&units[4..8], b"UNC\\") {
        let rest = &units[8..];
        let mut normal = vec![SEP, SEP];
        normal.extend_from_slice(rest);
        if normal.len() <= MAX_NORMAL_PATH_UNITS && components_safe(rest, true) {
            return PathBuf::from(std::ffi::OsString::from_wide(&normal));
        }
    }
    // Any other verbatim/device form (\\.\…, \\?\Volume{…}\…) is kept as-is.
    canonical_cwd.to_path_buf()
}

#[cfg(windows)]
fn components_safe(remainder: &[u16], is_unc_rest: bool) -> bool {
    const SEP: u16 = b'\\' as u16;
    let components: Vec<&[u16]> = remainder.split(|&unit| unit == SEP).collect();
    if is_unc_rest && components.len() < 2 {
        return false;
    }
    for (index, component) in components.iter().enumerate() {
        if component.is_empty() {
            // Only a trailing separator may yield an empty final component.
            if index + 1 != components.len() {
                return false;
            }
            continue;
        }
        // Normal Win32 normalization would change the meaning of these.
        if *component == [b'.' as u16]
            || *component == [b'.' as u16, b'.' as u16]
            || component.ends_with(&[b'.' as u16])
            || component.ends_with(&[b' ' as u16])
        {
            return false;
        }
        if component.iter().any(|&unit| {
            unit < 0x20
                || [
                    b'"' as u16,
                    b':' as u16,
                    b'<' as u16,
                    b'>' as u16,
                    b'|' as u16,
                    b'?' as u16,
                    b'*' as u16,
                    b'/' as u16,
                ]
                .contains(&unit)
        }) {
            return false;
        }
        if is_reserved_device_name(component) {
            return false;
        }
    }
    true
}

#[cfg(windows)]
fn is_reserved_device_name(component: &[u16]) -> bool {
    let base_end = component
        .iter()
        .position(|&unit| unit == b'.' as u16)
        .unwrap_or(component.len());
    let base = &component[..base_end];
    eq_ignore_ascii_case(base, b"CON")
        || eq_ignore_ascii_case(base, b"PRN")
        || eq_ignore_ascii_case(base, b"AUX")
        || eq_ignore_ascii_case(base, b"NUL")
        || eq_ignore_ascii_case(base, b"CONIN$")
        || eq_ignore_ascii_case(base, b"CONOUT$")
        || eq_ignore_ascii_case(base, b"CLOCK$")
        || (base.len() == 4
            && (eq_ignore_ascii_case(&base[..3], b"COM")
                || eq_ignore_ascii_case(&base[..3], b"LPT"))
            // Windows NT also treats COM/LPT followed by superscript
            // ¹ (U+00B9), ² (U+00B2) or ³ (U+00B3) as device names.
            && ((b'1' as u16..=b'9' as u16).contains(&base[3])
                || matches!(base[3], 0x00B9 | 0x00B2 | 0x00B3)))
}

#[cfg(windows)]
fn eq_ignore_ascii_case(units: &[u16], ascii: &[u8]) -> bool {
    units.len() == ascii.len()
        && units
            .iter()
            .zip(ascii)
            .all(|(&unit, &byte)| fold_ascii(unit) == fold_ascii(byte as u16))
}

#[cfg(windows)]
fn fold_ascii(unit: u16) -> u16 {
    if (b'a' as u16..=b'z' as u16).contains(&unit) {
        unit - (b'a' - b'A') as u16
    } else {
        unit
    }
}

#[cfg(windows)]
fn is_ascii_alpha(unit: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&unit) || (b'a' as u16..=b'z' as u16).contains(&unit)
}

#[cfg(windows)]
fn is_cmd_executable(executable: &Path) -> bool {
    executable
        .file_stem()
        .is_some_and(|name| name.eq_ignore_ascii_case("cmd"))
}

#[cfg(windows)]
fn is_normal_drive_path(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;

    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    units.len() >= 3
        && is_ascii_alpha(units[0])
        && units[1] == b':' as u16
        && units[2] == b'\\' as u16
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn pb(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn strips_verbatim_prefix_from_short_local_paths() {
        assert_eq!(
            spawn_cwd(&pb(r"\\?\C:\Users\test\project")),
            pb(r"C:\Users\test\project")
        );
        assert_eq!(spawn_cwd(&pb(r"\\?\C:\")), pb(r"C:\"));
        assert_eq!(spawn_cwd(&pb(r"\\?\d:\work")), pb(r"d:\work"));
        // Already-normal and relative inputs are untouched.
        assert_eq!(spawn_cwd(&pb(r"C:\Users\test")), pb(r"C:\Users\test"));
        assert_eq!(spawn_cwd(&pb("relative\\dir")), pb("relative\\dir"));
    }

    #[test]
    fn converts_short_unc_verbatim_paths() {
        assert_eq!(
            spawn_cwd(&pb(r"\\?\UNC\server\share\dir")),
            pb(r"\\server\share\dir")
        );
        assert_eq!(
            spawn_cwd(&pb(r"\\?\unc\server\share")),
            pb(r"\\server\share")
        );
        // UNC without a share has no normal equivalent.
        assert_eq!(spawn_cwd(&pb(r"\\?\UNC\server")), pb(r"\\?\UNC\server"));
        assert_eq!(spawn_cwd(&pb(r"\\?\UNC\")), pb(r"\\?\UNC\"));
    }

    #[test]
    fn keeps_long_paths_verbatim_at_the_max_path_boundary() {
        let at_limit_normal = format!(r"C:\{}", "a".repeat(256));
        assert_eq!(at_limit_normal.len(), 259);
        assert_eq!(
            spawn_cwd(&pb(&format!(r"\\?\{}", at_limit_normal))),
            pb(&at_limit_normal)
        );
        let over_limit = format!(r"\\?\C:\{}", "a".repeat(257));
        assert_eq!(spawn_cwd(&pb(&over_limit)), pb(&over_limit));
        let over_limit_unc = format!(r"\\?\UNC\server\share\{}", "a".repeat(260));
        assert_eq!(spawn_cwd(&pb(&over_limit_unc)), pb(&over_limit_unc));
    }

    #[test]
    fn keeps_special_components_verbatim() {
        for verbatim in [
            r"\\?\C:\tmp\CON",
            r"\\?\C:\tmp\con.txt",
            r"\\?\C:\tmp\AUX",
            r"\\?\C:\tmp\COM1",
            r"\\?\C:\tmp\LPT9.log",
            r"\\?\C:\tmp\COM¹",
            r"\\?\C:\tmp\COM²",
            r"\\?\C:\tmp\COM³",
            r"\\?\C:\tmp\LPT¹",
            r"\\?\C:\tmp\lpt²",
            r"\\?\C:\tmp\LPT³.log",
            r"\\?\C:\tmp\trail.",
            r"\\?\C:\tmp\trail ",
            r"\\?\C:\tmp\...",
            r"\\?\C:\tmp\.\dir",
            r"\\?\C:\tmp\..\dir",
            r"\\?\C:\tmp\a:b",
            r"\\?\UNC\server\CON\dir",
        ] {
            assert_eq!(
                spawn_cwd(&pb(verbatim)),
                pb(verbatim),
                "special path must never become a different directory: {verbatim}"
            );
        }
        // Look-alike ordinary names are still converted.
        assert_eq!(spawn_cwd(&pb(r"\\?\C:\tmp\CONsole")), pb(r"C:\tmp\CONsole"));
        assert_eq!(spawn_cwd(&pb(r"\\?\C:\tmp\COM10")), pb(r"C:\tmp\COM10"));
    }

    #[test]
    fn keeps_device_and_non_drive_verbatim_paths() {
        for verbatim in [r"\\.\C:\tmp", r"\\?\Volume{guid}\tmp", r"\\?\1:\tmp"] {
            assert_eq!(spawn_cwd(&pb(verbatim)), pb(verbatim));
        }
    }

    #[test]
    fn cmd_requires_a_normal_local_drive_cwd() {
        let cmd = Path::new("cmd.exe");
        let cmd_full = Path::new(r"C:\Windows\System32\cmd.exe");
        assert_eq!(
            checked_spawn_cwd(cmd, &pb(r"\\?\C:\Users\test\project"))
                .expect("short local path is usable by cmd"),
            pb(r"C:\Users\test\project")
        );
        for unsupported in [
            r"\\?\UNC\server\share\dir",
            r"\\server\share\dir",
            r"\\?\C:\tmp\CON",
            r"\\?\C:\tmp\trail.",
        ] {
            let error = checked_spawn_cwd(cmd_full, &pb(unsupported))
                .expect_err("cmd must refuse a cwd it would silently abandon");
            assert_eq!(error.code, "shell_working_directory_unsupported");
        }
        let long = format!(r"\\?\C:\{}", "a".repeat(257));
        assert!(checked_spawn_cwd(cmd, &pb(&long)).is_err());
    }

    #[test]
    fn other_shells_receive_normal_or_verbatim_same_directory() {
        let powershell = Path::new("powershell.exe");
        assert_eq!(
            checked_spawn_cwd(powershell, &pb(r"\\?\UNC\server\share\dir"))
                .expect("powershell accepts a normal UNC cwd"),
            pb(r"\\server\share\dir")
        );
        let long = format!(r"\\?\C:\{}", "a".repeat(257));
        assert_eq!(
            checked_spawn_cwd(powershell, &pb(&long))
                .expect("powershell keeps the verbatim long path"),
            pb(&long)
        );
        assert_eq!(
            checked_spawn_cwd(powershell, &pb(r"\\?\C:\tmp\CON"))
                .expect("verbatim special path is preserved, not normalized"),
            pb(r"\\?\C:\tmp\CON")
        );
    }
}
