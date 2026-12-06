//! Installed-locale discovery: scans a locale target directory
//! (`/usr/lib/locale` by default) for compiled locale directories and
//! the `locale-archive` file.

use std::fs;
use std::io;
use std::path::Path;

/// One installed locale entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledLocale {
    /// Directory name, e.g. `en_US.utf8`, or `locale-archive`.
    pub name: String,
    /// `true` for the compiled archive, `false` for a directory.
    pub is_archive: bool,
}

/// Scan `target` for installed locales. Missing dir → empty list.
pub fn installed(target: &Path) -> io::Result<Vec<InstalledLocale>> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(target) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            out.push(InstalledLocale {
                name,
                is_archive: false,
            });
        } else if ft.is_file() && name == "locale-archive" {
            out.push(InstalledLocale {
                name,
                is_archive: true,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Names of installed locale directories (archive excluded).
pub fn installed_names(target: &Path) -> io::Result<Vec<String>> {
    Ok(installed(target)?
        .into_iter()
        .filter(|l| !l.is_archive)
        .map(|l| l.name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_dirs_and_archive_aaa() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("en_US.utf8")).unwrap();
        fs::create_dir_all(tmp.path().join("C.utf8")).unwrap();
        fs::write(tmp.path().join("locale-archive"), b"x").unwrap();
        fs::write(tmp.path().join("README"), b"x").unwrap();
        let list = installed(tmp.path()).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list
            .iter()
            .any(|l| l.name == "locale-archive" && l.is_archive));
        assert!(list.iter().any(|l| l.name == "en_US.utf8" && !l.is_archive));
        assert!(!list.iter().any(|l| l.name == "README"));
    }

    #[test]
    fn missing_dir_is_empty_aaa() {
        let list = installed(Path::new("/nonexistent/locale")).unwrap();
        assert!(list.is_empty());
    }
}
