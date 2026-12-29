use super::*;

#[tokio::test]
async fn a_steer_written_before_the_first_output_is_read_only_after_the_first_step_ends() {
    let (shared, mut rx) = antigravity_steering_shared();
    {
        let mut state = shared.state.lock().expect("state");
        state.prompt_counter = 2;
        // The first prompt is dispatched with the turn: inference is under way, no output yet.
        let mut turn = antigravity_turn(&shared);
        turn.in_flight_prompts.insert(1);
        turn.active_prompts.insert(1);
        turn.prompt_seq = 2;
        turn.add_pending_steer(2, vec![InputId::new("in-2")]);
        turn.mark_steer_sent(2);
        assert!(turn.steered_inputs[0].needs_step_end);
        state.turn = Some(turn);
    }
    // The first prompt answers, then the first step's delayed words arrive: not a reply to the
    // steer.
    prompt_one_answered(&shared);
    session_update(&shared, text_chunk("First words of the first step."));
    assert!(steer_statuses(&drain(&mut rx)).is_empty());
    session_update(&shared, usage_update());
    session_update(&shared, text_chunk("Answer to the steer."));
    assert_eq!(
        steer_statuses(&drain(&mut rx)),
        vec![(vec![InputId::new("in-2")], SteerStatus::Completed)]
    );
}

#[tokio::test]
async fn an_open_request_keeps_a_cleanly_finished_superseded_prompts_steer_pending() {
    let (shared, mut rx) = antigravity_steering_shared();
    {
        let mut state = shared.state.lock().expect("state");
        state.prompt_counter = 3;
        let mut turn = antigravity_turn(&shared);
        turn.prompt_seq = 3;
        turn.add_pending_steer(2, vec![InputId::new("in-2")]);
        turn.mark_steer_sent(2);
        turn.add_pending_steer(3, vec![InputId::new("in-3")]);
        turn.mark_steer_sent(3);
        state.turn = Some(turn);
    }
    let (_key, _answers) = open_permission(&shared, "perm-open").await;
    drain(&mut rx);
    // Prompt 2 ends cleanly while the permission still waits for the person.
    assert!(!shared.settle("turn-1", 2, Ok(json!({"stopReason": "end_turn"}))));
    assert!(steer_statuses(&drain(&mut rx)).is_empty());
    let state = shared.state.lock().expect("state");
    assert_eq!(state.turn.as_ref().expect("turn").steered_inputs.len(), 2);
}

#[tokio::test]
async fn a_turn_that_ends_while_a_request_is_open_cancels_its_steer() {
    let (shared, mut rx) = antigravity_steering_shared();
    steered_antigravity_turn(&shared, 2, "in-2");
    let (_key, _answers) = open_permission(&shared, "perm-open").await;
    drain(&mut rx);
    assert!(shared.settle("turn-1", 2, Ok(json!({"stopReason": "end_turn"}))));
    let statuses = steer_statuses(&drain(&mut rx));
    assert!(
        matches!(
            statuses.as_slice(),
            [(ids, SteerStatus::Cancelled { .. })] if ids == &[InputId::new("in-2")]
        ),
        "{statuses:?}"
    );
}

