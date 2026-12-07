mod agentlog;
mod app;
mod companion;
mod draw;
mod driver;
mod img;
mod log;
mod sample;
mod session;
mod sun;
mod sys;
mod text;
mod theme;
mod util;
mod widget;
mod widgets;

use std::sync::atomic::Ordering;

const USAGE: &str = "usage: turzx [-h] [-l LAYOUT] [-c CONFIG] [--list] [--preview [PNG]] [--once] [--duration SECS] [--sample-data] [-v]";

#[derive(Debug, PartialEq)]
struct Args {
    layout: String,
    config: Option<String>,
    list: bool,
    preview: Option<String>,
    once: bool,
    duration: Option<f64>,
    sample: bool,
    verbose: bool,
}

#[derive(Debug, PartialEq)]
enum ParseOutcome {
    Help,
    Run(Args),
}

fn fail(msg: &str) -> ! {
    eprintln!("{USAGE}\nturzx: error: {msg}");
    std::process::exit(2);
}

fn parse_args(args: &[String], default_layout: &str) -> Result<ParseOutcome, String> {
    let mut a = Args {
        layout: default_layout.to_string(),
        config: None,
        list: false,
        preview: None,
        once: false,
        duration: None,
        sample: false,
        verbose: false,
    };
    let mut i = 0;
    let value = |i: &mut usize, name: &str| -> Result<String, String> {
        *i += 1;
        let v = args
            .get(*i)
            .cloned()
            .ok_or_else(|| format!("argument {name}: expected one argument"))?;
        if v.is_empty() {
            return Err(format!("argument {name}: expected non-empty argument"));
        }
        Ok(v)
    };
    let parse_duration = |s: &str| -> Result<f64, String> {
        let v: f64 = s
            .trim()
            .parse()
            .map_err(|_| format!("--duration must be a positive number: {s}"))?;
        if !v.is_finite() || v <= 0.0 {
            return Err("--duration must be a positive finite number".into());
        }
        Ok(v)
    };
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(ParseOutcome::Help),
            "-l" | "--layout" => a.layout = value(&mut i, "-l/--layout")?,
            "-c" | "--config" => a.config = Some(value(&mut i, "-c/--config")?),
            "--list" => a.list = true,
            "--once" => a.once = true,
            "--duration" => a.duration = Some(parse_duration(&value(&mut i, "--duration")?)?),
            "--sample-data" => a.sample = true,
            "-v" | "--verbose" => a.verbose = true,
            "--preview" => {
                let next = args.get(i + 1);
                if next.is_some_and(|n| !n.starts_with('-')) {
                    i += 1;
                    if args[i].is_empty() {
                        return Err("argument --preview: expected non-empty path".into());
                    }
                    a.preview = Some(args[i].clone());
                } else {
                    a.preview = Some("preview.png".into());
                }
            }
            _ if arg.starts_with("--layout=") => {
                let v = &arg["--layout=".len()..];
                if v.is_empty() {
                    return Err("argument --layout: expected non-empty argument".into());
                }
                a.layout = v.into();
            }
            _ if arg.starts_with("--config=") => {
                let v = &arg["--config=".len()..];
                if v.is_empty() {
                    return Err("argument --config: expected non-empty argument".into());
                }
                a.config = Some(v.into());
            }
            _ if arg.starts_with("--duration=") => {
                a.duration = Some(parse_duration(&arg["--duration=".len()..])?);
            }
            _ if arg.starts_with("--preview=") => {
                let v = &arg["--preview=".len()..];
                if v.is_empty() {
                    return Err("argument --preview: expected non-empty path".into());
                }
                a.preview = Some(v.into());
            }
            _ => return Err(format!("unrecognized arguments: {arg}")),
        }
        i += 1;
    }
    if a.sample && !(a.preview.is_some() && a.once) {
        return Err("--sample-data requires --preview and --once".into());
    }
    if a.once && a.duration.is_some() {
        return Err("--once and --duration cannot be combined".into());
    }
    Ok(ParseOutcome::Run(a))
}

