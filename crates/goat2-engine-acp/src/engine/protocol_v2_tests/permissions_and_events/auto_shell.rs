use super::*;

#[tokio::test]
async fn agy_auto_shell_selects_once_without_opening_an_approval() {
    for session in ["sess-1", "child-1"] {
        let (shared, mut rx) = antigravity_steering_shared();
        shared.state.lock().unwrap().turn = Some(antigravity_turn(&shared));
        shared.policy.lock().unwrap().runtime_mode = goat2_contracts::RuntimeMode::Auto;
        session_update(
            &shared,
            json!({"sessionUpdate":"tool_call","toolCallId":"cmd","kind":"execute",
            "title":"Run command?","rawInput":{"CommandLine": if session == "sess-1" { "pwd" } else { "other" }},
            "status":"pending"}),
        );
        let params = json!({"sessionId":session,
            "toolCall":{"toolCallId":"cmd","title":"Run command?","kind":"execute",
                "rawInput":{"CommandLine":"pwd"}},
            "options":[{"optionId":"always","kind":"allow_always","name":"Always"},
                {"optionId":"once","kind":"allow_once","name":"Once"},
                {"optionId":"deny","kind":"reject_once","name":"Deny"}]});
        let (responder, mut answers) =
            test_responder("session/request_permission", params.clone()).await;
        shared.on_permission(params, responder);
        assert!(shared.state.lock().unwrap().pending.is_empty());
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|e| matches!(e, EngineEvent::RequestOpened { .. }))
        );
        let line = tokio::time::timeout(
            Duration::from_secs(10),
            futures::StreamExt::next(&mut answers),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(line.contains("\"once\""), "{line}");
    }
}

#[tokio::test]
async fn agy_auto_shell_keeps_plan_conflicts_and_persistent_grants_gated() {
    for case in [
        "plan",
        "conflict",
        "persistent",
        "duplicate",
        "approval-required",
    ] {
        let (shared, mut rx) = antigravity_steering_shared();
        shared.state.lock().unwrap().turn = Some(antigravity_turn(&shared));
        shared.policy.lock().unwrap().runtime_mode = if case == "approval-required" {
            goat2_contracts::RuntimeMode::ApprovalRequired
        } else {
            goat2_contracts::RuntimeMode::Auto
        };
        let mut params = json!({"sessionId":"sess-1",
            "toolCall":{"toolCallId":"cmd","title":"Run ls","kind":"execute","rawInput":{"CommandLine":"ls"}},
            "options":[{"optionId":"always","kind":"allow_always","name":"Always"},
                {"optionId":"deny","kind":"reject_once","name":"Deny"}]});
        if case != "persistent" {
            params["options"]
                .as_array_mut()
                .unwrap()
                .push(json!({"optionId":"once","kind":"allow_once","name":"Once"}));
        }
        if case == "duplicate" {
            params["options"][0]["optionId"] = json!("once");
        }
        if case == "plan" {
            shared.state.lock().unwrap().interaction_mode =
                Some(goat2_contracts::ProviderInteractionMode::Plan);
        }
        if case == "conflict" {
            session_update(
                &shared,
                json!({"sessionUpdate":"tool_call","toolCallId":"cmd","kind":"execute",
                "title":"Run command?","rawInput":{"CommandLine":"other"},"status":"pending"}),
            );
        }
        let (responder, _answers) =
            test_responder("session/request_permission", params.clone()).await;
        shared.on_permission(params, responder);
        assert!(
            drain(&mut rx)
                .iter()
                .any(|e| matches!(e, EngineEvent::RequestOpened { .. })),
            "{case}"
        );
    }
}

#[tokio::test]
async fn agy_child_shell_approval_checks_the_same_sessions_raw_update() {
    for previous in ["pwd", "other", "replaced"] {
        let (shared, mut rx) = antigravity_steering_shared();
        shared.state.lock().unwrap().turn = Some(antigravity_turn(&shared));
        shared.policy.lock().unwrap().runtime_mode = goat2_contracts::RuntimeMode::Auto;
        for (session, command) in [("sess-1", "pwd"), ("child-1", previous)] {
            shared.on_notification(
                "session/update",
                json!({"sessionId":session,"update":{
                "sessionUpdate":"tool_call","toolCallId":"cmd","kind":"execute",
                "title":"Run command?","rawInput":{"CommandLine":command},"status":"pending"}}),
            );
        }
        if previous == "replaced" {
            shared.on_notification("session/update", json!({"sessionId":"child-1","update":{
                "sessionUpdate":"tool_call_update","toolCallId":"cmd","rawInput":{"CommandLine":"pwd"}}}));
        }
        let params = json!({"sessionId":"child-1",
            "toolCall":{"toolCallId":"cmd","title":"Run command?","kind":"execute",
                "rawInput":{"CommandLine":"pwd"}},
            "options":[{"optionId":"once","kind":"allow_once","name":"Once"},
                {"optionId":"deny","kind":"reject_once","name":"Deny"}]});
        let (responder, mut answers) =
            test_responder("session/request_permission", params.clone()).await;
        shared.on_permission(params, responder);
        let events = drain(&mut rx);
        match previous {
            "pwd" => {
                let line = tokio::time::timeout(
                    Duration::from_secs(5),
                    futures::StreamExt::next(&mut answers),
                )
                .await
                .expect("permission response")
                .expect("response line");
                assert!(line.contains("\"once\""), "{previous}: {line}");
                assert!(
                    !events
                        .iter()
                        .any(|e| matches!(e, EngineEvent::RequestOpened { .. })),
                    "{previous}"
                );
            }
            "other" => {
                // Live contradiction between latest recorded update ("other") and permission ("pwd").
                let line = tokio::time::timeout(
                    Duration::from_secs(5),
                    futures::StreamExt::next(&mut answers),
                )
                .await
                .expect("permission response")
                .expect("response line");
                assert!(line.contains("\"deny\""), "{previous}: {line}");
                let refused = events.iter().any(|e| match e {
                    EngineEvent::ItemCompleted { item, .. } => match &item.body {
                        TurnItemBody::SystemNotice { message, .. } => {
                            message.starts_with("GOAT refused a tool approval")
                        }
                        _ => false,
                    },
                    _ => false,
                });
                assert!(refused, "{previous}: expected refusal notice in {events:?}");
            }
            _ => {
                // "replaced": pre-approval update replaced "replaced" with "pwd", so auto_shell
                // still denies auto-allow (`input_changed`) and opens an approval card for "pwd".
                assert!(
                    events
                        .iter()
                        .any(|e| matches!(e, EngineEvent::RequestOpened { .. })),
                    "{previous}: expected RequestOpened in {events:?}"
                );
            }
        }
    }
}
