use super::*;

#[test]
fn usage_update_does_not_bump_deferred_finalize_generation() {
    let (shared, _rx) = test_shared();
    {
        let mut state = shared.state.lock().expect("state");
        let (settled_tx, _) = tokio::sync::watch::channel(false);
        state.turn = Some(ActiveTurn {
            turn_id: "turn-1".into(),
            continuation: false,
            projector: TurnProjector::new(
                ThreadId::new("t-1"),
                "antigravity",
                "sess-1",
                "turn-1",
                1,
            ),
            prompt_seq: 1,
            interrupted: false,
            settled_tx,
            resend: Default::default(),
            work_accepted: true,
            prompt_settled: Some(Ok(json!({"stopReason": "end_turn"}))),
            finalize_generation: 7,
            last_deferred_update: std::time::Instant::now(),
            background_hold_armed: false,
            preserve_runtime: false,
            outgoing_prompt: None,
            consumed_prompt_message_id: None,
            consumed_prompt_without_id: false,
            schedule_tool_calls: HashSet::new(),
            schedule_settle_ready: false,
            background_command_tasks: HashSet::new(),
            unnamed_background_command_tasks: HashSet::new(),
            processed_task_kills: HashSet::new(),
            background_only_deferral: false,
            idle_generation: 0,
            idle_timer: None,
            transcript_baseline: None,
            transcript_settle_armed: false,
            transcript_generation: 0,
            transcript_timer: None,
            token_usage_emitted: false,
            pending_token_usage: None,
            prompt_aborts: Vec::new(),
            in_flight_prompts: BTreeSet::new(),
            active_prompts: BTreeSet::new(),
            succeeded_prompts: HashSet::new(),
            prompt_rpc_ids: HashMap::new(),
            steered_inputs: Vec::new(),
            permission_decline: None,
            last_message_id: None,
            steps: SteerSteps::default(),
        });
    }
    let active = shared.on_session_update(&json!({
        "sessionId": "sess-1",
        "update": {"sessionUpdate": "usage_update", "used": 1200, "size": 1_000_000}
    }));
    assert!(!active);
    let gen_after_usage = shared
        .state
        .lock()
        .expect("state")
        .turn
        .as_ref()
        .expect("turn")
        .finalize_generation;
    assert_eq!(
        gen_after_usage, 7,
        "non-activity usage_update must not invalidate pending deferred finalize timer"
    );
}

#[tokio::test]
async fn usage_notification_does_not_rearm_deferred_finalize() {
    let (shared, _rx) = test_shared();
    let mut turn = active_turn(1, "hello");
    turn.prompt_settled = Some(Ok(json!({"stopReason": "end_turn"})));
    shared.state.lock().expect("state").turn = Some(turn);
    shared.rearm_deferred_finalize();
    let generation = shared
        .state
        .lock()
        .expect("state")
        .turn
        .as_ref()
        .unwrap()
        .finalize_generation;
    shared.on_notification(
        "session/update",
        json!({
            "sessionId": "sess-1",
            "update": {"sessionUpdate": "usage_update", "used": 1200, "size": 1000000}
        }),
    );
    let state = shared.state.lock().expect("state");
    assert_eq!(state.context_size, Some(1000000));
    assert_eq!(
        state.turn.as_ref().unwrap().finalize_generation,
        generation,
        "usage must not postpone a settled turn"
    );
}

