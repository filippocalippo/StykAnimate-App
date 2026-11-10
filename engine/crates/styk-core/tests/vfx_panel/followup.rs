use super::*;
use styk_core::{
    i18n::{Label, Presentation},
    vfx::{
        PopupKind, RowDragEvent as D, SliderEvent as S,
        model::{self as m, Control, Filter, PopupBody, Target},
    },
};

fn slider(h: &mut Harness, b: &Binding, event: S) {
    h.event(Event::Slider {
        binding: b.clone(),
        event,
    });
}
fn param(h: &Harness, name: &str) -> f64 {
    h.clips()[0]
        .get("effects")
        .unwrap()
        .item(0)
        .unwrap()
        .path(&["params", name])
        .unwrap()
        .as_f64()
        .unwrap()
}
fn open(h: &mut Harness, action: &m::Action) {
    h.event(Event::Open {
        kind: action.popup.clone().expect("opener destination"),
        anchor: Default::default(),
        invoker: action.focus.id,
        keyboard: true,
    });
    h.settle();
}
fn menu(h: &Harness) -> Vec<m::Action> {
    let PopupBody::Menu { actions, .. } = &h.core.vfx().model().popup.as_ref().unwrap().body else {
        panic!("menu");
    };
    actions.clone()
}
fn group() -> (Harness, RowId) {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), Draw::Random(0.), uuid(3)]);
    let row = h.add("beam");
    h.action(CommandId::VfxCombine, &row);
    h.add("glow");
    (h, row)
}
fn legacy() -> Harness {
    let mut d = parse(include_str!("../../../../tests/edit/startup.document.json"));
    let owner = d
        .make_obj()
        .unwrap()
        .get_mut("keyframes")
        .unwrap()
        .make_arr()
        .unwrap()[0]
        .make_obj()
        .unwrap()
        .get_mut("objects")
        .unwrap()
        .make_arr()
        .unwrap()[0]
        .make_obj()
        .unwrap();
    owner.set("_stykVfx", parse(r#"{"figure":[{"version":2,"id":"a","type":"glow","enabled":true,"params":{}},{"version":2,"id":"b","type":"blur","enabled":true,"params":{}}]}"#));
    let mut h = Harness::new(json::to_string(&d).as_bytes(), vec![]);
    h.event(Event::Scope(Scope::Figure));
    h.settle();
    h
}

#[test]
fn focus_slots_and_popup_kinds_are_complete_and_disjoint() {
    let (mut h, row) = group();
    let first = h.core.vfx().model().rows[0].members[0].id.clone();
    h.event(Event::Expand {
        row: first,
        open: true,
    });
    h.settle();
    let mut ids = std::collections::HashSet::new();
    fn collect(row: &m::EffectRow, ids: &mut std::collections::HashSet<styk_core::focus::FocusId>) {
        for f in [&row.focus, &row.rename_focus, &row.drag_focus] {
            assert!(ids.insert(f.id), "{f:?}");
        }
        for action in &row.actions {
            assert!(ids.insert(action.focus.id));
        }
        assert_eq!(
            row.actions
                .iter()
                .find(|a| a.command == CommandId::VfxMenu)
                .unwrap()
                .popup,
            Some(PopupKind::RowMenu(row.id.clone()))
        );
        for field in row.fields.iter().chain(
            row.timing
                .iter()
                .flat_map(|t| t.start.iter().chain(t.duration.iter())),
        ) {
            for f in [
                &field.focus,
                &field.scrub_focus,
                &field.slider_focus,
                &field.key_focus,
            ] {
                assert!(ids.insert(f.id), "{field:?}");
            }
            assert_eq!(
                field.popup,
                matches!(field.control, Control::Paint(_))
                    .then(|| PopupKind::Paint(field.binding.clone()))
            );
        }
        if let Some(aim) = &row.aim {
            assert!(ids.insert(aim.pick_focus.id));
            assert!(ids.insert(aim.clear_focus.id));
        }
        for member in &row.members {
            collect(member, ids);
        }
    }
    for row in &h.core.vfx().model().rows {
        collect(row, &mut ids);
    }
    assert!(ids.len() > 60);
    assert_eq!(
        h.core.vfx().model().rows[0].members[0]
            .actions
            .iter()
            .find(|a| a.command == CommandId::VfxShuffle)
            .unwrap()
            .icon,
        Some("dice")
    );
    assert_eq!(CommandId::VfxAimClear.info().icon, Some("close"));
    // Boundary slots prove the namespaces, including the largest row ordinal, without hashing.
    let mut slots = std::collections::HashSet::new();
    for ordinal in [0, 127, u32::MAX] {
        for member in [0, m::ids::MAX_MEMBERS as u8] {
            for field in [0, (m::ids::MAX_FIELDS - 1) as u8] {
                for part in [m::ids::INPUT, m::ids::SCRUB, m::ids::SLIDER, m::ids::KEY] {
                    assert!(slots.insert(m::ids::field(ordinal, member, field, part)));
                }
            }
            for action in [0, (m::ids::MAX_ACTIONS - 1) as u8] {
                assert!(slots.insert(m::ids::action(ordinal, member, action)));
            }
            for control in [
                m::ids::ROW,
                m::ids::RENAME,
                m::ids::DRAG,
                m::ids::AIM_PICK,
                m::ids::AIM_CLEAR,
            ] {
                assert!(slots.insert(m::ids::control(ordinal, member, control)));
            }
        }
    }
    let action = h.core.vfx().model().rows[0]
        .actions
        .iter()
        .find(|a| a.command == CommandId::VfxMenu)
        .unwrap()
        .clone();
    open(&mut h, &action);
    assert_eq!(
        h.core.vfx().model().popup.as_ref().unwrap().invoker,
        action.focus.id
    );
    for action in menu(&h) {
        assert!(ids.insert(action.focus.id));
    }
    h.event(Event::ClosePopup);
    h.action(CommandId::VfxSavePreset, &row);
    let PopupBody::PresetName { confirm, .. } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!();
    };
    assert!(
        confirm.popup.is_none(),
        "confirmation executes rather than opening itself"
    );
}

#[test]
fn menus_match_reference_order_labels_glyphs_separators_and_enable_locations() {
    use CommandId::*;
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), uuid(3)]);
    let row = h.add("glow");
    h.action(VfxMenu, &row);
    let actions = menu(&h);
    assert_eq!(
        actions.iter().map(|a| a.command).collect::<Vec<_>>(),
        [
            VfxRename,
            VfxCombine,
            VfxMoveUp,
            VfxMoveDown,
            VfxSavePreset,
            VfxCopy,
            VfxDuplicate,
            VfxDelete
        ]
    );
    assert_eq!(
        actions.iter().map(|a| a.icon.unwrap()).collect::<Vec<_>>(),
        [
            "text",
            "combine",
            "chevron-up",
            "chevron-down",
            "library",
            "duplicate",
            "duplicate",
            "trash"
        ]
    );
    assert_eq!(
        actions
            .iter()
            .map(|a| a.separator_before)
            .collect::<Vec<_>>(),
        [false, false, true, false, true, true, false, true]
    );
    assert_eq!(
        Presentation::english().text(&actions[1].label),
        "Combine with another effect…"
    );
    assert!(actions[2].disabled && actions[3].disabled && actions[7].danger);
    h.action(VfxCombine, &row);
    h.add("blur");
    h.action(VfxMenu, &row);
    assert_eq!(
        Presentation::english().text(&menu(&h)[1].label),
        "Add effect to group…"
    );
    h.event(Event::ClosePopup);
    h.settle();
    let member = h.core.vfx().model().rows[0].members[0].id.clone();
    h.action(VfxMenu, &member);
    assert_eq!(
        menu(&h).iter().map(|a| a.command).collect::<Vec<_>>(),
        [VfxEnable, VfxMoveDown, VfxDelete]
    );
    assert_eq!(menu(&h)[0].pressed, Some(true));
    let mut h = legacy();
    let row = h.core.vfx().model().rows[0].id.clone();
    h.action(VfxMenu, &row);
    assert_eq!(
        menu(&h).iter().map(|a| a.command).collect::<Vec<_>>(),
        [
            VfxMoveUp,
            VfxMoveDown,
            VfxCopy,
            VfxDuplicate,
            VfxReset,
            VfxDelete
        ]
    );
    assert_eq!(
        menu(&h)
            .iter()
            .map(|a| a.separator_before)
            .collect::<Vec<_>>(),
        [false, false, true, false, true, false]
    );
}

