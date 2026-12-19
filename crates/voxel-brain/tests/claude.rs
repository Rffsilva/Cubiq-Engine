//! The request the brain sends and how it reads answers, against the
//! SDK's mock transport (no network, no key).

use anthropic::transport::mock::MockHttpClient;
use anthropic::types::beta::messages::BetaMessage;
use voxel_brain::{ClaudeBrain, ask};
use voxel_script::brain::{AskRequest, Brain};

fn req() -> AskRequest {
    AskRequest {
        id: 7,
        model: "claude-opus-5-5".into(),
        effort: "low".into(),
        max_output_tokens: 300,
        system: "You are Mira, the baker.".into(),
        history: vec![("hello".into(), "Hello, dear!".into())],
        text: "where are the coins?".into(),
    }
}

#[tokio::test]
async fn sends_persona_history_and_budget_settings() {
    let api = MockHttpClient::new();
    let mut m = BetaMessage::mock("In the cave up north, dear.");
    m.usage.input_tokens = 120;
    m.usage.output_tokens = 9;
    api.push_message(m);
    let r = ask(&api.client(), &req()).await;
    assert_eq!(r.id, 7);
    assert_eq!(r.text.as_deref(), Some("In the cave up north, dear."));
    assert_eq!((r.input_tokens, r.output_tokens), (120, 9));
    let sent = api.last_request();
    let body: serde_json::Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["max_tokens"], 300);
    assert_eq!(body["system"], "You are Mira, the baker.");
    assert_eq!(body["output_config"]["effort"], "low");
    assert_eq!(body["fallbacks"], "default");
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[2]["content"], "where are the coins?");
    let beta = sent.headers.get("anthropic-beta").unwrap().to_str().unwrap();
    assert!(beta.contains("server-side-fallback-2026-07-01"), "{beta}");
}

#[tokio::test]
async fn errors_become_fallbacks_not_crashes() {
    let api = MockHttpClient::new();
    api.push_api_error(400, anthropic::types::shared::ErrorType::InvalidRequest, "bad model");
    let r = ask(&api.client(), &req()).await;
    assert!(r.text.is_none());
    assert!(r.error.unwrap().contains("API error"));
}

#[test]
fn brain_answers_off_the_game_thread() {
    let api = MockHttpClient::new();
    api.push_message(BetaMessage::mock("Fresh rolls!"));
    let b = ClaudeBrain::with_client(api.client()).unwrap();
    b.send(req());
    let mut got = Vec::new();
    for _ in 0..200 {
        got.extend(b.take());
        if !got.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text.as_deref(), Some("Fresh rolls!"));
}