#[tokio::test]
async fn fail_process_marks_closing_before_emitting_turn_finished() {
    let (shared, mut rx) = test_shared();
    shared.state.lock().expect("state").turn = Some(active_turn(1, "hello"));
    assert!(!shared.closing.load(Ordering::SeqCst));
    // Calling settle_with_closing(..., true) without terminate() proves closing is flipped
    // under the state lock before TurnFinished is emitted.
    assert!(shared.settle_with_closing("turn-1", 1, Err("boom".into()), true));
    assert!(
        shared.closing.load(Ordering::SeqCst),
        "closing must be set before TurnFinished is emitted on restart/teardown settle"
    );
    let saw_finished = std::iter::from_fn(|| rx.try_recv().ok())
        .any(|e| matches!(e, EngineEvent::TurnFinished { .. }));
    assert!(saw_finished);

    // Rejected steer that rolls back to an earlier active prompt must NOT mark closing.
    let (shared2, _rx2) = test_shared();
    let mut turn2 = active_turn(1, "hello");
    turn2.active_prompts.insert(1);
    turn2.prompt_seq = 2;
    turn2.active_prompts.insert(2);
    shared2.state.lock().expect("state").turn = Some(turn2);
    assert!(!shared2.settle_with_closing("turn-1", 2, Err("busy".into()), true));
    assert!(
        !shared2.closing.load(Ordering::SeqCst),
        "rolled-back rejected steer must not mark session closing"
    );
}

#[tokio::test]
async fn unhandled_ext_notification_does_not_rearm_deferred_finalize() {
    let (shared, _rx) = test_shared();
    let mut turn = active_turn(1, "hello");
    turn.prompt_settled = Some(Ok(json!({"stopReason": "end_turn"})));
    shared.state.lock().expect("state").turn = Some(turn);
    shared.rearm_deferred_finalize();
    let generation = shared
        .state
        .lock()
        .expect("state")
        .turn
        .as_ref()
        .unwrap()
        .finalize_generation;
    shared.on_notification("vendor/unhandled_ping", json!({"ok": true}));
    let after = shared
        .state
        .lock()
        .expect("state")
        .turn
        .as_ref()
        .unwrap()
        .finalize_generation;
    assert_eq!(
        after, generation,
        "unhandled ext_notification with zero events must not postpone deferred finalize"
    );
}

#[tokio::test]
async fn has_pending_background_work_includes_running_carryover_subagents() {
    let (shared, _rx) = test_shared();
    let session = AcpSession {
        shared: Arc::clone(&shared),
    };
    assert!(!session.has_pending_background_work());
    {
        let mut state = shared.state.lock().expect("state");
        let mut out = Vec::new();
        let mut turn = active_turn(1, "hello");
        let mut turn_ref = Some(crate::subagents::TurnRef {
            turn_id: "turn-1",
            projector: &mut turn.projector,
        });
        state.subagents.root_tool(
            shared.flavor.as_ref(),
            false,
            &json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "call-bg-sub",
                "name": "task",
                "title": "Background subagent",
                "status": "in_progress",
                "rawInput": {"description": "run task", "subagent_type": "explore"}
            }),
            &mut turn_ref,
            &mut out,
        );
    }
    assert!(
        session.has_pending_background_work(),
        "running subagent with state.turn == None must prevent host idle eviction"
    );
}

#[test]
fn generic_acp_v2_subagent_events_handle_null_state_and_direction_guards() {
    use crate::registry::agents::claude::extract_claude_subagent_session_event;
    // 1) session_message sent BY child itself must be ignored (direction guard).
    let self_sent = json!({
        "sessionId": "child-1",
        "update": {
            "sessionUpdate": "session_message",
            "messageId": "m-1",
            "senderSessionId": "child-1",
            "content": [{"type": "text", "text": "outbound reply"}]
        }
    });
    assert!(
        extract_claude_subagent_session_event(&self_sent).is_none(),
        "outbound session_message from child must be ignored"
    );

    // 2) session_message addressed to another recipient must be ignored.
    let wrong_recipient = json!({
        "sessionId": "child-1",
        "update": {
            "sessionUpdate": "session_message",
            "messageId": "m-2",
            "senderSessionId": "root",
            "recipientSessionId": "child-2",
            "content": [{"type": "text", "text": "for sibling"}]
        }
    });
    assert!(
        extract_claude_subagent_session_event(&wrong_recipient).is_none(),
        "session_message addressed to another session must be ignored"
    );

    // 3) subagent_update with omitted/null state and title must still parse (not return None).
    let title_only = json!({
        "sessionId": "root",
        "update": {
            "sessionUpdate": "subagent_update",
            "sessionId": "child-1",
            "title": "Analyzing module",
            "state": null
        }
    });
    assert!(
        extract_claude_subagent_session_event(&title_only).is_some(),
        "subagent_update with null state and title should be accepted"
    );
}

