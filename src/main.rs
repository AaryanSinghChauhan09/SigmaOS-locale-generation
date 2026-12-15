#![forbid(unsafe_code)]
//! SigmaOS-locale-generation — locale.gen CLI.
//!
//! Commands:
//!   locale-gen list                 Show locale.gen entries (enabled marked)
//!   locale-gen available            `locale -a` compiled locales
//!   locale-gen supported [FILTER]   /usr/share/i18n/SUPPORTED entries
//!   locale-gen enable NAME [CHARSET]   Uncomment/add in locale.gen
//!   locale-gen disable NAME         Comment out in locale.gen
//!   locale-gen default [NAME]       Show/set default LANG
//!   locale-gen generate [LOCALE...] Run locale-gen
//!
//! Files: /etc/locale.gen, /etc/default/locale (env overrides:
//! SIGMAOS_LOCALE_GEN_FILE, SIGMAOS_DEFAULT_LOCALE,
//! SIGMAOS_LOCALE_GEN_BIN, SIGMAOS_LOCALE_BIN).

use std::process::ExitCode;

use locale_generation::LocaleGen;

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-locale-generation: {msg}");
    ExitCode::FAILURE
}

const USAGE: &str = "usage: sigmaos-locale-generation <command>\n\
         \n\
         commands:\n\
         \x20 list\n\
         \x20 available\n\
         \x20 supported [FILTER]\n\
         \x20 enable NAME [CHARSET]\n\
         \x20 disable NAME\n\
         \x20 default [NAME]\n\
         \x20 generate [LOCALE...]";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        help();
    }
    let lg = LocaleGen::new();
    match args[0].as_str() {
        "list" => match lg.entries() {
            Ok(es) => {
                for e in es {
                    println!(
                        "{} {:<14} {}",
                        if e.enabled { "on " } else { "off" },
                        e.name,
                        e.charset
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        "available" => match lg.available() {
            Ok(names) => {
                for n in names {
                    println!("{n}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        "supported" => {
            let filter = args.get(1).map(String::as_str).unwrap_or("");
            match lg.supported() {
                Ok(rows) => {
                    for (name, charsets) in rows {
                        if !filter.is_empty() && !name.contains(filter) {
                            continue;
                        }
                        println!("{name} {}", charsets.join(" "));
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "enable" => {
            let Some(name) = args.get(1) else { usage() };
            let charset = args.get(2).map(String::as_str);
            match lg.enable(name, charset) {
                Ok(()) => {
                    println!("enabled {name}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "disable" => {
            let Some(name) = args.get(1) else { usage() };
            match lg.disable(name) {
                Ok(true) => {
                    println!("disabled {name}");
                    ExitCode::SUCCESS
                }
                Ok(false) => fail(format_args!("{name} not enabled in locale.gen")),
                Err(e) => fail(e),
            }
        }
        "default" => match args.get(1) {
            Some(name) => match lg.set_default_locale(name) {
                Ok(()) => {
                    println!("default locale set to {name}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            },
            None => match lg.default_locale() {
                Ok(Some(l)) => {
                    println!("{l}");
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    println!("(unset)");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            },
        },
        "generate" => match lg.generate(&args[1..]) {
            Ok(out) => {
                print!("{out}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        _ => usage(),
    }
}
