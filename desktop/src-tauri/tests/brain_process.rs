use openskydive_desktop::{Provider, Settings, brain_link::BrainClient};
use skydive_brain::{Planner, Receipt};
use skydive_protocol::{Action, Element, Mode, Observation, Rect, Request, Status};

#[tokio::test(flavor = "current_thread")]
async fn companion_plans_successive_steps_over_the_versioned_socket() {
    let client = BrainClient::spawn_from(
        env!("CARGO_BIN_EXE_openskydive-brain").as_ref(),
        Settings {
            provider: Provider::Demo,
            endpoint: String::new(),
            model: String::new(),
            share_image: false,
            show_image: false,
        },
    )
    .await
    .unwrap();
    let request = Request {
        mode: Mode::Drive,
        window: "fixture".into(),
        request: "type and select hello".into(),
    };
    let observation = Observation {
        window: request.window.clone(),
        snapshot: "first".into(),
        width: 80,
        height: 24,
        jpeg: None,
        elements: vec![Element {
            id: "field".into(),
            parent: None,
            role: "edit".into(),
            label: "Editor".into(),
            enabled: true,
            editable: true,
            rect: Rect {
                x: 1,
                y: 1,
                width: 50,
                height: 20,
            },
            value: Some(String::new()),
        }],
    };
    let action = client.plan(&request, &observation).await.unwrap();
    assert!(
        matches!(action, Action::TypeText { element, text, .. } if element == "field" && text == "hello")
    );
    let mut fresh = observation;
    fresh.snapshot = "next".into();
    let action = client
        .next(
            &request,
            &fresh,
            &[Receipt {
                intent: "Type hello".into(),
                status: Status::Verified,
            }],
        )
        .await
        .unwrap();
    assert!(matches!(action, Action::KeyChord { element, .. } if element == "field"));
}