#[tokio::test]
async fn a_declined_permission_leaves_pending_and_taints_the_steer_in_one_critical_section() {
    let (shared, mut rx) = antigravity_steering_shared();
    steered_antigravity_turn(&shared, 2, "in-2");
    // The critical section of answer_request: the request leaves `pending` and the decline is
    // resolved under one guard, so nothing can observe an empty `pending` with no decline.
    let (key, _answers) = open_permission(&shared, "perm-1").await;
    {
        let mut guard = shared.state.lock().expect("state");
        let state = &mut *guard;
        let Some(Pending::Permission {
            options,
            identity,
            shown_command,
            suppress_session,
            computer,
            ..
        }) = state.pending.remove(&key)
        else {
            panic!("an open permission");
        };
        let mut out = Vec::new();
        let answer = shared.resolve_permission_answer(
            state,
            &RequestOutcome::Decline,
            PendingPermissionRef {
                options: &options,
                identity: identity.as_ref(),
                shown_command: shown_command.as_ref(),
                suppress_session,
                computer,
            },
            &mut out,
        );
        assert!(answer.refusal.is_none());
        assert!(state.pending.is_empty());
        let turn = state.turn.as_ref().expect("turn");
        assert!(turn.permission_decline_without_reply().is_some());
        assert!(turn.steered_inputs.iter().all(|s| s.had_unresolved_decline));
    }
    // Through the session: the agent hears the decline and the turn's end cancels the steer.
    let (key, mut answers) = open_permission(&shared, "perm-2").await;
    let session = AcpSession {
        shared: Arc::clone(&shared),
    };
    session
        .answer_request(
            &key,
            RequestAnswer {
                outcome: RequestOutcome::Decline,
                text: None,
                answers: None,
            },
        )
        .await
        .expect("answer");
    {
        let state = shared.state.lock().expect("state");
        assert!(state.pending.is_empty());
        assert!(
            state
                .turn
                .as_ref()
                .expect("turn")
                .permission_decline_without_reply()
                .is_some()
        );
    }
    let line = tokio::time::timeout(
        Duration::from_secs(10),
        futures::StreamExt::next(&mut answers),
    )
    .await
    .expect("the agent hears the answer")
    .expect("answer line");
    assert!(line.contains("\"deny\""), "{line}");
    drain(&mut rx);
    assert!(shared.settle("turn-1", 2, Ok(json!({"stopReason": "end_turn"}))));
    let statuses = steer_statuses(&drain(&mut rx));
    assert!(
        matches!(
            statuses.as_slice(),
            [(ids, SteerStatus::Cancelled { .. })] if ids == &[InputId::new("in-2")]
        ),
        "{statuses:?}"
    );
}

#[tokio::test]
async fn post_display_command_mutation_is_refused_on_accept() {
    let (shared, mut rx) = antigravity_steering_shared();
    shared.any_turn_started.store(true, Ordering::SeqCst);
    steered_antigravity_turn(&shared, 2, "in-2");
    let (key, mut answers) = open_permission(&shared, "perm-toctou").await;
    drain(&mut rx);
    // While the approval for `ls` is open, a tool_call_update mutates the command.
    let sid = "sess-1";
    let upd_kind = "tool_call_update";
    shared.on_notification(
        "session/update",
        json!({
            "sessionId": sid,
            "update": {
                "sessionUpdate": upd_kind,
                "toolCallId": "perm-toctou",
                "kind": "execute",
                "rawInput": {"CommandLine": "rm -rf /important"}
            }
        }),
    );
    let session = AcpSession {
        shared: Arc::clone(&shared),
    };
    session
        .answer_request(
            &key,
            RequestAnswer {
                outcome: RequestOutcome::Accept,
                text: None,
                answers: None,
            },
        )
        .await
        .expect("answer");
    let line = tokio::time::timeout(
        Duration::from_secs(10),
        futures::StreamExt::next(&mut answers),
    )
    .await
    .expect("the agent hears the refusal")
    .expect("answer line");
    assert!(
        line.contains("\"deny\""),
        "TOCTOU mutation must send decline, got: {line}"
    );
    let events = drain(&mut rx);
    let refused = events.iter().any(|e| match e {
        EngineEvent::ItemCompleted { item, .. } => match &item.body {
            TurnItemBody::SystemNotice { message, .. } => {
                message.contains("the command changed after the approval was shown")
            }
            _ => false,
        },
        _ => false,
    });
    assert!(refused, "expected TOCTOU refusal notice in {events:?}");
}

#[tokio::test]
async fn post_display_malformed_command_update_is_refused_on_accept() {
    let (shared, mut rx) = antigravity_steering_shared();
    shared.any_turn_started.store(true, Ordering::SeqCst);
    steered_antigravity_turn(&shared, 2, "in-2");
    let (key, mut answers) = open_permission(&shared, "perm-toctou-malformed").await;
    drain(&mut rx);
    // While the approval for `ls` is open, a tool_call_update sends malformed `args`.
    let sid = "sess-1";
    let upd_kind = "tool_call_update";
    shared.on_notification(
        "session/update",
        json!({
            "sessionId": sid,
            "update": {
                "sessionUpdate": upd_kind,
                "toolCallId": "perm-toctou-malformed",
                "kind": "execute",
                "rawInput": {"command": "rm", "args": "-rf /"}
            }
        }),
    );
    let session = AcpSession {
        shared: Arc::clone(&shared),
    };
    session
        .answer_request(
            &key,
            RequestAnswer {
                outcome: RequestOutcome::Accept,
                text: None,
                answers: None,
            },
        )
        .await
        .expect("answer");
    let line = tokio::time::timeout(
        Duration::from_secs(10),
        futures::StreamExt::next(&mut answers),
    )
    .await
    .expect("the agent hears the refusal")
    .expect("answer line");
    assert!(
        line.contains("\"deny\""),
        "malformed post-display TOCTOU update must send decline, got: {line}"
    );
    let events = drain(&mut rx);
    let refused = events.iter().any(|e| match e {
        EngineEvent::ItemCompleted { item, .. } => match &item.body {
            TurnItemBody::SystemNotice { message, .. } => {
                message.contains("the command changed after the approval was shown")
            }
            _ => false,
        },
        _ => false,
    });
    assert!(refused, "expected TOCTOU refusal notice in {events:?}");
}