fn run() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let default_layout = std::env::var("TURZX_LAYOUT").unwrap_or_else(|_| "default".into());
    let args = match parse_args(&argv, &default_layout) {
        Ok(ParseOutcome::Help) => {
            println!(
                "{USAGE}\n\nDrive the Turzx 5\" USB screen.\n\n  -l, --layout LAYOUT  layout name in layouts/ (default: $TURZX_LAYOUT or 'default')\n  -c, --config CONFIG  path to a layout TOML (overrides --layout)\n  --list               list available layouts\n  --preview [PNG]      render to a PNG instead of the screen (default preview.png)\n  --once               render one frame and exit\n  --duration SECS      run for SECS seconds and exit (useful with --preview)\n  --sample-data        fill widgets with fixed sample data (needs --preview --once)\n  -v, --verbose        debug logging"
            );
            return Ok(());
        }
        Ok(ParseOutcome::Run(a)) => a,
        Err(msg) => fail(&msg),
    };
    log::set_verbose(args.verbose);
    if args.list {
        let mut names: Vec<String> = std::fs::read_dir(app::LAYOUTS)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter_map(|e| {
                e.file_name()
                    .to_str()
                    .and_then(|n| n.strip_suffix(".toml"))
                    .map(String::from)
            })
            .collect();
        names.sort();
        let mut kinds = widgets::KINDS.to_vec();
        kinds.sort();
        println!("layouts: {}", names.join(", "));
        println!("widgets: {}", kinds.join(", "));
        return Ok(());
    }
    if args.sample && !(args.preview.is_some() && args.once) {
        return Err("--sample-data requires --preview and --once".into());
    }
    let path = app::layout_path(&args.layout, args.config.as_deref());
    if !path.exists() {
        return Err(format!("layout not found: {} (try --list)", path.display()));
    }
    log::info(&format!("layout {}", path.display()));
    let cfg = app::load_config(&path, args.sample)?;
    app::apply_display_theme(&cfg.display)?;
    install_signals();
    let mut app = app::App::new(cfg, Some(path), args.preview.clone())?;
    if !args.once
        && let Some(config) = companion::config_path(args.preview.is_some())
        && let Err(e) = app.enable_companion(&config)
    {
        log::warning(&format!("phone feed unavailable: {e}"));
    }
    let result = app.run(args.once, args.sample, args.duration);
    app.close(args.once || args.duration.is_some());
    result
}

extern "C" fn on_signal(_: libc::c_int) {
    app::RUNNING.store(false, Ordering::SeqCst);
}

fn install_signals() {
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
    }
}

fn main() {
    if let Err(e) = run() {
        log::error(&e);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn parse_args_handles_short_long_equals_and_optional_preview_path() {
        assert_eq!(parse_args(&s(&["-h"]), "default"), Ok(ParseOutcome::Help));

        let Ok(ParseOutcome::Run(a)) =
            parse_args(&s(&["-l", "compact5", "--preview", "--once", "--sample-data"]), "default")
        else {
            panic!("expected Run");
        };
        assert_eq!(a.layout, "compact5");
        assert_eq!(a.preview.as_deref(), Some("preview.png"));
        assert!(a.once && a.sample);

        let Ok(ParseOutcome::Run(b)) = parse_args(
            &s(&["--layout=dense-vertical", "--preview=out.png", "--duration", "2.5"]),
            "default",
        ) else {
            panic!("expected Run");
        };
        assert_eq!(b.layout, "dense-vertical");
        assert_eq!(b.preview.as_deref(), Some("out.png"));
        assert_eq!(b.duration, Some(2.5));
    }

    #[test]
    fn parse_args_rejects_bad_duration_missing_values_and_invalid_flag_combinations() {
        for bad in [
            &["--duration", "0"][..],
            &["--duration=-1"][..],
            &["--duration=NaN"][..],
            &["--duration=inf"][..],
            &["-l"][..],
            &["--layout="][..],
            &["--preview="][..],
            &["--sample-data"][..],
            &["--once", "--duration", "5"][..],
            &["--unknown"][..],
        ] {
            assert!(parse_args(&s(bad), "default").is_err(), "expected error for {bad:?}");
        }
    }
}