#[test]
fn empty_state_supplies_copy_actions_and_reference_suggestion_meta() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let model = h.core.vfx().model();
    assert_eq!(
        model.empty_text.as_ref().unwrap().key,
        "vfxInspector.startWithOneOfTheseOrChooseAdd"
    );
    let text = Presentation::english();
    let look = model
        .suggestions
        .iter()
        .find(|i| matches!(i.id, CatalogueId::Builtin(_)))
        .unwrap();
    assert_eq!(
        text.label(look.suggestion_meta.as_ref().unwrap()),
        format!("Look · {} effects", look.effect_count)
    );
    let generated = model
        .suggestions
        .iter()
        .find(|i| i.id == CatalogueId::Effect("beam".into()))
        .unwrap();
    assert_eq!(
        generated.suggestion_meta,
        Some(Label::key("vfxInspector.generated"))
    );
    h.session("seek", "[10,{\"allowBeyondEnd\":true}]");
    let row = h.add("glow");
    let RowId::Clip(id) = row else {
        panic!();
    };
    h.session(
        "setVfxClip",
        &format!(r#"["{id}",{{"start":10,"duration":1}}]"#),
    );
    h.session("seek", "[0]");
    let model = h.core.vfx().model();
    assert_eq!(
        model.empty.as_ref().unwrap().key,
        "vfxInspector.noEffectsAtThisFrame"
    );
    assert!(model.empty_text.is_none());
    let action = model.empty_actions[0].clone();
    assert_eq!(text.text(&action.label), "Show all 1");
    h.event(Event::Action {
        id: action.command,
        payload: action.payload,
    });
    h.settle();
    assert_eq!(h.core.vfx().model().filter, Filter::All);
    assert_eq!(h.core.vfx().model().rows.len(), 1);
    h.session("select", "[null,-1]");
    h.event(Event::Scope(Scope::Figure));
    h.settle();
    let model = h.core.vfx().model();
    assert_eq!(
        model.empty_text.as_ref().unwrap().key,
        "vfxInspector.orGiveTheWholePictureALook"
    );
    let action = model.empty_actions[0].clone();
    assert_eq!(action.icon, Some("camera"));
    h.event(Event::Action {
        id: action.command,
        payload: action.payload,
    });
    h.settle();
    assert_eq!(h.core.vfx().model().scope, Scope::Scene);
}

