#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let reusable = match args.as_slice() {
        [] => false,
        [flag] if flag == "--serve" => true,
        _ => anyhow::bail!("Usage: openskydive-brain [--serve]"),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    openskydive_desktop::brain_link::serve(runtime, reusable)
}
