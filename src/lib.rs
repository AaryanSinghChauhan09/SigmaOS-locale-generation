#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-locale-generation: real locale.gen management.
//!
//! Parses and edits `/etc/locale.gen` (`SIGMAOS_LOCALE_GEN_FILE`
//! override): commented `# locale CHARSET` lines are disabled,
//! uncommented are enabled. `enable`/`disable` rewrite the file;
//! `generate` runs the real `locale-gen` binary
//! (`SIGMAOS_LOCALE_GEN_BIN`); `available` lists `locale -a`;
//! `supported` reads `/usr/share/i18n/SUPPORTED`. Default locale is
//! read/written via `/etc/default/locale` (`LANG=`).

use std::fmt;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug)]
pub enum LocaleError {
    Io(std::io::Error),
    BackendNotFound(&'static str),
    BackendFailed { tool: &'static str, stderr: String },
    InvalidLocale(String),
    Parse(String),
}

impl fmt::Display for LocaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::BackendNotFound(t) => write!(f, "{t} not found"),
            Self::BackendFailed { tool, stderr } => {
                write!(f, "{tool} failed: {}", stderr.trim())
            }
            Self::InvalidLocale(l) => write!(f, "invalid locale name {l:?}"),
            Self::Parse(m) => write!(f, "parse error: {m}"),
        }
    }
}

impl std::error::Error for LocaleError {}

impl From<std::io::Error> for LocaleError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// One locale.gen line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocaleEntry {
    /// Locale name as written (`en_US.UTF-8`, `aa_DJ`).
    pub name: String,
    /// Character set (`UTF-8`, `ISO-8859-1`, ...). Empty if line had none.
    pub charset: String,
    /// Whether the line is uncommented (will be generated).
    pub enabled: bool,
    /// 1-based line number in the file.
    pub line: usize,
}