#[test]
fn choice_steps_in_core_and_applies_style_as_one_entry() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), Draw::Random(0.)]);
    let row = h.add("beam");
    let b = binding(&row, "style");
    let before = h.bytes();
    let depth = h.depth();
    h.event(Event::ChooseStep {
        binding: b.clone(),
        direction: -1,
    });
    h.settle();
    assert_eq!(h.depth(), depth);
    h.event(Event::ChooseStep {
        binding: b.clone(),
        direction: 1,
    });
    h.settle();
    assert_eq!(param(&h, "style"), 1.);
    assert_eq!(param(&h, "width"), 6.);
    assert_eq!(param(&h, "color"), 16724296.);
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    h.event(Event::ChooseStep {
        binding: b,
        direction: -1,
    });
    h.settle();
    assert_eq!(param(&h, "style"), 0.);
}

#[test]
fn slider_is_absolute_one_gesture_and_cancel_rolls_back_exact_bytes() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let b = binding(&row, "radius");
    let before = h.bytes();
    let depth = h.depth();
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 23. });
    slider(&mut h, &b, S::Move { value: 31. });
    h.settle();
    assert_eq!(param(&h, "radius"), 31.);
    assert_eq!(h.depth(), depth);
    slider(&mut h, &b, S::Move { value: 37. });
    slider(&mut h, &b, S::End);
    h.settle();
    assert_eq!(param(&h, "radius"), 37.);
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 90. });
    slider(&mut h, &b, S::Cancel);
    h.settle();
    assert_bytes(h.bytes(), &after);
    assert_eq!(h.depth(), depth + 1);
    // Late release after cancel does not create a new session gesture.
    slider(&mut h, &b, S::End);
    h.settle();
    assert_bytes(h.bytes(), &after);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn slider_retains_terminal_while_prior_typing_settles_and_cleans_up_failures() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let b = binding(&row, "radius");
    let depth = h.depth();
    h.field(&b, FieldEvent::Focus);
    h.field(&b, FieldEvent::Input("21".into()));
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 46. });
    slider(&mut h, &b, S::End);
    h.settle();
    assert_eq!(param(&h, "radius"), 46.);
    assert_eq!(h.depth(), depth + 2);
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 52. });
    h.dispatch(Command::Blur);
    h.settle();
    assert_eq!(param(&h, "radius"), 52.);
    assert_eq!(h.depth(), depth + 3);
    let before = h.bytes();
    let depth = h.depth();
    for method in ["setVfxClipParameter", "commitVfxClipEdit"] {
        styk_core::vfx::testing::fail_call(method, 1, false);
        slider(&mut h, &b, S::Begin);
        slider(&mut h, &b, S::Move { value: 63. });
        slider(&mut h, &b, S::End);
        h.settle();
        assert_bytes(h.bytes(), &before);
        assert_eq!(h.depth(), depth);
    }
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 64. });
    slider(&mut h, &b, S::End);
    h.settle();
    assert_eq!(param(&h, "radius"), 64.);
    assert_eq!(h.depth(), depth + 1);
    h.field(&b, FieldEvent::Focus);
    h.field(&b, FieldEvent::Input("65".into()));
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 66. });
    h.dispatch(Command::Blur);
    h.settle();
    assert_eq!(
        param(&h, "radius"),
        66.,
        "focus loss settles a pending slider, not just the preceding text edit"
    );
    assert_eq!(h.depth(), depth + 3);
    assert!(!h.core.documents.active().unwrap().view().unwrap().editing);
}

