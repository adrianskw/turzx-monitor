//! Parity probes used by tools/probe_*.py to check the Pillow ports against Pillow.

use crate::draw;
use crate::img::{Filter, Image};

fn hex(im: &Image) -> String {
    im.data.iter().map(|b| format!("{b:02x}")).collect()
}

/// One op per line: `<op> <numbers...>`; each renders on a fresh 120x90 L image of 0.
pub fn draw_cases(cases: &str) -> String {
    let mut out = String::new();
    for line in cases.lines() {
        let mut parts = line.split_whitespace();
        let op = parts.next().unwrap();
        let n: Vec<f64> = parts.map(|v| v.parse().unwrap()).collect();
        let mut im = Image::gray(120, 90, 0);
        let ink = [200u8];
        match op {
            "rr" => draw::rounded_rectangle(&mut im, (n[0], n[1], n[2], n[3]), n[4], &ink),
            "rect" => draw::rectangle(
                &mut im,
                n[0] as i32,
                n[1] as i32,
                n[2] as i32,
                n[3] as i32,
                &ink,
                true,
                0,
            ),
            "poly" => {
                let pts: Vec<(i32, i32)> =
                    n.chunks(2).map(|p| (p[0] as i32, p[1] as i32)).collect();
                draw::polygon_fill(&mut im, &pts, &ink);
            }
            "line" => {
                let pts: Vec<(f64, f64)> = n[2..].chunks(2).map(|p| (p[0], p[1])).collect();
                draw::polyline(&mut im, &pts, &ink, n[0] as i32, n[1] != 0.0);
            }
            "ellipse" => draw::ellipse(
                &mut im,
                n[0] as i32,
                n[1] as i32,
                n[2] as i32,
                n[3] as i32,
                &ink,
                true,
                1,
            ),
            "arc" => draw::arc(
                &mut im,
                n[0] as i32,
                n[1] as i32,
                n[2] as i32,
                n[3] as i32,
                n[4] as f32,
                n[5] as f32,
                &ink,
                n[6] as i32,
            ),
            "pie" => draw::pieslice(
                &mut im,
                n[0] as i32,
                n[1] as i32,
                n[2] as i32,
                n[3] as i32,
                n[4] as f32,
                n[5] as f32,
                &ink,
                true,
                1,
            ),
            "box" | "lanczos" | "lanczos_rgba" => {
                // deterministic source pattern, resized to n[0] x n[1]
                let ch = if op == "lanczos_rgba" { 4 } else { 1 };
                let (sw, sh) = (n[2] as i32, n[3] as i32);
                let mut src = Image::new(sw, sh, ch, &[0, 0, 0, 0]);
                for (i, v) in src.data.iter_mut().enumerate() {
                    *v = ((i * 7919 + (i / 13) * 104729) % 256) as u8;
                }
                im = src.resize(
                    n[0] as i32,
                    n[1] as i32,
                    if op == "box" {
                        Filter::Box
                    } else {
                        Filter::Lanczos
                    },
                );
            }
            _ => panic!("unknown op {op}"),
        }
        out += &hex(&im);
        out.push('\n');
    }
    out
}

/// Text probe: each line is font path, size, start x, start y, text; outputs length,
/// bbox, mask size, offset and mask bytes.
pub fn text_cases(cases: &str, out_path: &str) -> Result<(), String> {
    let cases = std::fs::read_to_string(cases).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let mut fonts: std::collections::HashMap<(String, i32), crate::text::Font> = Default::default();
    for line in cases.lines() {
        let p: Vec<&str> = line.splitn(5, '\t').collect();
        if p.len() != 5 {
            return Err("text probe: expected font, size, x, y and text".into());
        }
        let size: i32 = p[1].parse().map_err(|_| "bad size")?;
        let key = (p[0].to_string(), size);
        if !fonts.contains_key(&key) {
            fonts.insert(
                key.clone(),
                crate::text::Font::open(p[0], size, size as f64)?,
            );
        }
        let f = &fonts[&key];
        let sx: f32 = p[2].parse().map_err(|_| "bad x")?;
        let sy: f32 = p[3].parse().map_err(|_| "bad y")?;
        let t = p[4].replace("\\n", "\n");
        let len = f.length(&t);
        let bb = f.bbox(&t);
        let (m, off) = f.render(&t, (sx, sy));
        let hex: String = m.data.iter().map(|b| format!("{b:02x}")).collect();
        out += &format!(
            "{} {} {} {} {} {} {} {} {} {}\n",
            len * 64.0,
            bb.0,
            bb.1,
            bb.2,
            bb.3,
            m.w,
            m.h,
            off.0,
            off.1,
            hex
        );
    }
    std::fs::write(out_path, out).map_err(|e| e.to_string())
}

/// Parsed agent-log state as JSON lines, for comparing against the Python tracker.
pub fn agents() -> String {
    let log = crate::agentlog::shared();
    log.refresh();
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    let mut out = vec![serde_json::json!({
        "rate": r(log.rate(5.0)), "total": log.total_today(), "hit": log.cache_hit(5.0).map(r),
        "active": log.active(1440.0).iter().map(|s| s.path.to_string_lossy().to_string()).collect::<Vec<_>>(),
    })
    .to_string()];
    let mut sessions = log.sessions();
    sessions.sort_by(|a, b| a.path.cmp(&b.path));
    for s in sessions {
        let mut pending = s.pending.clone();
        pending.sort();
        out.push(
            serde_json::json!({
                "tool": s.tool, "path": s.path.to_string_lossy(), "cwd": s.cwd, "mtime": r(s.mtime),
                "file_mtime": r(s.file_mtime), "today": s.today, "cache_read": s.cache_read,
                "input_total": s.input_total, "context": s.context, "window": s.window,
                "turn_start": r(s.turn_start), "model": s.model, "effort": s.effort, "title": s.title,
                "label": s.label(), "turn_open": s.turn_open, "pending": pending,
            })
            .to_string(),
        );
    }
    out.join("\n") + "\n"
}