/// Validate a locale name loosely: `C`, `POSIX`, `xx`, `xx_YY`,
/// `xx_YY.CHARSET`, `xx@modifier` forms.
pub fn validate_locale(name: &str) -> Result<(), LocaleError> {
    let n = name.trim();
    if n.is_empty() || n.len() > 64 {
        return Err(LocaleError::InvalidLocale(name.to_string()));
    }
    if n == "C" || n == "POSIX" {
        return Ok(());
    }
    // lang[_territory][.codeset][@modifier]
    let core = n.split(['@', '.']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('_').collect();
    let lang_ok = parts[0].len() == 2 && parts[0].chars().all(|c| c.is_ascii_lowercase());
    let terr_ok = parts.len() <= 2
        && parts
            .get(1)
            .map(|t| t.len() == 2 && t.chars().all(|c| c.is_ascii_uppercase()))
            .unwrap_or(true);
    if lang_ok && terr_ok {
        Ok(())
    } else {
        Err(LocaleError::InvalidLocale(name.to_string()))
    }
}

/// locale.gen backend.
pub struct LocaleGen {
    file: PathBuf,
    supported: PathBuf,
    default_locale: PathBuf,
    gen_bin: PathBuf,
    locale_bin: PathBuf,
}

impl LocaleGen {
    pub fn new() -> Self {
        Self {
            file: std::env::var_os("SIGMAOS_LOCALE_GEN_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/etc/locale.gen")),
            supported: std::env::var_os("SIGMAOS_SUPPORTED_LOCALES")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/usr/share/i18n/SUPPORTED")),
            default_locale: std::env::var_os("SIGMAOS_DEFAULT_LOCALE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/etc/default/locale")),
            gen_bin: std::env::var_os("SIGMAOS_LOCALE_GEN_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("locale-gen")),
            locale_bin: std::env::var_os("SIGMAOS_LOCALE_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("locale")),
        }
    }

    /// Parse locale.gen into entries (skips pure comments/blank).
    pub fn entries(&self) -> Result<Vec<LocaleEntry>, LocaleError> {
        let text = match std::fs::read_to_string(&self.file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') && !is_commented_locale(line) {
                // distinguish "# comment" prose from "# locale charset"
                if line.starts_with('#') && !is_commented_locale(line) {
                    continue;
                }
            }
            if line.is_empty() {
                continue;
            }
            let (enabled, body) = if let Some(rest) = line.strip_prefix('#') {
                (false, rest.trim())
            } else {
                (true, line)
            };
            // Only locale-shaped lines: first token looks like a locale.
            let mut it = body.split_whitespace();
            let Some(name) = it.next() else { continue };
            if !looks_like_locale(name) {
                continue;
            }
            let charset = it.next().unwrap_or("").to_string();
            out.push(LocaleEntry {
                name: name.to_string(),
                charset,
                enabled,
                line: i + 1,
            });
        }
        Ok(out)
    }

    /// Enabled locale names.
    pub fn enabled(&self) -> Result<Vec<String>, LocaleError> {
        Ok(self
            .entries()?
            .into_iter()
            .filter(|e| e.enabled)
            .map(|e| e.name)
            .collect())
    }

    /// `locale -a` output — compiled locales on the system.
    pub fn available(&self) -> Result<Vec<String>, LocaleError> {
        let out = Command::new(&self.locale_bin)
            .arg("-a")
            .output()
            .map_err(|_| LocaleError::BackendNotFound("locale"))?;
        if !out.status.success() {
            return Err(LocaleError::BackendFailed {
                tool: "locale",
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// Parse `/usr/share/i18n/SUPPORTED` — locale + charsets.
    pub fn supported(&self) -> Result<Vec<(String, Vec<String>)>, LocaleError> {
        let text = match std::fs::read_to_string(&self.supported) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let mut it = t.split_whitespace();
            let Some(name) = it.next() else { continue };
            let charsets: Vec<String> = it.map(str::to_string).collect();
            out.push((name.to_string(), charsets));
        }
        Ok(out)
    }

    /// Enable `name` with `charset` (default UTF-8): uncomment an
    /// existing disabled line, or append a new one.
    pub fn enable(&self, name: &str, charset: Option<&str>) -> Result<(), LocaleError> {
        validate_locale(name)?;
        let charset = charset.unwrap_or("UTF-8");
        let mut lines: Vec<String> = std::fs::read_to_string(&self.file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        // Find commented entry for this locale.
        for l in lines.iter_mut() {
            let t = l.trim();
            if let Some(rest) = t.strip_prefix('#') {
                let body = rest.trim();
                if body.split_whitespace().next() == Some(name) {
                    *l = format!("{name} {charset}");
                    return self.write(&lines);
                }
            }
        }
        lines.push(format!("{name} {charset}"));
        self.write(&lines)
    }

    /// Disable `name`: comment out its enabled line(s).
    pub fn disable(&self, name: &str) -> Result<bool, LocaleError> {
        validate_locale(name)?;
        let mut lines: Vec<String> = std::fs::read_to_string(&self.file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let mut changed = false;
        for l in lines.iter_mut() {
            let t = l.trim();
            if !t.starts_with('#') && t.split_whitespace().next() == Some(name) {
                *l = format!("# {}", t);
                changed = true;
            }
        }
        if changed {
            self.write(&lines)?;
        }
        Ok(changed)
    }

    /// Default locale from /etc/default/locale (`LANG=` line).
    pub fn default_locale(&self) -> Result<Option<String>, LocaleError> {
        let text = match std::fs::read_to_string(&self.default_locale) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix("LANG=") {
                let v = v.trim().trim_matches('"').trim_matches('\'');
                if !v.is_empty() {
                    return Ok(Some(v.to_string()));
                }
            }
        }
        Ok(None)
    }

    /// Set default locale (`LANG=`) in /etc/default/locale,
    /// preserving other assignments.
    pub fn set_default_locale(&self, name: &str) -> Result<(), LocaleError> {
        validate_locale(name)?;
        let mut lines: Vec<String> = std::fs::read_to_string(&self.default_locale)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let mut found = false;
        for l in lines.iter_mut() {
            if l.trim_start().starts_with("LANG=") {
                *l = format!("LANG={name}");
                found = true;
            }
        }
        if !found {
            lines.push(format!("LANG={name}"));
        }
        if let Some(parent) = self.default_locale.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.default_locale, lines.join("\n") + "\n")?;
        Ok(())
    }

    /// Run `locale-gen` (optionally for specific locales).
    pub fn generate(&self, locales: &[String]) -> Result<String, LocaleError> {
        let mut args: Vec<&str> = Vec::new();
        let refs: Vec<&str> = locales.iter().map(String::as_str).collect();
        args.extend(refs);
        let out = Command::new(&self.gen_bin)
            .args(&args)
            .output()
            .map_err(|_| LocaleError::BackendNotFound("locale-gen"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            return Err(LocaleError::BackendFailed {
                tool: "locale-gen",
                stderr: if stderr.is_empty() { stdout } else { stderr },
            });
        }
        Ok(if stdout.is_empty() { stderr } else { stdout })
    }

    fn write(&self, lines: &[String]) -> Result<(), LocaleError> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.file, lines.join("\n") + "\n")?;
        Ok(())
    }
}

impl Default for LocaleGen {
    fn default() -> Self {
        Self::new()
    }
}

/// Heuristic: does this token look like a locale name (not prose)?
fn looks_like_locale(tok: &str) -> bool {
    let core = tok.split(['@', '.']).next().unwrap_or("");
    if core == "C" || core == "POSIX" {
        return true;
    }
    let parts: Vec<&str> = core.split('_').collect();
    parts[0].len() == 2
        && parts[0].chars().all(|c| c.is_ascii_lowercase())
        && parts
            .get(1)
            .map(|t| t.len() == 2 && t.chars().all(|c| c.is_ascii_uppercase()))
            .unwrap_or(true)
}

/// Is this comment line actually a commented-out locale entry?
fn is_commented_locale(line: &str) -> bool {
    line.strip_prefix('#')
        .map(|r| looks_like_locale(r.split_whitespace().next().unwrap_or("")))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# comment line
# en_US.UTF-8 UTF-8
fr_FR.UTF-8 UTF-8
# de_DE ISO-8859-1
C.UTF-8 UTF-8
";

    #[test]
    fn test_entries_parse() {
        let dir = std::env::temp_dir().join(format!("sigmaos-loc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("locale.gen");
        std::fs::write(&f, SAMPLE).unwrap();
        let lg = LocaleGen {
            file: f.clone(),
            supported: PathBuf::from("/nonexistent"),
            default_locale: dir.join("locale"),
            gen_bin: PathBuf::from("/bin/true"),
            locale_bin: PathBuf::from("/bin/true"),
        };
        let es = lg.entries().unwrap();
        assert_eq!(es.len(), 4);
        assert!(es.iter().any(|e| e.name == "en_US.UTF-8" && !e.enabled));
        assert!(es.iter().any(|e| e.name == "fr_FR.UTF-8" && e.enabled));
        assert!(es.iter().any(|e| e.name == "C.UTF-8" && e.enabled));
        assert_eq!(lg.enabled().unwrap(), ["fr_FR.UTF-8", "C.UTF-8"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_enable_disable() {
        let dir = std::env::temp_dir().join(format!("sigmaos-loc2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("locale.gen");
        std::fs::write(&f, SAMPLE).unwrap();
        let lg = LocaleGen {
            file: f.clone(),
            supported: PathBuf::from("/nonexistent"),
            default_locale: dir.join("locale"),
            gen_bin: PathBuf::from("/bin/true"),
            locale_bin: PathBuf::from("/bin/true"),
        };
        lg.enable("en_US.UTF-8", None).unwrap();
        assert!(lg.enabled().unwrap().contains(&"en_US.UTF-8".to_string()));
        assert!(lg.disable("en_US.UTF-8").unwrap());
        assert!(!lg.enabled().unwrap().contains(&"en_US.UTF-8".to_string()));
        // enable a new locale appends
        lg.enable("ja_JP.UTF-8", None).unwrap();
        assert!(lg.enabled().unwrap().contains(&"ja_JP.UTF-8".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_validate() {
        assert!(validate_locale("en_US.UTF-8").is_ok());
        assert!(validate_locale("C").is_ok());
        assert!(validate_locale("fr_FR@euro").is_ok());
        assert!(validate_locale("EN_us").is_err());
        assert!(validate_locale("toolongname_xx").is_err());
    }

    #[test]
    fn test_default_locale_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sigmaos-loc3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("locale");
        std::fs::write(&f, "LANG=C.UTF-8\nLC_ALL=\n").unwrap();
        let lg = LocaleGen {
            file: dir.join("locale.gen"),
            supported: PathBuf::from("/nonexistent"),
            default_locale: f.clone(),
            gen_bin: PathBuf::from("/bin/true"),
            locale_bin: PathBuf::from("/bin/true"),
        };
        assert_eq!(lg.default_locale().unwrap().as_deref(), Some("C.UTF-8"));
        lg.set_default_locale("en_US.UTF-8").unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("LANG=en_US.UTF-8"));
        assert!(text.contains("LC_ALL="));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
pub mod installed;