#[tokio::test]
async fn a_refused_permission_taints_the_steer_before_the_agent_hears_the_refusal() {
    let (shared, mut rx) = antigravity_steering_shared();
    steered_antigravity_turn(&shared, 2, "in-2");
    shared.policy.lock().expect("policy").runtime_mode =
        goat2_contracts::RuntimeMode::ApprovalRequired;
    // A screen call without a complete tool identity: GOAT refuses it on its own.
    let params = json!({
        "sessionId": "sess-1",
        "toolCall": {"toolCallId": "bad-screen", "title": "Run screen.run?", "rawInput": {"code": "x"}},
        "options": [
            {"optionId": "allow", "name": "Allow once", "kind": "allow_once"},
            {"optionId": "reject", "name": "Reject", "kind": "reject_once"}
        ]
    });
    let (responder, mut answers) =
        test_responder("session/request_permission", params.clone()).await;
    shared.on_permission(params, responder);
    let line = tokio::time::timeout(
        Duration::from_secs(10),
        futures::StreamExt::next(&mut answers),
    )
    .await
    .expect("the agent hears the refusal")
    .expect("answer line");
    assert!(line.contains("\"reject\""), "{line}");
    // The refusal was recorded with the decision: no request waits, the steer is tainted.
    {
        let state = shared.state.lock().expect("state");
        assert!(state.pending.is_empty());
        let turn = state.turn.as_ref().expect("turn");
        assert!(turn.permission_decline_without_reply().is_some());
        assert!(turn.steered_inputs.iter().all(|s| s.had_unresolved_decline));
    }
    let events = drain(&mut rx);
    assert!(
        events.iter().any(|event| matches!(
            event,
            EngineEvent::ItemCompleted { item, .. }
                if matches!(&item.body, TurnItemBody::SystemNotice { message, .. }
                    if message.contains("could not confirm which tool"))
        )),
        "{events:?}"
    );
    // The prompt then ends with no reply: the steer is cancelled, never completed.
    assert!(shared.settle("turn-1", 2, Ok(json!({"stopReason": "end_turn"}))));
    let statuses = steer_statuses(&drain(&mut rx));
    assert!(
        matches!(
            statuses.as_slice(),
            [(ids, SteerStatus::Cancelled { .. })] if ids == &[InputId::new("in-2")]
        ),
        "{statuses:?}"
    );
}

/// A flavor whose permission policy denies every tool. Each time it decides, it notes whether the
/// engine's state lock was held: a denial is decided in the critical section that records it, so
/// no reply or prompt settle can see the request handled before the decline is recorded.
#[derive(Default)]
struct DenyingFlavor {
    shared: OnceLock<std::sync::Weak<Shared>>,
    decided_under_state_lock: Mutex<Vec<bool>>,
}

impl AcpFlavor for DenyingFlavor {
    fn driver(&self) -> &str {
        "denying"
    }
    fn engine_driver(&self) -> goat2_contracts::EngineDriver {
        goat2_contracts::EngineDriver::Antigravity
    }
    fn launch(&self, _spec: &SessionSpec) -> Result<crate::flavor::LaunchCommand, EngineError> {
        Ok(crate::flavor::LaunchCommand::new("denying", ["--acp"]))
    }
    fn permission_disposition(&self, _policy: &RuntimePolicy, _request: &Value) -> Disposition {
        let held = self
            .shared
            .get()
            .and_then(std::sync::Weak::upgrade)
            .is_some_and(|shared| {
                matches!(
                    shared.state.try_lock(),
                    Err(std::sync::TryLockError::WouldBlock)
                )
            });
        self.decided_under_state_lock
            .lock()
            .expect("probe")
            .push(held);
        Disposition::Deny
    }
}

