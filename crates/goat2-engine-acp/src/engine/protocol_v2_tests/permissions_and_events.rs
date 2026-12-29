use super::*;
use crate::engine::shared_requests::PendingPermissionRef;

/// Opens a permission the person must answer (approval-required mode) and returns its key and the
/// lines the agent receives back.
async fn open_permission(
    shared: &Arc<Shared>,
    tool_call_id: &str,
) -> (String, futures::channel::mpsc::UnboundedReceiver<String>) {
    shared.policy.lock().expect("policy").runtime_mode =
        goat2_contracts::RuntimeMode::ApprovalRequired;
    let params = json!({
        "sessionId": "sess-1",
        "toolCall": {"toolCallId": tool_call_id, "title": "Run shell", "kind": "execute",
            "rawInput": {"command": "ls"}},
        "options": [
            {"optionId": "allow", "name": "Allow once", "kind": "allow_once"},
            {"optionId": "deny", "name": "Reject", "kind": "reject_once"}
        ]
    });
    let (responder, answers) = test_responder("session/request_permission", params.clone()).await;
    shared.on_permission(params, responder);
    let key = shared
        .state
        .lock()
        .expect("state")
        .pending
        .keys()
        .next()
        .cloned()
        .expect("an open permission");
    (key, answers)
}

/// An Antigravity turn whose prompt `prompt_seq` carries the sent steer `steer`.
fn steered_antigravity_turn(shared: &Arc<Shared>, prompt_seq: u64, steer: &str) {
    let mut state = shared.state.lock().expect("state");
    state.prompt_counter = prompt_seq;
    let mut turn = antigravity_turn(shared);
    turn.prompt_seq = prompt_seq;
    turn.add_pending_steer(prompt_seq, vec![InputId::new(steer)]);
    turn.mark_steer_sent(prompt_seq);
    state.turn = Some(turn);
}

mod auto_shell;
mod finalize_and_media;
mod permissions_and_steering;
