//! Pure-Rust workspace utilities replacing legacy shell/Python scripts
//! (`--soften-icons`, `--set-registrations`, `--make-demo`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;

/// CLI dispatcher for developer/build-time tooling flags. Returns `Some(exit_code)` when handled.
pub fn try_run_cli(args: &[String]) -> Option<i32> {
    let first = args.first()?.as_str();
    match first {
        "--soften-icons" => Some(cmd_soften_icons()),
        "--set-registrations" => Some(cmd_set_registrations(&args[1..])),
        "--make-demo" => Some(cmd_make_demo(&args[1..])),
        _ => None,
    }
}

// ============================================================================
// --soften-icons (replaces tools/soften_icons.py)
// ============================================================================

const CORNER_RADIUS: f64 = 2.2;

fn fmt_num(v: f64) -> String {
    let mut s = format!("{v:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s
    }
}

fn dist2(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

type Point2 = (f64, f64);
type PolySubpath = (Vec<Point2>, bool);
type RoundedCorner = (Point2, Point2, Point2);

fn parse_poly_path(d: &str) -> Option<Vec<PolySubpath>> {
    if d.contains(['C', 'c', 'S', 's', 'Q', 'q', 'T', 't', 'A', 'a']) {
        return None;
    }
    let tok_re = Regex::new(r"([MmLlHhVvZz])|(-?\d*\.?\d+(?:e-?\d+)?)").ok()?;
    let toks: Vec<(Option<&str>, Option<f64>)> = tok_re
        .captures_iter(d)
        .filter_map(|c| {
            if let Some(cmd) = c.get(1) {
                Some((Some(cmd.as_str()), None))
            } else {
                let v: f64 = c.get(2)?.as_str().parse().ok()?;
                Some((None, Some(v)))
            }
        })
        .collect();

    let mut subs: Vec<(Vec<(f64, f64)>, bool)> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let (mut x, mut y) = (0.0f64, 0.0f64);
    let mut i = 0usize;
    let mut cmd = "";

    let flush = |cur: &mut Vec<(f64, f64)>, subs: &mut Vec<(Vec<(f64, f64)>, bool)>, closed: bool| {
        if cur.len() >= 2 {
            subs.push((std::mem::take(cur), closed));
        } else {
            cur.clear();
        }
    };

    while i < toks.len() {
        if let Some(c) = toks[i].0 {
            cmd = c;
            i += 1;
            if matches!(cmd, "Z" | "z") {
                flush(&mut cur, &mut subs, true);
                if let Some(last_sub) = subs.last()
                    && let Some(&p0) = last_sub.0.first()
                {
                    (x, y) = p0;
                }
            } else if matches!(cmd, "M" | "m") {
                flush(&mut cur, &mut subs, false);
            }
            continue;
        }
        let next_num = |idx: &mut usize| -> Option<f64> {
            let v = toks.get(*idx)?.1?;
            *idx += 1;
            Some(v)
        };
        match cmd {
            "M" | "m" => {
                let (nx, ny) = (next_num(&mut i)?, next_num(&mut i)?);
                (x, y) = if cmd == "m" { (x + nx, y + ny) } else { (nx, ny) };
                cur.clear();
                cur.push((x, y));
                cmd = if cmd == "m" { "l" } else { "L" };
            }
            "L" | "l" => {
                let (nx, ny) = (next_num(&mut i)?, next_num(&mut i)?);
                (x, y) = if cmd == "l" { (x + nx, y + ny) } else { (nx, ny) };
                cur.push((x, y));
            }
            "H" | "h" => {
                let nx = next_num(&mut i)?;
                x = if cmd == "h" { x + nx } else { nx };
                cur.push((x, y));
            }
            "V" | "v" => {
                let ny = next_num(&mut i)?;
                y = if cmd == "v" { y + ny } else { ny };
                cur.push((x, y));
            }
            _ => return None,
        }
    }
    flush(&mut cur, &mut subs, false);
    Some(subs)
}

fn round_poly(pts: &[(f64, f64)], closed: bool, r: f64) -> String {
    if pts.is_empty() {
        return String::new();
    }
    let mut p = vec![pts[0]];
    for &q in &pts[1..] {
        if dist2(q, *p.last().expect("non-empty")) > 1e-6 {
            p.push(q);
        }
    }
    if closed && p.len() > 1 && dist2(p[0], *p.last().expect("non-empty")) < 1e-6 {
        p.pop();
    }
    let n = p.len();
    if n < 3 {
        let mut s = String::from("M");
        for (idx, &(ax, ay)) in p.iter().enumerate() {
            if idx > 0 {
                s.push(' ');
            }
            s.push_str(&format!("{} {}", fmt_num(ax), fmt_num(ay)));
        }
        if closed {
            s.push('z');
        }
        return s;
    }

    let mut corners: BTreeMap<usize, RoundedCorner> = BTreeMap::new();
    let range: Box<dyn Iterator<Item = usize>> = if closed {
        Box::new(0..n)
    } else {
        Box::new(1..n - 1)
    };
    for k in range {
        let a = p[(k + n - 1) % n];
        let b = p[k];
        let c = p[(k + 1) % n];
        let la = dist2(a, b);
        let lc = dist2(b, c);
        if la <= 1e-9 || lc <= 1e-9 {
            continue;
        }
        let v1 = ((a.0 - b.0) / la, (a.1 - b.1) / la);
        let v2 = ((c.0 - b.0) / lc, (c.1 - b.1) / lc);
        if v1.0 * v2.0 + v1.1 * v2.1 < -0.999 {
            continue;
        }
        let rr = r.min(la * 0.5).min(lc * 0.5);
        corners.insert(
            k,
            (
                (b.0 + v1.0 * rr, b.1 + v1.1 * rr),
                b,
                (b.0 + v2.0 * rr, b.1 + v2.1 * rr),
            ),
        );
    }

    let mut out = String::new();
    for (k, &pt) in p.iter().enumerate() {
        let cmd = if k == 0 { "M" } else { "L" };
        if let Some(&(s, b, e)) = corners.get(&k) {
            out.push_str(&format!(
                "{cmd}{} {}Q{} {} {} {}",
                fmt_num(s.0),
                fmt_num(s.1),
                fmt_num(b.0),
                fmt_num(b.1),
                fmt_num(e.0),
                fmt_num(e.1)
            ));
        } else {
            out.push_str(&format!("{cmd}{} {}", fmt_num(pt.0), fmt_num(pt.1)));
        }
    }
    if closed {
        out.push('z');
    }
    out
}

pub fn soften_svg(svg: &str) -> String {
    let path_re = Regex::new(r#"\bd="([^"]*)""#).expect("valid regex");
    let step1 = path_re.replace_all(svg, |caps: &regex::Captures<'_>| {
        let d = &caps[1];
        if let Some(subs) = parse_poly_path(d) {
            let joined: String = subs
                .iter()
                .map(|(pts, closed)| round_poly(pts, *closed, CORNER_RADIUS))
                .collect();
            format!(r#"d="{joined}""#)
        } else {
            caps[0].to_string()
        }
    });

    let poly_re = Regex::new(r#"<(polygon|polyline) points="([^"]*)""#).expect("valid regex");
    let num_re = Regex::new(r"-?\d*\.?\d+").expect("valid regex");
    let step2 = poly_re.replace_all(&step1, |caps: &regex::Captures<'_>| {
        let nums: Vec<f64> = num_re
            .find_iter(&caps[2])
            .filter_map(|m| m.as_str().parse().ok())
            .collect();
        let pts: Vec<Point2> = nums.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect();
        let closed = &caps[1] == "polygon";
        format!(r#"<path d="{}""#, round_poly(&pts, closed, CORNER_RADIUS))
    });

    let rect_re = Regex::new(r"<rect([^>]*?)/>").expect("valid regex");
    rect_re
        .replace_all(&step2, |caps: &regex::Captures<'_>| {
            let attrs = &caps[1];
            if attrs.contains("rx=") {
                caps[0].to_string()
            } else {
                format!(r#"<rect{attrs} rx="{CORNER_RADIUS}"/>"#)
            }
        })
        .into_owned()
}

fn cmd_soften_icons() -> i32 {
    let src = Path::new("assets/icons");
    let dst = Path::new("assets/icons_soft");
    if let Err(e) = std::fs::create_dir_all(dst) {
        eprintln!("failed creating {}: {e}", dst.display());
        return 1;
    }
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(src) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "svg"))
            .collect(),
        Err(e) => {
            eprintln!("failed reading {}: {e}", src.display());
            return 1;
        }
    };
    entries.sort();
    let mut changed = 0usize;
    for path in &entries {
        let Ok(raw) = std::fs::read_to_string(path) else { continue };
        let soft = soften_svg(&raw);
        if soft != raw {
            changed += 1;
        }
        if let Some(name) = path.file_name()
            && let Err(e) = std::fs::write(dst.join(name), soft)
        {
            eprintln!("failed writing softened icon {}: {e}", name.to_string_lossy());
            return 1;
        }
    }
    println!("{} icons, {changed} with softened corners", entries.len());
    0
}

