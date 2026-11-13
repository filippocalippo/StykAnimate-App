use super::*;

fn parsed(text: &str) -> Value {
    styk_doc::json::parse(text.as_bytes()).unwrap()
}
fn session() -> Session {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/edit/startup-sheet.reference.json");
    let reference = styk_doc::json::parse(&std::fs::read(path).unwrap()).unwrap();
    let first = reference.get("steps").unwrap().item(0).unwrap();
    let mut session = Session::start(
        parsed(first.get("document").unwrap().as_str().unwrap()),
        first
            .get("state")
            .map(styk_doc::json::to_string)
            .unwrap()
            .as_str(),
    )
    .unwrap();
    session.editor.set_view(
        9.0,
        0,
        Selection {
            uid: Some(1),
            uids: vec![1],
            joint: 0,
        },
    );
    session.set_auto_key(true);
    session.editor.audio_ripple = true;
    session.editor.set_layer_focus_lock(Some(&["scene".into()]));
    session
}
fn check_view(session: &Session, tick: f64) {
    assert_eq!(
        session.view().tick,
        tick,
        "draws must not reset the playhead"
    );
    assert_eq!(session.view().selection.uid, Some(1));
    assert_eq!(session.view().selection.uids, [1]);
    assert_eq!(session.view().selection.joint, 0);
    assert!(session.editor.auto_key, "draws must not turn off auto-key");
    assert!(session.editor.audio_ripple);
    assert!(
        session
            .editor
            .focus_lock
            .as_ref()
            .is_some_and(|f| f.holds("camera") && !f.holds("scene"))
    );
}

