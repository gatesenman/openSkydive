use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, process::Command};

const FIXTURE: &str = "live_mocks_receive_changed_frames_and_tools_use_the_drive_gate";
const METRICS: [&str; 2] = [
    "brain_spawn_handshake_ms",
    "live_request_to_gated_proposal_and_audio_ms",
];
const PROVIDERS: [&str; 3] = ["openai-realtime", "gemini-live", "qwen-omni"];

pub fn run(args: &[String]) -> Result<()> {
    let samples = match args {
        [] => 5,
        [flag, count] if flag == "--samples" => {
            count.parse::<usize>().context("Invalid sample count")?
        }
        _ => bail!("Usage: openskydive bench live [--samples N]"),
    };
    ensure!((1..=30).contains(&samples), "Sample count must be 1–30");
    let workspace = std::env::current_dir()?;
    let root = workspace
        .ancestors()
        .find(|path| {
            path.join("desktop/src-tauri/tests/brain_process.rs")
                .is_file()
        })
        .context("Run bench live from an openSkydive source checkout with Cargo installed")?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut series = BTreeMap::<_, Vec<f64>>::new();
    for sample in 1..=samples {
        let output = Command::new(&cargo)
            .current_dir(root)
            .args([
                "test",
                "--locked",
                "-q",
                "-p",
                "openskydive-desktop",
                "--test",
                "brain_process",
                FIXTURE,
                "--",
                "--exact",
                "--nocapture",
            ])
            .output()
            .context("Could not run the local Live mock fixture via Cargo")?;
        ensure!(
            output.status.success(),
            "Live mock failed in sample {sample}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        for (provider, values) in parse_sample(std::str::from_utf8(&output.stdout)?)? {
            for (metric, value) in METRICS.into_iter().zip(values) {
                series
                    .entry((provider.clone(), metric))
                    .or_default()
                    .push(value);
            }
        }
    }
    for ((provider, metric), mut values) in series {
        values.sort_by(f64::total_cmp);
        println!(
            "{}",
            json!({
                "scope": "local-mock",
                "provider": provider,
                "metric": metric,
                "samples": samples,
                "p50": values[(samples - 1) / 2],
                "p95": values[(95 * samples).div_ceil(100) - 1],
            })
        );
    }
    Ok(())
}

fn parse_sample(output: &str) -> Result<BTreeMap<String, [f64; 2]>> {
    let mut sample = BTreeMap::new();
    for line in output.lines().filter(|line| line.starts_with('{')) {
        let row: Value = serde_json::from_str(line)?;
        if row["benchmark"] != "live-mock" {
            continue;
        }
        let provider = row["provider"]
            .as_str()
            .filter(|name| PROVIDERS.contains(name))
            .context("Unexpected Live mock provider")?;
        let measurement = |metric| {
            row.get(metric)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n >= 0.0)
                .context("Missing or invalid Live mock timing")
        };
        let values = [measurement(METRICS[0])?, measurement(METRICS[1])?];
        ensure!(
            sample.insert(provider.to_owned(), values).is_none(),
            "Duplicate Live mock provider"
        );
    }
    ensure!(
        sample.len() == PROVIDERS.len(),
        "Missing Live mock provider"
    );
    Ok(sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_rows_require_all_unique_providers_and_finite_timings() {
        let row = |provider| {
            json!({"benchmark":"live-mock","provider":provider,
                "brain_spawn_handshake_ms":10,"live_request_to_gated_proposal_and_audio_ms":5})
            .to_string()
        };
        let rows = PROVIDERS.map(row);
        let output = format!("running 1 test\n{}\n", rows.join("\n"));
        let result = parse_sample(&output).unwrap();
        assert_eq!(result["gemini-live"], [10.0, 5.0]);
        assert!(parse_sample(&rows[..2].join("\n")).is_err());
        assert!(parse_sample(&format!("{output}\n{}", rows[0])).is_err());
        assert!(parse_sample(&output.replace(":5", ":-5")).is_err());
    }
}