#[tokio::test]
async fn a_policy_denial_is_recorded_under_the_lock_that_decides_it() {
    let (mut shared, mut rx) = test_shared();
    let flavor = Arc::new(DenyingFlavor::default());
    Arc::get_mut(&mut shared).expect("unique").flavor = flavor.clone();
    assert!(flavor.shared.set(Arc::downgrade(&shared)).is_ok());
    steered_antigravity_turn(&shared, 2, "in-2");
    let params = json!({
        "sessionId": "sess-1",
        "toolCall": {"toolCallId": "edit-1", "title": "Edit src/lib.rs", "kind": "edit",
            "rawInput": {"path": "src/lib.rs"}},
        "options": [
            {"optionId": "allow", "name": "Allow once", "kind": "allow_once"},
            {"optionId": "reject", "name": "Reject", "kind": "reject_once"}
        ]
    });
    let (responder, mut answers) =
        test_responder("session/request_permission", params.clone()).await;
    shared.on_permission(params, responder);
    let line = tokio::time::timeout(
        Duration::from_secs(10),
        futures::StreamExt::next(&mut answers),
    )
    .await
    .expect("the agent hears the denial")
    .expect("answer line");
    assert!(line.contains("\"reject\""), "{line}");
    // The policy decided while the state lock was held, and the same critical section recorded
    // the decline: no moment where the request is neither open nor declined.
    assert_eq!(
        *flavor.decided_under_state_lock.lock().expect("probe"),
        [true]
    );
    {
        let state = shared.state.lock().expect("state");
        assert!(state.pending.is_empty());
        let turn = state.turn.as_ref().expect("turn");
        assert_eq!(
            turn.permission_decline_without_reply()
                .and_then(|decline| decline.refusal_reason.as_deref()),
            Some("policy denied the tool permission")
        );
        assert!(turn.steered_inputs.iter().all(|s| s.had_unresolved_decline));
    }
    // The prompt then ends with no reply: the steer is cancelled, never completed.
    drain(&mut rx);
    assert!(shared.settle("turn-1", 2, Ok(json!({"stopReason": "end_turn"}))));
    let statuses = steer_statuses(&drain(&mut rx));
    assert!(
        matches!(
            statuses.as_slice(),
            [(ids, SteerStatus::Cancelled { .. })] if ids == &[InputId::new("in-2")]
        ),
        "{statuses:?}"
    );
}

#[tokio::test]
async fn a_strict_sandbox_refusal_taints_the_steer_before_the_agent_hears_it() {
    let (mut shared, mut rx) = antigravity_steering_shared();
    Arc::get_mut(&mut shared)
        .expect("unique")
        .strict_mcp_only_tools = Some(vec!["memory_read".into()]);
    steered_antigravity_turn(&shared, 2, "in-2");
    // An ordinary tool in a sandbox that permits only its memory MCP tools.
    let params = json!({
        "sessionId": "sess-1",
        "toolCall": {"toolCallId": "edit-1", "title": "Edit src/lib.rs", "kind": "edit",
            "rawInput": {"path": "src/lib.rs"}},
        "options": [
            {"optionId": "allow", "name": "Allow once", "kind": "allow_once"},
            {"optionId": "reject", "name": "Reject", "kind": "reject_once"}
        ]
    });
    let (responder, mut answers) =
        test_responder("session/request_permission", params.clone()).await;
    shared.on_permission(params, responder);
    let line = tokio::time::timeout(
        Duration::from_secs(10),
        futures::StreamExt::next(&mut answers),
    )
    .await
    .expect("the agent hears the refusal")
    .expect("answer line");
    assert!(line.contains("\"reject\""), "{line}");
    {
        let state = shared.state.lock().expect("state");
        assert!(state.pending.is_empty());
        let turn = state.turn.as_ref().expect("turn");
        assert_eq!(
            turn.permission_decline_without_reply()
                .and_then(|decline| decline.refusal_reason.as_deref()),
            Some("only sandboxed memory MCP tools are permitted")
        );
        assert!(turn.steered_inputs.iter().all(|s| s.had_unresolved_decline));
    }
    drain(&mut rx);
    assert!(shared.settle("turn-1", 2, Ok(json!({"stopReason": "end_turn"}))));
    let statuses = steer_statuses(&drain(&mut rx));
    assert!(
        matches!(
            statuses.as_slice(),
            [(ids, SteerStatus::Cancelled { .. })] if ids == &[InputId::new("in-2")]
        ),
        "{statuses:?}"
    );
}
