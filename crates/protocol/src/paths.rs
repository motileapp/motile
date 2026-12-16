//! A server's paths as text, alike on every machine that reads them: `/home/me/x` from a Linux
//! server and `C:\Users\me\x` from a Windows one. Clients never split a server's path themselves.

/// What a Windows server's folder browser lists the drives at, above each drive's root. A server
/// answers `ListDir` of it with the drives' roots as folders, `C:\\` and `D:\\`, each opened by its
/// name rather than joined onto it.
pub const DRIVES: &str = "/";

/// `C:\x` or `C:/x`.
pub fn is_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/')
}

/// A path on another machine or a device: `\\host\share`, `//host/x`, `\\?\UNC\…`, `\\.\…`,
/// `file://host/…`. A server never opens one: on Windows that signs in to the host.
pub fn is_remote(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("file://") {
        return !rest.starts_with('/') && !rest.to_ascii_lowercase().starts_with("localhost/");
    }
    let unified = path.replace('\\', "/");
    if let Some(rest) = unified.strip_prefix("//?/") {
        return rest.to_ascii_uppercase().starts_with("UNC/") || !is_drive_path(rest);
    }
    unified.starts_with("//")
}

/// An absolute path on its server: `/x`, `~`, `~/x`, `~\x`, `C:\x`, `C:/x`.
pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
        || path == "~"
        || path.starts_with("~/")
        || path.starts_with("~\\")
        || is_drive_path(path)
        || (path.starts_with("\\\\") && !is_remote(path))
}

/// Whether a path is written the Windows way.
pub fn is_windows(path: &str) -> bool {
    is_drive_path(path) || path.starts_with("\\\\") || path.starts_with("~\\")
}

fn separators(path: &str) -> &'static [char] {
    if is_windows(path) { &['\\', '/'] } else { &['/'] }
}

/// The path's parts, without the empty ones between separators.
pub fn components(path: &str) -> Vec<&str> {
    path.split(separators(path)).filter(|part| !part.is_empty()).collect()
}

/// The last part: `x` of `C:\a\x` and of `/a/x/`.
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches(separators(path)).rsplit(separators(path)).next().unwrap_or(path)
}

/// The folder a path is in: `C:\a` of `C:\a\x`, `C:\` of `C:\a`, `/` of `/a`. `None` at a root.
pub fn parent(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches(separators(path));
    let index = trimmed.rfind(separators(path))?;
    let parent = &trimmed[..index];
    if parent.is_empty() {
        return Some(&path[..1]);
    }
    if parent.len() == 2 && is_drive_path(&path[..3.min(path.len())]) {
        return Some(&path[..3]);
    }
    Some(parent)
}

/// `name` in the folder `folder`, with the folder's own separator.
pub fn join(folder: &str, name: &str) -> String {
    let separator = if is_windows(folder) { '\\' } else { '/' };
    let name = if separator == '\\' { name.replace('/', "\\") } else { name.to_string() };
    let folder = folder.trim_end_matches(separators(folder));
    let name = name.trim_start_matches(['/', '\\']);
    if folder.is_empty() {
        return format!("{separator}{name}");
    }
    format!("{folder}{separator}{name}")
}

/// The path written alike for comparing: `/` separators, no trailing one, and on Windows no `\\?\`
/// and in lower case, as Windows compares names.
pub fn normalized(path: &str) -> String {
    let windows = is_windows(path);
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let mut unified = if windows { path.replace('\\', "/").to_lowercase() } else { path.to_string() };
    while unified.len() > 1 && unified.ends_with('/') && !(windows && unified.len() == 3) {
        unified.pop();
    }
    unified
}

/// Whether `path` is `folder` or inside it, for what is shown and searched. Access is checked by
/// the server on the files themselves.
pub fn is_within(path: &str, folder: &str) -> bool {
    let (path, folder) = (normalized(path), normalized(folder));
    if path == folder {
        return true;
    }
    let folder = folder.trim_end_matches('/');
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// `path` relative to `folder`, `/`-joined, when it is inside it.
pub fn relative(path: &str, folder: &str) -> Option<String> {
    if !is_within(path, folder) {
        return None;
    }
    let skip = components(folder).len();
    let rest: Vec<&str> = components(path).into_iter().skip(skip).collect();
    Some(rest.join("/"))
}

/// A Git Bash path as Windows writes it: `C:\Users\me` for `/c/Users/me`. Other paths stay.
pub fn from_git_bash(path: &str) -> String {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic();
    if !drive || (bytes.len() > 2 && bytes[2] != b'/') {
        return path.to_string();
    }
    let letter = (bytes[1] as char).to_ascii_uppercase();
    let rest = path.get(3..).unwrap_or_default().replace('/', "\\");
    format!("{letter}:\\{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_remote_paths() {
        for remote in [r"\\evil\share\x.png", "//evil/x", r"\\?\UNC\evil\x", r"\\.\pipe\x", "file://evil/x"] {
            assert!(is_remote(remote), "{remote}");
        }
        for local in [r"C:\x", "/home/me", r"\\?\C:\x", "file:///C:/x", "~/x", "Z:/projects"] {
            assert!(!is_remote(local), "{local}");
        }
    }

    #[test]
    fn splits_paths_of_both_kinds() {
        assert_eq!(file_name(r"C:\Users\me\proj\"), "proj");
        assert_eq!(file_name("/home/me/proj"), "proj");
        assert_eq!(file_name(r"/home/me/a\b"), r"a\b");
        assert_eq!(parent(r"C:\Users\me"), Some(r"C:\Users"));
        assert_eq!(parent(r"C:\Users"), Some(r"C:\"));
        assert_eq!(parent(r"C:\"), None);
        assert_eq!(parent("/home"), Some("/"));
        assert_eq!(parent("/"), None);
        assert_eq!(join(r"C:\Users\me", "a/b.txt"), r"C:\Users\me\a\b.txt");
        assert_eq!(join("/home/me/", "a/b.txt"), "/home/me/a/b.txt");
    }

    #[test]
    fn compares_windows_paths_without_case() {
        assert!(is_within(r"c:\users\ME\proj\src\main.rs", r"C:\Users\me\proj"));
        assert!(is_within(r"\\?\C:\Users\me\proj", r"C:\Users\me\proj\"));
        assert!(!is_within(r"C:\Users\me\project", r"C:\Users\me\proj"));
        assert!(!is_within("/home/Me/x", "/home/me"));
        assert_eq!(relative(r"C:\a\b\c.rs", r"C:\a").as_deref(), Some("b/c.rs"));
    }

    #[test]
    fn reads_git_bash_paths() {
        assert_eq!(from_git_bash("/c/Users/me/x"), r"C:\Users\me\x");
        assert_eq!(from_git_bash("/c"), r"C:\");
        assert_eq!(from_git_bash("/home/me"), "/home/me");
        assert!(is_absolute(r"C:\x") && is_absolute("~\\x") && !is_absolute("x/y"));
    }
}
