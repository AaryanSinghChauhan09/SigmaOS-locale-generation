//! SigmaOS-locale-generation — CLI over the persistent locale store.
//!
//! Commands:
//!   locale add <id> <name> [kind] [detail]
//!   locale list
//!   event add <id> <subject> [detail] [timestamp]
//!   event list
//!   stats
//!
//! Store location: `--store PATH`, `$SIGMAOS_LOCALE_GENERATION_STORE`, else
//! `$XDG_STATE_HOME/sigmaos/locale-generation.db`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use locale_generation::{installed, Event, Locale, LocaleGeneration};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-locale-generation: {msg}");
    ExitCode::FAILURE
}

fn usage() -> ! {
    eprintln!(
        "usage: sigmaos-locale-generation [--store PATH] <command>\n\
         \n\
         commands:\n\
         \x20 locale add <id> <name> [kind] [detail]\n\
         \x20 locale list\n\
         \x20 event add <id> <subject> [detail] [timestamp]\n\
         \x20 event list\n\
         \x20 stats"
    );
    std::process::exit(2);
}

fn store_path(args: &[String]) -> Result<(PathBuf, Vec<String>), ExitCode> {
    let mut path = std::env::var("SIGMAOS_LOCALE_GENERATION_STORE")
        .map(PathBuf::from)
        .ok()
        .or_else(|| {
            std::env::var("XDG_STATE_HOME")
                .ok()
                .map(|d| PathBuf::from(d).join("sigmaos/locale-generation.db"))
        })
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/state/sigmaos/locale-generation.db"))
        })
        .unwrap_or_else(|| PathBuf::from("locale-generation.db"));
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--store" {
            match it.next() {
                Some(p) => path = PathBuf::from(p),
                None => return Err(fail("--store requires a path")),
            }
        } else {
            rest.push(a.clone());
        }
    }
    Ok((path, rest))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `gen` subcommands delegate to sigmaos_mintlocale's real
/// locale.gen/localedef implementation — no store needed.
fn gen_command(args: &[String]) -> Option<ExitCode> {
    if args.first().map(String::as_str) != Some("gen") {
        return None;
    }
    let opt = |flag: &str, default: &str| -> String {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
            .unwrap_or_else(|| default.to_string())
    };
    let sub = args.get(1).map(String::as_str).unwrap_or("");
    if !matches!(sub, "list" | "generate" | "missing" | "installed") {
        eprintln!("usage: gen <list|generate|missing|installed> ...");
        return Some(ExitCode::from(2));
    }
    let result = gen_run(args, sub, &opt);
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    })
}

fn gen_run(args: &[String], sub: &str, opt: &dyn Fn(&str, &str) -> String) -> Result<(), String> {
    match sub {
        "list" => {
            let file = args
                .get(2)
                .ok_or_else(|| "usage: gen list <locale.gen>".to_string())?;
            let entries = sigmaos_mintlocale::locale_gen::load(std::path::Path::new(file))
                .map_err(|e| e.to_string())?;
            for e in entries.iter().filter(|e| e.enabled) {
                println!("{}\t{}", e.output_name(), e.codeset);
            }
        }
        "generate" => {
            let file = args
                .get(2)
                .ok_or_else(|| "usage: gen generate <locale.gen> [--target DIR]".to_string())?;
            let target = opt("--target", "/usr/lib/locale");
            let entries = sigmaos_mintlocale::locale_gen::load(std::path::Path::new(file))
                .map_err(|e| e.to_string())?;
            let produced =
                sigmaos_mintlocale::locale_gen::generate(&entries, std::path::Path::new(&target))
                    .map_err(|e| e.to_string())?;
            println!("generated {} locale(s) into {target}", produced.len());
            for p in produced {
                println!("  {p}");
            }
        }
        "missing" => {
            let file = args
                .get(2)
                .ok_or_else(|| "usage: gen missing <locale.gen> [--target DIR]".to_string())?;
            let target = opt("--target", "/usr/lib/locale");
            let entries = sigmaos_mintlocale::locale_gen::load(std::path::Path::new(file))
                .map_err(|e| e.to_string())?;
            for m in
                sigmaos_mintlocale::locale_gen::missing(&entries, std::path::Path::new(&target))
            {
                println!("{m}");
            }
        }
        "installed" => {
            let target = opt("--target", "/usr/lib/locale");
            use std::io::Write;
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            for l in
                installed::installed(std::path::Path::new(&target)).map_err(|e| e.to_string())?
            {
                let _ = writeln!(
                    out,
                    "{}{}",
                    l.name,
                    if l.is_archive { "\t(archive)" } else { "" }
                );
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = gen_command(&args) {
        return code;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
    }
    let (path, rest) = match store_path(&args) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let mut store = match LocaleGeneration::load_from(&path) {
        Ok(s) => s,
        Err(e) => return fail(format!("cannot load {}: {e}", path.display())),
    };
    let (cmd, rest) = match rest.split_first() {
        Some((c, sub)) => (c.as_str(), sub),
        None => usage(),
    };

    let mut dirty = false;
    match cmd {
        "locale" => match rest.first().map(String::as_str) {
            Some("add") => {
                let (id, name) = match (rest.get(1), rest.get(2)) {
                    (Some(i), Some(n)) => (i.clone(), n.clone()),
                    _ => usage(),
                };
                let kind = rest.get(3).cloned().unwrap_or_else(|| "default".into());
                let detail = rest.get(4).cloned().unwrap_or_default();
                match store.add_locale(Locale {
                    id,
                    name,
                    kind,
                    detail,
                }) {
                    Ok(()) => dirty = true,
                    Err(e) => return fail(e),
                }
            }
            Some("list") => {
                for it in store.locales() {
                    println!("{}\t{}\t{}\t{}", it.id, it.name, it.kind, it.detail);
                }
            }
            _ => usage(),
        },
        "event" => match rest.first().map(String::as_str) {
            Some("add") => {
                let (id, subject) = match (rest.get(1), rest.get(2)) {
                    (Some(i), Some(s)) => (i.clone(), s.clone()),
                    _ => usage(),
                };
                let detail = rest.get(3).cloned().unwrap_or_default();
                let timestamp = match rest.get(4) {
                    Some(t) => match t.parse::<u64>() {
                        Ok(v) => v,
                        Err(_) => return fail(format!("invalid timestamp: {t}")),
                    },
                    None => now(),
                };
                match store.add_event(Event {
                    id,
                    subject,
                    detail,
                    timestamp,
                }) {
                    Ok(()) => dirty = true,
                    Err(e) => return fail(e),
                }
            }
            Some("list") => {
                for e in store.events() {
                    println!("{}\t{}\t{}\t{}", e.id, e.subject, e.timestamp, e.detail);
                }
            }
            _ => usage(),
        },
        "stats" => {
            println!("locales: {}", store.locale_count());
            println!("events: {}", store.event_count());
        }
        _ => usage(),
    }

    if dirty {
        if let Err(e) = store.save_to(&path) {
            return fail(format!("cannot save {}: {e}", path.display()));
        }
    }
    ExitCode::SUCCESS
}
