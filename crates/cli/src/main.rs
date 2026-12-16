use anyhow::{Result, bail, ensure};
use skydive_brain::{DecisionBackend, Demo, plan};
use skydive_platform::{Inspection, Native, Platform};
use skydive_protocol::{Element, Mode, Observation, Rect, Request};

mod bench_live;
mod mcp;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("doctor") => {
            println!(
                "openSkydive {} on {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            );
            println!(
                "Rust brain: in-process; offline demo requires no credentials or desktop permissions."
            );
            Ok(())
        }
        Some("demo") => {
            let request = if args.len() > 1 {
                args[1..].join(" ")
            } else {
                "type Hello from openSkydive!".into()
            };
            let window = "fixture".to_owned();
            let proposal = plan(
                Request {
                    mode: Mode::DryRun,
                    window: window.clone(),
                    request,
                },
                &Observation {
                    window,
                    snapshot: "fixture-1".into(),
                    width: 640,
                    height: 400,
                    jpeg: None,
                    elements: vec![Element {
                        id: "editor".into(),
                        parent: None,
                        role: "edit".into(),
                        label: "Demo editor".into(),
                        enabled: true,
                        editable: true,
                        rect: Rect {
                            x: 20,
                            y: 32,
                            width: 600,
                            height: 340,
                        },
                        value: Some(String::new()),
                    }],
                },
                &Demo,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(proposal.proposal())?);
            println!("Dry-run: no OS input posted.");
            Ok(())
        }
        Some("windows") if args.len() == 1 => {
            println!("{}", serde_json::to_string_pretty(&Native.windows()?)?);
            Ok(())
        }
        Some("inspect") if args.len() == 3 && args[1] == "--window" => {
            let window = value(&mut args[2..].iter(), "--window")?;
            let observation = Native.observe(window, false)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&Inspection::from(observation))?
            );
            Ok(())
        }
        Some("run") => {
            let options = RunOptions::parse(&args[1..])?;
            let observation = Native.observe(&options.window, false)?;
            let proposal = plan(
                Request {
                    mode: Mode::DryRun,
                    window: options.window,
                    request: options.text,
                },
                &observation,
                &Demo,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(proposal.proposal())?);
            if !options.quiet {
                eprintln!("Dry-run: no OS input posted.");
            }
            Ok(())
        }
        Some("bench") if args.get(1).is_some_and(|arg| arg == "capture") => {
            bench_capture(&Native, &args[2..])
        }
        Some("bench") if args.get(1).is_some_and(|arg| arg == "live") => {
            bench_live::run(&args[2..])
        }
        Some("decide") if args.len() == 5 && args[1] == "--backend" && args[3] == "--text" => {
            let (backend, env) = match args[2].as_str() {
                "openai" => (DecisionBackend::OpenAi, "OPENAI_API_KEY"),
                "jev" => (DecisionBackend::Jev, "TYPESAFE_API_KEY"),
                _ => bail!("Expected decision backend openai or jev"),
            };
            let key = std::env::var(env).map_err(|_| anyhow::anyhow!("Missing {env}"))?;
            println!("{}", backend.assess(&args[4], &key).await?);
            Ok(())
        }
        Some("mcp") if args.len() == 4 && args[1] == "--stdio" && args[2] == "--window" => {
            let window = value(&mut args[3..].iter(), "--window")?;
            mcp::serve(&Native, window)
        }
        Some("point") if args.len() == 5 && args[1] == "--window" && args[3] == "--label" => {
            let observation = Native.observe(&args[2], false)?;
            let preview = skydive_brain::pointer::point(&args[4], &observation, None)?;
            println!("{}", serde_json::to_string_pretty(preview.proposal())?);
            Ok(())
        }
        _ => bail!(
            "Usage: openskydive doctor | demo [request] | windows | inspect --window ID | run --window ID --text TEXT [--dry-run] [--quiet] | bench capture --window ID [--samples N] | bench live [--samples N] | decide --backend openai|jev --text TEXT | mcp --stdio --window ID | point --window ID --label LABEL"
        ),
    }
}

struct RunOptions {
    window: String,
    text: String,
    quiet: bool,
}

fn value<'a>(args: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<&'a str> {
    args.next()
        .map(String::as_str)
        .filter(|value| !value.is_empty() && !value.starts_with("--"))
        .ok_or_else(|| anyhow::anyhow!("Missing value for {flag}"))
}