#[test]
fn row_drag_threshold_drop_identity_single_entry_and_escape_cancellation() {
    for grouped in [false, true] {
        let mut h = if grouped { group().0 } else { legacy() };
        let rows = if grouped {
            &h.core.vfx().model().rows[0].members
        } else {
            &h.core.vfx().model().rows
        };
        let (a, b) = (rows[0].id.clone(), rows[1].id.clone());
        assert!(rows[0].can_reorder);
        let before = h.bytes();
        let depth = h.depth();
        h.event(Event::RowDrag(D::Begin {
            row: a.clone(),
            x: 10.,
            y: 10.,
        }));
        h.event(Event::RowDrag(D::Move {
            x: 13.9,
            y: 13.9,
            over: Some(b.clone()),
        }));
        assert!(!h.core.vfx().model().row_drag.as_ref().unwrap().active);
        h.event(Event::RowDrag(D::Move {
            x: 10.,
            y: 14.,
            over: Some(b.clone()),
        }));
        assert_eq!(
            h.core.vfx().model().row_drag.as_ref().unwrap().drop_target,
            Some(b.clone())
        );
        assert_eq!(h.depth(), depth);
        assert_bytes(h.bytes(), &before);
        let foreign = RowId::Legacy {
            target: Target::Scene,
            effect: "x".into(),
        };
        h.event(Event::RowDrag(D::Move {
            x: 15.,
            y: 14.,
            over: Some(foreign),
        }));
        assert!(
            h.core
                .vfx()
                .model()
                .row_drag
                .as_ref()
                .unwrap()
                .drop_target
                .is_none()
        );
        h.event(Event::RowDrag(D::Move {
            x: 15.,
            y: 14.,
            over: Some(b.clone()),
        }));
        h.dispatch(Command::Run(CommandId::Cancel));
        h.settle();
        assert!(h.core.vfx().model().row_drag.is_none());
        assert_bytes(h.bytes(), &before);
        assert_eq!(h.depth(), depth);
        h.event(Event::RowDrag(D::Begin {
            row: a,
            x: 0.,
            y: 0.,
        }));
        h.event(Event::RowDrag(D::Move {
            x: 4.,
            y: 0.,
            over: Some(b.clone()),
        }));
        h.event(Event::RowDrag(D::End));
        h.settle();
        assert_eq!(h.depth(), depth + 1);
        assert!(h.core.vfx().model().row_drag.is_none());
        let rows = if grouped {
            &h.core.vfx().model().rows[0].members
        } else {
            &h.core.vfx().model().rows
        };
        assert_eq!(rows[0].id, b);
        let after = h.bytes();
        h.undo_redo(&before, &after);
        assert!(h.notices.is_empty(), "{:?}", h.notices);
    }
}

