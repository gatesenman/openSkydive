use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use skydive_platform::{Native, Platform};
use skydive_protocol::Action;
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    #[default]
    Default,
    AlwaysAsk,
    Auto,
    Deny,
}

type Rules = BTreeMap<String, BTreeMap<String, Choice>>;

#[derive(Default)]
pub struct Policy(Mutex<()>);

const VERBS: &[&str] = &[
    "type_text",
    "set_value",
    "click",
    "invoke",
    "double_click",
    "key_chord",
    "scroll",
    "select",
    "expand",
    "focus_window",
    "launch_app",
];

fn verb(action: &Action) -> Option<&'static str> {
    Some(match action {
        Action::TypeText { .. } => "type_text",
        Action::SetValue { .. } => "set_value",
        Action::Click { .. } => "click",
        Action::Invoke { .. } => "invoke",
        Action::DoubleClick { .. } => "double_click",
        Action::KeyChord { .. } => "key_chord",
        Action::Scroll { .. } => "scroll",
        Action::Select { .. } => "select",
        Action::Expand { .. } => "expand",
        Action::FocusWindow { .. } => "focus_window",
        Action::LaunchApp { .. } => "launch_app",
        Action::Highlight { .. } | Action::Done { .. } => return None,
    })
}

fn path(app: &AppHandle) -> Result<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("OPENSKYDIVE_TEST_POLICY_FILE") {
        return Ok(path.into());
    }
    Ok(app.path().app_config_dir()?.join("safety-policy-v1.json"))
}

fn read(file: &PathBuf) -> Result<Rules> {
    match fs::metadata(file) {
        Ok(info) => ensure!(info.len() <= 256 * 1024, "Safety policy file is too large"),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Rules::new()),
        Err(err) => return Err(err.into()),
    }
    Ok(serde_json::from_slice(&fs::read(file)?)?)
}

fn choice(rules: &Rules, app: &str, verb: &str) -> Choice {
    rules
        .get(app)
        .and_then(|verbs| verbs.get(verb))
        .copied()
        .unwrap_or_default()
}

pub fn for_action(app: &AppHandle, target: &str, action: &Action) -> Result<Choice> {
    let Some(verb) = verb(action) else {
        return Ok(Choice::Default);
    };
    let state = app.state::<Policy>();
    let _lock = state.0.lock().unwrap();
    let rules = read(&path(app)?)?;
    if rules.is_empty() {
        return Ok(Choice::Default);
    }
    Ok(choice(&rules, &Native.application_id(target)?, verb))
}

#[derive(Serialize)]
pub struct ApplicationPolicy {
    application: String,
    rules: BTreeMap<String, Choice>,
}

#[tauri::command]
pub fn application_policy(
    window: WebviewWindow,
    app: AppHandle,
    target: String,
) -> Result<ApplicationPolicy, String> {
    super::require_main(&window)?;
    let application = Native.application_id(&target).map_err(super::error)?;
    let state = app.state::<Policy>();
    let _lock = state.0.lock().unwrap();
    let rules = read(&path(&app).map_err(super::error)?).map_err(super::error)?;
    Ok(ApplicationPolicy {
        application: application
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&application)
            .to_owned(),
        rules: rules.get(&application).cloned().unwrap_or_default(),
    })
}

#[tauri::command]
pub async fn set_application_policy(
    window: WebviewWindow,
    app: AppHandle,
    target: String,
    verb: String,
    choice: Choice,
) -> Result<(), String> {
    super::require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        ensure!(VERBS.contains(&verb.as_str()), "Invalid policy action");
        let application = Native.application_id(&target)?;
        let session = app.state::<super::Session>();
        let _execution = session.1.lock().unwrap();
        let state = app.state::<Policy>();
        let _policy = state.0.lock().unwrap();
        let file = path(&app)?;
        let folder = file.parent().expect("policy path has a parent");
        let mut rules = read(&file)?;
        if choice == Choice::Default {
            if let Some(verbs) = rules.get_mut(&application) {
                verbs.remove(&verb);
                if verbs.is_empty() {
                    rules.remove(&application);
                }
            }
        } else {
            rules.entry(application).or_default().insert(verb, choice);
        }
        let bytes = serde_json::to_vec(&rules)?;
        ensure!(
            bytes.len() <= 256 * 1024,
            "Safety policy file would be too large"
        );
        fs::create_dir_all(folder)?;
        let tmp = folder.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        fs::write(&tmp, bytes)?;
        if let Err(err) = fs::rename(&tmp, &file) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    })
    .await
    .map_err(super::error)?
    .map_err(super::error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_match_executable_paths_and_action_verbs_independently() {
        let rules = BTreeMap::from([(
            "app1/editor.exe".into(),
            BTreeMap::from([
                ("type_text".into(), Choice::Deny),
                ("click".into(), Choice::AlwaysAsk),
            ]),
        )]);
        assert_eq!(choice(&rules, "app1/editor.exe", "type_text"), Choice::Deny);
        assert_eq!(
            choice(&rules, "app1/editor.exe", "click"),
            Choice::AlwaysAsk
        );
        assert_eq!(
            choice(&rules, "app2/editor.exe", "type_text"),
            Choice::Default
        );
    }
}