impl RunOptions {
    fn parse(args: &[String]) -> Result<Self> {
        let mut args = args.iter();
        let (mut window, mut text, mut quiet) = (None, None, false);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--window" if window.is_none() => window = Some(value(&mut args, arg)?.to_owned()),
                "--text" if text.is_none() => text = Some(value(&mut args, arg)?.to_owned()),
                "--provider" => ensure!(
                    value(&mut args, arg)? == "demo",
                    "Only the offline demo planner is supported"
                ),
                "--dry-run" => {}
                "--quiet" => quiet = true,
                _ => bail!("Unsupported or duplicate run flag: {arg}"),
            }
        }
        let window = window.ok_or_else(|| anyhow::anyhow!("Select a window ID with --window"))?;
        let text = text.ok_or_else(|| anyhow::anyhow!("Provide a request with --text"))?;
        Ok(Self {
            window,
            text,
            quiet,
        })
    }
}

fn bench_capture(platform: &dyn Platform, args: &[String]) -> Result<()> {
    let mut args = args.iter();
    let (mut window, mut samples) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--window" if window.is_none() => window = Some(value(&mut args, arg)?),
            "--samples" if samples.is_none() => {
                samples = Some(value(&mut args, arg)?.parse::<usize>()?)
            }
            _ => bail!("Unsupported or duplicate capture flag: {arg}"),
        }
    }
    let window = window.ok_or_else(|| anyhow::anyhow!("Select a window ID with --window"))?;
    let samples = samples.unwrap_or(30);
    ensure!((1..=300).contains(&samples), "Sample count must be 1–300");
    println!(
        "{}",
        capture_metrics(samples, || platform.capture_window(window))?
    );
    Ok(())
}

fn capture_metrics(
    samples: usize,
    mut capture: impl FnMut() -> Result<String>,
) -> Result<serde_json::Value> {
    let mut timings = Vec::with_capacity(samples);
    let mut previous = None;
    let mut changed = 0;
    let mut encoded_bytes = 0;
    for _ in 0..samples {
        let now = std::time::Instant::now();
        let image = capture()?;
        timings.push(now.elapsed().as_secs_f64() * 1000.0);
        encoded_bytes += image.len();
        changed += usize::from(previous.as_ref() != Some(&image));
        previous = Some(image);
    }
    timings.sort_by(f64::total_cmp);
    Ok(serde_json::json!({
        "samples": samples,
        "changed_frames": changed,
        "total_base64_bytes": encoded_bytes,
        "capture_p50_ms": timings[(samples - 1) / 2],
        "capture_p95_ms": timings[(95 * samples).div_ceil(100) - 1],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(flags: &[&str]) -> Vec<String> {
        flags.iter().map(|flag| (*flag).to_owned()).collect()
    }

    #[test]
    fn inspection_keeps_geometry_and_omits_images_and_edit_values() {
        let observation = Observation {
            window: "window".into(),
            snapshot: "sample".into(),
            width: 20,
            height: 15,
            jpeg: Some("fixture image".into()),
            elements: vec![Element {
                id: "edit".into(),
                parent: Some("root".into()),
                role: "edit".into(),
                label: "Input".into(),
                enabled: true,
                editable: true,
                rect: Rect {
                    x: 1,
                    y: 2,
                    width: 5,
                    height: 6,
                },
                value: Some("fixture value".into()),
            }],
        };
        let result = serde_json::to_value(Inspection::from(observation)).unwrap();
        assert_eq!(result["elements"][0]["parent"], "root");
        assert_eq!(result["elements"][0]["rect"]["width"], 5);
        assert!(result.get("jpeg").is_none());
        assert!(result["elements"][0].get("value").is_none());
    }

    #[test]
    fn run_requires_explicit_target_and_rejects_input_bypasses() {
        let options = RunOptions::parse(&args(&[
            "--window", "window", "--text", "inspect", "--quiet",
        ]))
        .unwrap();
        assert_eq!(options.window, "window");
        assert_eq!(options.text, "inspect");
        assert!(options.quiet);
        assert!(RunOptions::parse(&args(&["--text", "inspect"])).is_err());
        assert!(
            RunOptions::parse(&args(&["--window", "x", "--text", "a", "--no-confirm"])).is_err()
        );
    }

    #[test]
    fn capture_benchmark_counts_only_changed_frames_and_never_exports_images() {
        let mut frames = ["a", "a", "bb"].into_iter();
        let result = capture_metrics(3, || Ok(frames.next().unwrap().into())).unwrap();
        assert_eq!(result["samples"], 3);
        assert_eq!(result["changed_frames"], 2);
        assert_eq!(result["total_base64_bytes"], 4);
        assert!(
            result["capture_p50_ms"].as_f64().unwrap()
                <= result["capture_p95_ms"].as_f64().unwrap()
        );
        assert_eq!(result.as_object().unwrap().len(), 5);
    }
}