#[test]
fn native_vfx_draws_preserve_view_and_reach_each_creation_and_key_call() {
    let mut session = session();
    let draws = parsed(
        r#"{"draws":[["uuid","12345678-1234-4567-89ab-123456789001"],["uuid","12345678-1234-4567-89ab-123456789002"],["random",0]],"drawPool":false,"outerDepth":0}"#,
    );
    let answer = session.call_native(
        "addVfxClip",
        &[
            parsed(r#"{"kind":"scene"}"#),
            Value::str("particles"),
            Value::Null,
        ],
        &draws,
    );
    assert!(answer.result.is_ok(), "{:?}", answer.result);
    check_view(&session, 9.0);
    let clip = session
        .report()
        .path(&["_styk", "vfxClips", "clips"])
        .unwrap()
        .item(0)
        .unwrap();
    assert_eq!(
        clip.get("id"),
        Some(&Value::str("12345678-1234-4567-89ab-123456789001"))
    );
    assert_eq!(clip.get("start"), Some(&Value::Num(9.0)));
    assert_eq!(
        clip.get("effects")
            .unwrap()
            .item(0)
            .unwrap()
            .path(&["params", "seed"]),
        Some(&Value::Num(1.0)),
        "creation does not reroll an equal seed"
    );
    session
        .editor
        .set_view(12.0, 0, session.view().selection.clone());
    let empty = parsed(r#"{"draws":[],"drawPool":false}"#);
    let args = [
        clip.get("id").unwrap().clone(),
        Value::str("12345678-1234-4567-89ab-123456789002"),
        parsed(r#"{"seed":2}"#),
    ];
    assert!(
        session
            .call_native("setVfxClipParameters", &args, &empty)
            .result
            .is_ok()
    );
    check_view(&session, 12.0);
    let clip = session
        .report()
        .path(&["_styk", "vfxClips", "clips"])
        .unwrap()
        .item(0)
        .unwrap();
    let keys = clip
        .get("keys")
        .unwrap()
        .get("vfx1:particles:12345678-1234-4567-89ab-123456789002:seed")
        .unwrap();
    assert_eq!(keys.item(0).unwrap().get("tick"), Some(&Value::Num(3.0)));
    let undo = session.history_marks().undo;
    assert_eq!(
        session
            .call_native("setVfxClipParameters", &args, &empty)
            .result
            .unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        session.history_marks().undo,
        undo,
        "existing equal key is a no-op"
    );
    session
        .editor
        .set_view(15.0, 0, session.view().selection.clone());
    assert_eq!(
        session
            .call_native("setVfxClipParameters", &args, &empty)
            .result
            .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        session.history_marks().undo,
        undo + 1,
        "an equal sampled value still inserts the missing key"
    );
    let clip = session
        .report()
        .path(&["_styk", "vfxClips", "clips"])
        .unwrap()
        .item(0)
        .unwrap();
    let keys = clip
        .get("keys")
        .unwrap()
        .get("vfx1:particles:12345678-1234-4567-89ab-123456789002:seed")
        .unwrap();
    assert_eq!(keys.array_len(), Some(2));
    assert_eq!(keys.item(1).unwrap().get("tick"), Some(&Value::Num(6.0)));
    check_view(&session, 15.0);
    assert!(
        session
            .call_native(
                "addVfxClip",
                &[parsed(r#"{"kind":"scene"}"#), Value::str("particles")],
                &empty
            )
            .result
            .is_err(),
        "draws are per-call; there is no implicit refill"
    );
    assert_eq!(session.history_marks().undo, undo + 1);
}

#[test]
fn native_vfx_draws_preserve_the_same_view_on_the_worker_seam() {
    let mut worker = session().into_worker();
    let answer = worker
        .call_native_long(
            "@timeline",
            &[],
            &parsed(r#"{"draws":[],"drawPool":false,"outerDepth":0}"#),
            &mut || Ok(()),
            || Ok(()),
        )
        .unwrap();
    assert!(answer.result.is_ok());
    check_view(&worker.session, 9.0);
}

#[test]
fn native_vfx_draws_gesture_is_visible_to_the_shared_lifecycle_barrier() {
    let mut session = session();
    assert!(!session.view().editing);
    assert!(
        session
            .call_native("beginVfxClipEdit", &[], &Value::Null)
            .result
            .is_ok()
    );
    assert!(
        session.view().editing,
        "VFX ownership must participate in save and tab barriers"
    );
    assert!(
        session
            .call_native("cancelVfxClipEdit", &[], &Value::Null)
            .result
            .is_ok()
    );
    assert!(!session.view().editing);
}

#[test]
fn native_vfx_worker_keeps_live_gestures_and_rolls_back_cancelled_publication() {
    let mut worker = session().into_worker();
    let call = |method: &str, args: Value| {
        let mut value = styk_doc::Obj::new();
        value.set("method", Value::str(method));
        value.set("args", args);
        Value::object(value)
    };
    let draws = parsed(
        r#"{"draws":[["uuid","00000000-0000-4000-8000-000000000001"],["uuid","00000000-0000-4000-8000-000000000002"]],"drawPool":false}"#,
    );
    let args = parsed(r#"[{"kind":"scene"},"glow",{}]"#);
    worker
        .call_native_long(
            "@vfx",
            &[call("addVfxClip", args)],
            &draws,
            &mut || Ok(()),
            || Ok(()),
        )
        .unwrap()
        .result
        .unwrap();
    let before = worker.report().clone();
    let depth = worker.session.history_marks().undo;
    let empty = parsed(r#"{"draws":[],"drawPool":false}"#);
    worker
        .call_native_long(
            "@vfx",
            &[call("beginVfxClipEdit", Value::array(vec![]))],
            &empty,
            &mut || Ok(()),
            || Ok(()),
        )
        .unwrap()
        .result
        .unwrap();
    assert!(worker.session.view().editing);
    let preview = call(
        "setVfxClipParameter",
        parsed(
            r#"["00000000-0000-4000-8000-000000000001","00000000-0000-4000-8000-000000000002","radius",42]"#,
        ),
    );
    let error = worker
        .call_native_long("@vfx", &[preview.clone()], &empty, &mut || Ok(()), || {
            Err(EditError::Invalid("cancelled at publication".into()))
        })
        .unwrap_err();
    assert!(matches!(error, EditError::Invalid(_)));
    assert_eq!(worker.report(), &before);
    assert!(worker.session.view().editing);
    worker
        .call_native_long("@vfx", &[preview], &empty, &mut || Ok(()), || Ok(()))
        .unwrap()
        .result
        .unwrap();
    worker
        .call_native_long(
            "@vfx",
            &[call("cancelVfxClipEdit", Value::array(vec![]))],
            &empty,
            &mut || Ok(()),
            || Ok(()),
        )
        .unwrap()
        .result
        .unwrap();
    assert_eq!(worker.report(), &before);
    assert_eq!(worker.session.history_marks().undo, depth);
    assert!(!worker.session.view().editing);
    check_view(&worker.session, 9.);
}

#[test]
fn native_vfx_worker_refuses_an_unrelated_property_gesture() {
    let mut session = session();
    session
        .call_native(
            "beginAnimationEdit",
            &[
                parsed(r#"{"kind":"figure","uid":1}"#),
                Value::str("opacity"),
            ],
            &Value::Null,
        )
        .result
        .unwrap();
    assert!(session.view().editing);
    let before = session.report().clone();
    let depth = session.history_marks().undo;
    let mut worker = session.into_worker();
    let call = parsed(r#"{"method":"commitAnimationEdit","args":[]}"#);
    let result = worker.call_native_long("@vfx", &[call], &Value::Null, &mut || Ok(()), || Ok(()));
    assert!(result.is_err());
    assert_eq!(worker.report(), &before);
    assert_eq!(worker.session.history_marks().undo, depth);
    assert!(worker.session.view().editing);
}

#[test]
fn native_vfx_worker_failed_copy_retains_the_previous_clipboard() {
    let mut session = session();
    let draws = parsed(
        r#"{"draws":[["uuid","00000000-0000-4000-8000-000000000001"],["uuid","00000000-0000-4000-8000-000000000002"]],"drawPool":false}"#,
    );
    session
        .call_native(
            "addVfxClip",
            &[parsed(r#"{"kind":"scene"}"#), Value::str("glow")],
            &draws,
        )
        .result
        .unwrap();
    session
        .call_native(
            "copyVfxClip",
            &[Value::str("00000000-0000-4000-8000-000000000001")],
            &Value::Null,
        )
        .result
        .unwrap();
    let clipboard = session.clipboard("vfxClip").unwrap();
    let before = session.report().clone();
    let depth = session.history_marks().undo;
    let mut worker = session.into_worker();
    let answer = worker
        .call_native_long(
            "@vfx",
            &[parsed(r#"{"method":"copyVfxClip","args":["missing"]}"#)],
            &Value::Null,
            &mut || Ok(()),
            || Ok(()),
        )
        .unwrap();
    assert!(answer.result.is_err());
    assert_eq!(
        worker.session.clipboard("vfxClip"),
        Some(clipboard),
        "refused copy keeps its previous clipboard"
    );
    assert!(answer.retired_clipboard.is_none());
    assert!(answer.clipboard.is_none());
    assert_eq!(worker.report(), &before);
    assert_eq!(worker.session.history_marks().undo, depth);
}