#[test]
fn slider_keeps_range_step_precision_and_display_unit_conversion() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), Draw::Random(0.)]);
    let row = h.add("particles");
    let b = binding(&row, "drag");
    let before = h.bytes();
    let depth = h.depth();
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 0.015 });
    slider(&mut h, &b, S::End);
    h.settle();
    assert_eq!(
        param(&h, "drag"),
        0.015,
        "range input keeps its third decimal independently of text display precision"
    );
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    let b = binding(&row, "x");
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: 12.3 });
    slider(&mut h, &b, S::End);
    h.settle();
    assert_eq!(param(&h, "x"), 12.3 / 100.);
    let before = h.bytes();
    let depth = h.depth();
    slider(&mut h, &b, S::Begin);
    slider(&mut h, &b, S::Move { value: f64::NAN });
    slider(&mut h, &b, S::End);
    h.settle();
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), depth);
}

#[test]
fn reorder_keeps_its_source_across_visible_windows() {
    let mut h = legacy();
    let a = h.core.vfx().model().rows[0].id.clone();
    let b = h.core.vfx().model().rows[1].id.clone();
    let before = h.bytes();
    let depth = h.depth();
    h.event(Event::Viewport { first: 0, count: 1 });
    h.settle();
    h.event(Event::RowDrag(D::Begin {
        row: a.clone(),
        x: 0.,
        y: 0.,
    }));
    h.event(Event::RowDrag(D::Move {
        x: 4.,
        y: 0.,
        over: Some(a),
    }));
    h.event(Event::Viewport { first: 1, count: 1 });
    h.settle();
    assert!(
        h.core.vfx().model().row_drag.is_some(),
        "scrolling keeps the active reorder source"
    );
    assert_eq!(h.core.vfx().projected_row_models(), 1);
    h.event(Event::RowDrag(D::Move {
        x: 4.,
        y: 12.,
        over: Some(b),
    }));
    h.event(Event::RowDrag(D::End));
    h.settle();
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    assert_ne!(before, after);
    h.undo_redo(&before, &after);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

/// A paint field opens the shared colour picker on its paint (not a popover of its own), and a colour typed there
/// lands on the effect as one edit.
#[test]
fn a_paint_field_opens_the_colour_picker_and_its_choice_lands_on_the_effect() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), uuid(3)]);
    let row = h.add("glow");
    h.event(Event::Expand { row: row.clone(), open: true });
    h.settle();
    let (binding, focus) = h.core.vfx().model().rows.iter().flat_map(|row| row.fields.iter())
        .find(|field| matches!(field.control, Control::Paint(_)))
        .map(|field| (field.binding.clone(), field.focus.id))
        .expect("a glow has a colour");
    let before = h.depth();
    h.event(Event::Open { kind: PopupKind::Paint(binding.clone()), anchor: Default::default(), invoker: focus, keyboard: true });
    h.settle();
    assert!(h.core.vfx().model().popup.is_none(), "no popover of the panel's own");
    assert!(h.core.color_picker_state().request().is_some(), "the shared picker is open");
    h.dispatch(Command::ColorPicker(styk_core::color_picker::Event::Hex("#ff0000".into())));
    h.settle();
    let styk_core::vfx::model::Property::Parameter(name) = &binding.property else { panic!("a parameter") };
    let color = h.clips()[0].get("effects").unwrap().item(0).unwrap().path(&["params", name]).cloned().expect("the paint");
    let text = json::to_string(&color);
    assert!(text.contains("255") && text.contains("solid"), "{text}");
    assert_eq!(h.depth(), before + 1, "one edit");
}