// ============================================================================
// --set-registrations (replaces tools/set_registrations.py)
// ============================================================================

pub fn validate_registrations(doc: &serde_json::Value) -> Vec<String> {
    let mut problems = Vec::new();
    let guid_re = Regex::new(r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")
        .expect("valid guid regex");

    if let Some(g) = doc.get("google") {
        let gid = g.get("client_id").and_then(|v| v.as_str()).unwrap_or("").trim();
        if !gid.is_empty() && !(gid.ends_with(".apps.googleusercontent.com") && gid.len() > 40 && !gid.contains(' ')) {
            problems.push("google.client_id should look like 1234567890-abc...xyz.apps.googleusercontent.com".into());
        }
        let sec = g.get("client_secret").and_then(|v| v.as_str()).unwrap_or("").trim();
        if !gid.is_empty() && !sec.is_empty() && sec.len() < 10 {
            problems.push("google.client_secret looks too short".into());
        }
    }
    if let Some(ms) = doc.get("microsoft").and_then(|m| m.get("client_id")).and_then(|v| v.as_str()) {
        let ms = ms.trim();
        if !ms.is_empty() && !guid_re.is_match(ms) {
            problems.push("microsoft.client_id should be a GUID".into());
        }
    }
    if let Some(ck) = doc.get("cloudkit") {
        let cont = ck.get("container").and_then(|v| v.as_str()).unwrap_or("").trim();
        let tok = ck.get("api_token").and_then(|v| v.as_str()).unwrap_or("").trim();
        if !cont.is_empty() && !tok.is_empty() {
            if !cont.starts_with("iCloud.") {
                problems.push("cloudkit.container should look like iCloud.com.yourname.notesys".into());
            }
            if tok.len() < 32 {
                problems.push("cloudkit.api_token looks too short".into());
            }
            let env = ck.get("environment").and_then(|v| v.as_str()).unwrap_or("production");
            if env != "production" && env != "development" {
                problems.push("cloudkit.environment must be production or development".into());
            }
        }
    }
    problems
}

fn cmd_set_registrations(args: &[String]) -> i32 {
    let path = Path::new("assets/cloud/clients.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("could not read {}", path.display());
        return 1;
    };
    let Ok(mut doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        eprintln!("invalid JSON in {}", path.display());
        return 1;
    };

    let mut check_only = false;
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        if flag == "--check" {
            check_only = true;
            i += 1;
            continue;
        }
        let Some(val) = args.get(i + 1) else {
            eprintln!("missing value for {flag}");
            return 2;
        };
        let target = match flag {
            "--google-id" => Some(("google", "client_id")),
            "--google-secret" => Some(("google", "client_secret")),
            "--microsoft-id" => Some(("microsoft", "client_id")),
            "--cloudkit-container" => Some(("cloudkit", "container")),
            "--cloudkit-token" => Some(("cloudkit", "api_token")),
            "--cloudkit-environment" => Some(("cloudkit", "environment")),
            _ => None,
        };
        if let Some((sect, key)) = target
            && let Some(obj) = doc.as_object_mut()
        {
            let entry = obj
                .entry(sect)
                .or_insert_with(|| serde_json::json!({}));
            if let Some(sub) = entry.as_object_mut() {
                sub.insert(key.into(), serde_json::Value::String(val.trim().to_string()));
            }
        }
        i += 2;
    }

    let problems = validate_registrations(&doc);
    if !problems.is_empty() {
        for p in problems {
            eprintln!("problem: {p}");
        }
        return 1;
    }
    if !check_only
        && let Ok(pretty) = serde_json::to_string_pretty(&doc)
        && let Err(e) = std::fs::write(path, format!("{pretty}\n"))
    {
        eprintln!("write failed: {e}");
        return 1;
    }
    println!("clients.json valid");
    0
}

