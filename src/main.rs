mod agentlog;
mod app;
mod draw;
mod driver;
mod img;
mod log;
mod probe;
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

const USAGE: &str = "usage: turzx [-h] [-l LAYOUT] [-c CONFIG] [--list] [--preview [PNG]] [--once] [--sample-data] [-v]";

struct Args {
    layout: String,
    config: Option<String>,
    list: bool,
    preview: Option<String>,
    once: bool,
    sample: bool,
    verbose: bool,
}

fn fail(msg: &str) -> ! {
    eprintln!("{USAGE}\nturzx: error: {msg}");
    std::process::exit(2);
}

fn parse_args(args: &[String]) -> Args {
    let mut a = Args {
        layout: std::env::var("TURZX_LAYOUT").unwrap_or_else(|_| "default".into()),
        config: None,
        list: false,
        preview: None,
        once: false,
        sample: false,
        verbose: false,
    };
    let mut i = 0;
    let value = |i: &mut usize, name: &str| -> String {
        *i += 1;
        args.get(*i)
            .cloned()
            .unwrap_or_else(|| fail(&format!("argument {name}: expected one argument")))
    };
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => {
                println!(
                    "{USAGE}\n\nDrive the Turzx 5\" USB screen.\n\n  -l, --layout LAYOUT  layout name in layouts/ (default: $TURZX_LAYOUT or 'default')\n  -c, --config CONFIG  path to a layout TOML (overrides --layout)\n  --list               list available layouts\n  --preview [PNG]      render to a PNG instead of the screen (default preview.png)\n  --once               render one frame and exit\n  --sample-data        fill widgets with fixed sample data (needs --preview --once)\n  -v, --verbose        debug logging"
                );
                std::process::exit(0);
            }
            "-l" | "--layout" => a.layout = value(&mut i, "-l/--layout"),
            "-c" | "--config" => a.config = Some(value(&mut i, "-c/--config")),
            "--list" => a.list = true,
            "--once" => a.once = true,
            "--sample-data" => a.sample = true,
            "-v" | "--verbose" => a.verbose = true,
            "--preview" => {
                let next = args.get(i + 1);
                if next.is_some_and(|n| !n.starts_with('-')) {
                    i += 1;
                    a.preview = Some(args[i].clone());
                } else {
                    a.preview = Some("preview.png".into());
                }
            }
            _ if arg.starts_with("--layout=") => a.layout = arg["--layout=".len()..].into(),
            _ if arg.starts_with("--config=") => a.config = Some(arg["--config=".len()..].into()),
            _ if arg.starts_with("--preview=") => {
                a.preview = Some(arg["--preview=".len()..].into())
            }
            _ => fail(&format!("unrecognized arguments: {arg}")),
        }
        i += 1;
    }
    a
}

fn font_scale(value: Option<&toml::Value>) -> Result<Option<f64>, String> {
    let err =
        || "font_scale must be \"match\" or a finite number above 0 and at most 4".to_string();
    let scale = match value {
        None => return Ok(None),
        Some(toml::Value::String(s)) if s == "match" => return Ok(None),
        Some(toml::Value::Integer(n)) => *n as f64,
        Some(toml::Value::Float(n)) => *n,
        Some(toml::Value::String(s)) => s.trim().parse::<f64>().map_err(|_| err())?,
        Some(_) => return Err(err()),
    };
    if !scale.is_finite() || scale <= 0.0 || scale > 4.0 {
        return Err(err());
    }
    Ok(Some(scale))
}

fn margin(value: Option<&toml::Value>) -> Result<Option<i32>, String> {
    match value {
        None => Ok(None),
        Some(toml::Value::Integer(n)) if (0..=40).contains(n) => Ok(Some(*n as i32)),
        Some(_) => Err("margin must be a whole number of pixels from 0 to 40".into()),
    }
}

fn run() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("--probe-text") => {
            let [_, input, output] = argv.as_slice() else {
                fail("--probe-text requires an input and output path");
            };
            return probe::text_cases(input, output);
        }
        Some("--probe-agents") => {
            print!("{}", probe::agents());
            return Ok(());
        }
        Some("--probe-draw") => {
            let [_, input, output] = argv.as_slice() else {
                fail("--probe-draw requires an input and output path");
            };
            let cases = std::fs::read_to_string(input).map_err(|e| e.to_string())?;
            return std::fs::write(output, probe::draw_cases(&cases)).map_err(|e| e.to_string());
        }
        _ => {}
    }
    let args = parse_args(&argv);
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
        fail("--sample-data requires --preview and --once");
    }
    let path = app::layout_path(&args.layout, args.config.as_deref());
    if !path.exists() {
        return Err(format!("layout not found: {} (try --list)", path.display()));
    }
    log::info(&format!("layout {}", path.display()));
    let cfg = app::load_config(&path, args.sample)?;
    let display = cfg.display.clone();
    let get_str = |k: &str| display.get(k).and_then(|v| v.as_str()).map(String::from);
    let num = |k: &str| match display.get(k) {
        Some(toml::Value::Integer(i)) => Some(*i as f64),
        Some(toml::Value::Float(f)) => Some(*f),
        _ => None,
    };
    let lift = match display.get("muted_lift") {
        None => None,
        Some(_) => Some(num("muted_lift").ok_or("muted_lift must be a number from 0 to 1")?),
    };
    theme::load(&get_str("theme").unwrap_or_else(|| "current".into()), lift)?;
    theme::use_font(
        get_str("font").as_deref(),
        font_scale(display.get("font_scale"))?,
    )?;
    theme::set_margin(margin(display.get("margin"))?);
    install_signals();
    let mut app = app::App::new(cfg, args.preview.clone())?;
    let result = app.run(args.once, args.sample);
    app.close(args.once);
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

    #[test]
    fn font_scale_matches_python_validation() {
        assert_eq!(font_scale(None).unwrap(), None);
        assert_eq!(
            font_scale(Some(&toml::Value::String("match".into()))).unwrap(),
            None
        );
        assert_eq!(
            font_scale(Some(&toml::Value::String("0.8".into()))).unwrap(),
            Some(0.8)
        );
        for value in [
            toml::Value::Integer(0),
            toml::Value::Float(-1.0),
            toml::Value::Float(f64::NAN),
            toml::Value::Float(f64::INFINITY),
            toml::Value::Float(4.1),
            toml::Value::Boolean(true),
        ] {
            assert!(font_scale(Some(&value)).is_err());
        }
    }

    #[test]
    fn margin_rejects_out_of_range_and_wrapping_values() {
        assert_eq!(margin(None).unwrap(), None);
        assert_eq!(margin(Some(&toml::Value::Integer(40))).unwrap(), Some(40));
        for value in [-1, 41, i64::MAX] {
            assert!(margin(Some(&toml::Value::Integer(value))).is_err());
        }
    }
}
