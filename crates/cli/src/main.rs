use anyhow::{Result, bail};
use skydive_brain::{Demo, plan};
use skydive_protocol::{Element, Mode, Observation, Rect, Request};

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
        _ => bail!("Usage: openskydive doctor | demo [request]"),
    }
}