// ============================================================================
// --make-demo (replaces tools/make_demo.sh)
// ============================================================================

fn cmd_make_demo(args: &[String]) -> i32 {
    let Some(story) = args.first() else {
        eprintln!("usage: notesys --make-demo <tools|cloud|splash> [outdir]");
        return 2;
    };
    let out_dir = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("demo-{story}")));
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("failed creating {}: {e}", out_dir.display());
        return 1;
    }
    let temp_data = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("tempdir error: {e}");
            return 1;
        }
    };
    let bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("target/release/notesys"));
    let size = std::env::var("DEMO_SIZE").unwrap_or_else(|_| "1280x800".into());
    let theme = std::env::var("DEMO_THEME").unwrap_or_else(|_| "light".into());

    let status = Command::new(bin)
        .env("NOTESYS_DEMO", story)
        .env("NOTESYS_DEMO_OUT", &out_dir)
        .env("NOTESYS_DEMO_SIZE", &size)
        .env("NOTESYS_DEMO_THEME", &theme)
        .env("NOTESYS_DATA_DIR", temp_data.path())
        .status();
    let code = match status {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("failed running demo capture: {e}");
            return 1;
        }
    };

    let frames_txt = out_dir.join("frames.txt");
    if !frames_txt.is_file() {
        eprintln!("no frames were recorded in {}", frames_txt.display());
        return 1;
    }
    let mp4_path = out_dir.join(format!("{story}.mp4"));
    let _ = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i"])
        .arg(&frames_txt)
        .args(["-vf", "fps=30,format=yuv420p", "-movflags", "+faststart"])
        .arg(&mp4_path)
        .status();

    let gif_path = out_dir.join(format!("{story}.gif"));
    let _ = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i"])
        .arg(&frames_txt)
        .args([
            "-vf",
            "fps=15,scale=min(960\\,iw):-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4",
        ])
        .arg(&gif_path)
        .status();

    println!("wrote {} and {} (demo exit: {code})", mp4_path.display(), gif_path.display());
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soften_svg_rounds_sharp_corners_and_rects() {
        let raw = r#"<svg viewBox="0 0 24 24"><path d="M4 4L20 4L20 20L4 20Z"/><rect x="2" y="2" width="10" height="10"/></svg>"#;
        let out = soften_svg(raw);
        assert!(out.contains("Q20 4"), "expected quadratic corner: {out}");
        assert!(out.contains(r#"rx="2.2""#), "expected rounded rect: {out}");
    }

    #[test]
    fn validate_registrations_rejects_bad_guid() {
        let bad = serde_json::json!({
            "google": { "client_id": "short", "client_secret": "123" },
            "microsoft": { "client_id": "not-a-guid" }
        });
        let errs = validate_registrations(&bad);
        assert_eq!(errs.len(), 3, "{errs:?}");
    }
}