#[test]
fn prompt_rpc_error_preserves_structured_data_and_redacts_secrets_and_provider_tokens() {
    let msg = shared_prompt::format_prompt_rpc_error(
        "Request failed with Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig and sk-providerSecret123456",
        Some(&json!({
            "details": "context limit exceeded for token=secret-tok-999 x-api-key: raw-key-abc123"
        })),
        &["secret-tok-999".into()],
    );
    assert!(msg.contains("context limit exceeded"), "{msg}");
    assert!(!msg.contains("secret-tok-999"), "{msg}");
    assert!(!msg.contains("eyJhbGciOiJIUzI1NiJ9"), "{msg}");
    assert!(!msg.contains("sk-providerSecret123456"), "{msg}");
    assert!(!msg.contains("raw-key-abc123"), "{msg}");
}

#[test]
fn generic_acp_rejects_oversized_empty_and_invalid_media_even_with_prompt_text() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_audio = dir.path().join("empty.wav");
    std::fs::write(&empty_audio, b"").expect("write empty");
    let bad_pdf = dir.path().join("broken.pdf");
    std::fs::write(&bad_pdf, b"not-a-pdf-header").expect("write bad pdf");
    let huge_audio = dir.path().join("huge.mp3");
    let file = std::fs::File::create(&huge_audio).expect("create huge");
    file.set_len(21 * 1024 * 1024).expect("set_len");

    let init = InitializeInfo {
        prompt_image: true,
        prompt_audio: true,
        prompt_embedded_context: true,
        ..Default::default()
    };
    let inputs_with = |id: &str, name: &str, mime: &str| {
        vec![EngineInput {
            input_id: InputId::from("in-1"),
            kind: goat2_engine_api::EngineInputKind::Prompt,
            text: "Please inspect this attachment".into(),
            authored_text: None,
            authored_range: None,
            source_range: None,
            native_skills: None,
            attachments: vec![goat2_contracts::ChatAttachment {
                id: id.into(),
                kind: goat2_contracts::ChatAttachmentType::File,
                name: name.into(),
                mime_type: mime.into(),
                size_bytes: 128,
                blob: None,
                duration_ms: None,
                width: None,
                height: None,
            }],
        }]
    };
    let make_shared = |path: PathBuf| {
        test_shared_with(
            Some(Arc::new(move |_, _| Some(path.clone()))),
            Some(init.clone()),
        )
        .0
    };

    let clip = dir.path().join("input");
    let render = |mime: &str| {
        make_shared(clip.clone())
            .prompt_blocks(&inputs_with("audio", "voice.wav", mime), None)
            .map(|(blocks, _)| serde_json::to_value(blocks).unwrap())
    };
    std::fs::write(&clip, b"plain text").unwrap();
    assert_eq!(
        render("audio/wav").unwrap_err(),
        "Attachment 'voice.wav' is not a valid audio file."
    );
    assert_eq!(
        render(" Audio/Vendor ; codecs=x").unwrap()[1]["mimeType"],
        "audio/vendor"
    );
    assert!(render("application/octet-stream").unwrap()[1].is_null());
    std::fs::write(&clip, b"RIFF1234WAVE").unwrap();
    for mime in ["audio/x-wav", "application/octet-stream"] {
        let blocks = render(mime).unwrap();
        assert_eq!(blocks[1]["type"], "audio");
        assert_eq!(blocks[1]["mimeType"], "audio/wav");
    }
    for path in [&empty_audio, &huge_audio] {
        let blocks = make_shared(path.clone())
            .prompt_blocks(
                &inputs_with("a", "voice.wav", "application/octet-stream"),
                None,
            )
            .unwrap();
        assert_eq!(blocks.0.len(), 1);
    }
    let empty_err = make_shared(empty_audio)
        .prompt_blocks(&inputs_with("a-empty", "empty.wav", "audio/wav"), None)
        .expect_err("empty audio attachment must fail instead of silently dropping");
    assert!(empty_err.contains("empty.wav"), "{empty_err}");

    let pdf_err = make_shared(bad_pdf)
        .prompt_blocks(&inputs_with("a-pdf", "broken.pdf", "application/pdf"), None)
        .expect_err("invalid PDF attachment must fail instead of silently dropping");
    assert!(pdf_err.contains("broken.pdf"), "{pdf_err}");

    let huge_err = make_shared(huge_audio)
        .prompt_blocks(&inputs_with("a-huge", "huge.mp3", "audio/mpeg"), None)
        .expect_err("oversized audio attachment must fail instead of silently dropping");
    assert!(huge_err.contains("huge.mp3"), "{huge_err}");

    // Opportunistic extension-inferred audio must never crowd out a strict declared attachment.
    let big_inferred_wav = dir.path().join("big-inferred.wav");
    std::fs::write(&big_inferred_wav, b"RIFF1234WAVE").expect("write inferred wav");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&big_inferred_wav)
        .unwrap()
        .set_len(20 * 1024 * 1024)
        .unwrap();
    let strict_pdf = dir.path().join("strict.pdf");
    std::fs::write(&strict_pdf, b"%PDF-1.7\n").expect("write strict pdf");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&strict_pdf)
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();
    let wav_path = big_inferred_wav.clone();
    let pdf_path = strict_pdf.clone();
    let mixed_shared = test_shared_with(
        Some(Arc::new(move |_, a| match a.id.as_str() {
            "a-wav" => Some(wav_path.clone()),
            "a-pdf" => Some(pdf_path.clone()),
            _ => None,
        })),
        Some(init),
    )
    .0;
    let mixed_inputs = vec![EngineInput {
        input_id: InputId::from("in-mixed"),
        kind: goat2_engine_api::EngineInputKind::Prompt,
        text: "Review both".into(),
        authored_text: None,
        authored_range: None,
        source_range: None,
        native_skills: None,
        attachments: vec![
            goat2_contracts::ChatAttachment {
                id: "a-wav".into(),
                kind: goat2_contracts::ChatAttachmentType::File,
                name: "big-inferred.wav".into(),
                mime_type: "application/octet-stream".into(),
                size_bytes: 20 * 1024 * 1024,
                blob: None,
                duration_ms: None,
                width: None,
                height: None,
            },
            goat2_contracts::ChatAttachment {
                id: "a-pdf".into(),
                kind: goat2_contracts::ChatAttachmentType::File,
                name: "strict.pdf".into(),
                mime_type: "application/pdf".into(),
                size_bytes: 11 * 1024 * 1024,
                blob: None,
                duration_ms: None,
                width: None,
                height: None,
            },
        ],
    }];
    let (mixed_blocks, _) = mixed_shared
        .prompt_blocks(&mixed_inputs, None)
        .expect("inferred audio must yield budget to strict PDF");
    let mixed_json = serde_json::to_value(mixed_blocks).unwrap();
    assert_eq!(mixed_json.as_array().unwrap().len(), 2);
    assert_eq!(mixed_json[1]["type"], "resource");
    assert_eq!(mixed_json[1]["resource"]["mimeType"], "application/pdf");
}

#[test]
fn text_generation_declines_legacy_elicitation_with_action_envelope() {
    use crate::engine::shared_requests::text_generation_request_reply;
    assert_eq!(
        text_generation_request_reply("session/elicitation"),
        Some(json!({ "action": { "action": "decline" } }))
    );
    assert_eq!(
        text_generation_request_reply("_session/elicitation"),
        Some(json!({ "action": { "action": "decline" } }))
    );
    assert_eq!(
        text_generation_request_reply("elicitation/create"),
        Some(json!({ "action": "decline" }))
    );
    assert_eq!(
        text_generation_request_reply("session/request_permission"),
        Some(json!({ "outcome": { "outcome": "cancelled" } }))
    );
}
