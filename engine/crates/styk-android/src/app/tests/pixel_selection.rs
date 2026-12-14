//! Real stage, pressure queue and Android messages, including a late palm cancellation and stale Apply.
use super::*;
use styk_core::drawing::studio::Tool;

fn send_tool(core: &Core, from: u8, action: u8, index: u32) {
    core.send(message("DrawControl", |rec| {
        rec.u8("tool", from).u8("action", action).u32("index", index).f64("value", 0.);
    })).unwrap();
}

fn edit(core: &Core, token: u64, action: u8, value: f64) {
    core.send(message("PixelEdit", |rec| {
        rec.str("token", &token.to_string()).u8("action", action).f64("value", value);
    })).unwrap();
}

fn stroke_from(core: &Core, from: [f32; 2], to: [f32; 2], last: u8) {
    let (bytes, count) = stroke(from, to, 12, last, 1);
    core.motion(bytes, count).unwrap();
}

fn depth(host: &Host) -> u64 {
    host.core.documents.active().map_or(0, |doc| doc.view().map_or(0, |v| v.history.undo as u64))
}

fn history(core: &Core, command: &str) {
    core.send(message("Run", |rec| {
        rec.str("command", command).f64("number", f64::NAN).str("text", "");
    })).unwrap();
}

#[test]
fn selection_does_not_create_a_layer_and_cancelled_transforms_do_not_commit() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);

    send_tool(&core, 0, 0, 3);
    send_tool(&core, 3, 2, 1);
    until(&core, "rectangular selection", |host| host.core.draw().studio().tool() == Tool::Select);
    stroke_from(&core, [300., 200.], [660., 350.], 3);
    edit(&core, 0, 0, 0.);
    send_tool(&core, 3, 0, 0);
    until(&core, "brush after selecting nothing", |host| host.core.draw().studio().tool() == Tool::Brush);
    assert_eq!(ask(&core, |p| {
        let host = p.host().unwrap();
        (drawing_layers(host), dirty(host), depth(host))
    }), (0, false, 0));

    stroke_from(&core, [380., 220.], [600., 330.], 3);
    until(&core, "ink is committed", |h| drawing_layers(h) == 1 && h.core.draw().stats().commits == 1 && !h.core.draw().busy());
    let before = ask(&core, |p| depth(p.host().unwrap()));

    send_tool(&core, 0, 0, 3);
    send_tool(&core, 3, 2, 1);
    until(&core, "select", |host| host.core.draw().studio().tool() == Tool::Select);
    stroke_from(&core, [300., 180.], [660., 390.], 3);
    until(&core, "native mask", |h| h.core.drawing_selection().is_some_and(|s| s.ready && !s.pending));
    let mask = ask(&core, |p| p.host().unwrap().core.drawing_selection().unwrap());
    assert_eq!(mask.lines.len(), 4);
    assert!((mask.lines[0][0] - 300.).abs() < 1.);
    assert!((mask.lines[0][1] - 180.).abs() < 1.);
    let token = mask.token;

    send_tool(&core, 3, 0, 5);
    until(&core, "transform", |h| h.core.draw().studio().tool() == Tool::Transform);
    edit(&core, token, 5, 23.);
    edit(&core, token, 9, 0.);
    edit(&core, token.wrapping_add(1), 4, 0.);
    stroke_from(&core, [380., 220.], [570., 300.], 4);
    edit(&core, token, 13, 1.);
    until(&core, "preview still intact", |h| h.core.drawing_selection().is_some_and(|s| {
        s.ready && !s.pending && s.nearest && s.pose.flip_x && (s.pose.x - 23.).abs() < 1e-8
    }));
    assert_eq!(ask(&core, |p| depth(p.host().unwrap())), before);
    edit(&core, token, 12, 0.);
    until(&core, "one atomic transform", move |h| {
        h.core.drawing_selection().is_none() && !h.core.draw().busy() && depth(h) == before + 1
    });
    edit(&core, token, 12, 0.);
    history(&core, "undo");
    until(&core, "one undo", move |h| depth(h) == before && !h.core.draw().busy());
    history(&core, "redo");
    until(&core, "one redo", move |h| depth(h) == before + 1 && !h.core.draw().busy());
    assert_eq!(ask(&core, |p| drawing_layers(p.host().unwrap())), 1);
    assert!(core.close(WAIT));
}

#[test]
fn queued_samples_use_the_tool_before_the_next_batch_even_in_one_turn() {
    use crate::app::incoming::stage::samples;
    use styk_core::commands::Command;
    use styk_core::stage::Event;

    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);
    let (bytes, count) = stroke([380., 220.], [600., 330.], 12, 3, 1);
    let to_tool = |tool: u32| message("DrawControl", |r| {
        r.u8("tool", 0).u8("action", 0).u32("index", tool).f64("value", 0.);
    });
    let select = to_tool(3);
    let brush = to_tool(0);
    // Eliminate scheduler luck: both events and the two tool changes arrive within one stage update.
    // The sample follows Select and precedes Brush, so it may neither paint nor create a layer.
    let first = ask(&core, move |p| {
        p.receive(&select);
        p.motion(&samples(&bytes, count).unwrap());
        p.receive(&brush);
        let host = p.host().unwrap();
        host.send(Command::Stage(Event::Progress));
        (host.core.draw().busy(), drawing_layers(host), depth(host))
    });
    assert_eq!(first, (false, 0, 0));
    // Opposite order: a stroke after Brush and before the next Select must still commit exactly once.
    let (bytes, count) = stroke([350., 200.], [530., 320.], 12, 3, 1);
    let select = to_tool(3);
    ask(&core, move |p| {
        p.motion(&samples(&bytes, count).unwrap());
        p.receive(&select);
    });
    until(&core, "the admitted brush stroke", |h| h.core.draw().stats().commits == 1 && drawing_layers(h) == 1);
    assert_eq!(ask(&core, |p| p.host().unwrap().core.draw().studio().tool()), Tool::Select);
    assert!(core.close(WAIT));
}

#[test]
fn revoked_ink_fill_and_shape_create_no_pixels_or_layer_and_a_foreign_up_never_ends_a_shape() {
    use crate::app::incoming::stage::samples;
    use styk_core::commands::Command;
    use styk_core::stage::Event;

    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);
    let mut previous = 0;
    for (index, tool) in [(0, Tool::Brush), (2, Tool::Fill), (4, Tool::Shape)] {
        send_tool(&core, previous, 0, index);
        until(&core, "the tool is active", move |h| h.core.draw().studio().tool() == tool);
        previous = index as u8;
        let (bytes, count) = stroke([380., 260.], [630., 390.], 4, 4, 1);
        let state = ask(&core, move |p| {
            let packets = samples(&bytes, count).unwrap();
            p.motion(&packets[..count - 1]);
            let host = p.host().unwrap();
            host.send(Command::Stage(Event::Progress));
            let started = host.core.draw().drawing();
            p.motion(&packets[count - 1..]);
            let host = p.host().unwrap();
            host.send(Command::Stage(Event::Progress));
            (started, host.core.draw().busy(), drawing_layers(host), depth(host), dirty(host))
        });
        assert_eq!(state, (true, false, 0, 0, false), "{tool:?} must leave no layer or history after a late revoke");
    }
    let (bytes, count) = stroke([315., 235.], [630., 390.], 4, 3, 1);
    let still_owned = ask(&core, move |p| {
        let packets = samples(&bytes, count).unwrap();
        p.motion(&packets[..count - 1]);
        p.host().unwrap().send(Command::Stage(Event::Progress));
        let mut palm = packets[count - 1];
        palm.pointer = 19;
        palm.tool = 0;
        palm.phase = 1;
        p.motion(&[palm]);
        palm.phase = 3;
        p.motion(&[palm]);
        palm.phase = 4;
        p.motion(&[palm]);
        let host = p.host().unwrap();
        host.send(Command::Stage(Event::Progress));
        let state = (host.core.draw().drawing(), drawing_layers(host), depth(host));
        p.motion(&packets[count - 1..]);
        p.host().unwrap().send(Command::Stage(Event::Progress));
        state
    });
    assert_eq!(still_owned, (true, 0, 0));
    until(&core, "shape commits on its own up", |h|
        h.core.draw().stats().commits == 1 && !h.core.draw().busy() && drawing_layers(h) == 1 && depth(h) == 1);
    send_tool(&core, 4, 0, 2);
    until(&core, "fill", |h| h.core.draw().studio().tool() == Tool::Fill);
    stroke_from(&core, [250., 190.], [250., 190.], 3);
    until(&core, "fill commits on release", |h| h.core.draw().stats().commits == 2 && !h.core.draw().busy() && depth(h) == 2);
    history(&core, "undo");
    until(&core, "undo just the fill", |h| depth(h) == 1 && !h.core.draw().busy());
    assert_eq!(ask(&core, |p| drawing_layers(p.host().unwrap())), 1);
    assert!(core.close(WAIT));
}

#[test]
fn masked_ink_uses_token_bound_pictures_and_an_undoable_floating_clipboard() {
    let _serial = crate::stage::test_serial();
    let core = start(&[Backend::Cpu]);
    drawing(&core);
    stroke_from(&core, [380., 220.], [600., 330.], 3);
    until(&core, "seed cel", |h| drawing_layers(h) == 1 && depth(h) == 1 && !h.core.draw().busy());
    send_tool(&core, 0, 0, 3);
    until(&core, "select", |host| host.core.draw().studio().tool() == Tool::Select);
    edit(&core, 0, 0, 0.);
    until(&core, "selection image", |h| h.core.drawing_selection().is_some_and(|s| s.ready && s.picture.is_some()));
    let initial = ask(&core, |p| p.host().unwrap().core.drawing_selection().unwrap());
    let token = initial.token;
    let snapshot = core.facts().unwrap();
    let argb = snapshot.preview(0, token as i64).expect("selection ready");
    assert!(argb[0] > 0 && argb[1] > 0 && argb[0] <= 256 && argb[1] <= 256);
    assert_eq!(argb.len(), 2 + (argb[0] * argb[1]) as usize);
    assert!(argb[2..].iter().any(|pixel| *pixel != 0));
    assert!(snapshot.preview(1, token as i64).is_none());
    assert!(snapshot.preview(0, token as i64 + 1).is_none());

    edit(&core, token, 15, 0.);
    until(&core, "copy without editing", |h| depth(h) == 1 && h.core.draw().clipboard_token().is_some());
    let first = ask(&core, |p| p.host().unwrap().core.draw().clipboard_token().unwrap());
    edit(&core, token, 16, 0.);
    until(&core, "cut one history entry", move |h| depth(h) == 2 && !h.core.draw().busy()
        && h.core.draw().clipboard_token().is_some_and(|id| id != first));
    let copied = ask(&core, |p| p.host().unwrap().core.draw().clipboard_token().unwrap());
    edit(&core, first, 17, 0.);
    edit(&core, copied, 17, 0.);
    until(&core, "paste is only a preview", |h| depth(h) == 2 && h.core.draw().studio().tool() == Tool::Transform
        && h.core.drawing_selection().is_some_and(|s| s.pasting && s.picture.is_some()));
    let floating = ask(&core, |p| p.host().unwrap().core.drawing_selection().unwrap());
    assert_ne!(floating.token, token);
    edit(&core, floating.token, 5, 23.);
    edit(&core, floating.token, 9, 0.);
    until(&core, "ghost affine transform", |h| h.core.drawing_selection().is_some_and(|s|
        s.picture.is_some_and(|picture| picture.axes[2] < 0.) && s.pose.x == 23.));
    edit(&core, floating.token, 1, 0.);
    until(&core, "cancel paste", |h| depth(h) == 2 && h.core.drawing_selection().is_none());
    edit(&core, copied, 17, 0.);
    until(&core, "second paste", |h| h.core.drawing_selection().is_some_and(|s| s.pasting));
    let paste = ask(&core, |p| p.host().unwrap().core.drawing_selection().unwrap().token);
    edit(&core, paste, 12, 0.);
    until(&core, "single paste commit without moving", |h| depth(h) == 3 && !h.core.draw().busy());
    edit(&core, 0, 0, 0.);
    until(&core, "select pasted pixels", |h| h.core.drawing_selection().is_some_and(|s| s.ready && s.picture.is_some()));
    let current = ask(&core, |p| p.host().unwrap().core.drawing_selection().unwrap().token);
    for id in [paste, current] {
        core.send(message("PixelFilter", |rec| {
            rec.str("token", &id.to_string()).u8("kind", 3).f64("first", 0.).f64("second", 0.).f64("third", 0.);
        })).unwrap();
    }
    until(&core, "only valid filter commits", |h| depth(h) == 4 && !h.core.draw().busy());
    history(&core, "undo");
    until(&core, "undo the filter", |h| depth(h) == 3 && !h.core.draw().busy());
    assert_eq!(ask(&core, |p| drawing_layers(p.host().unwrap())), 1);
    assert!(core.close(WAIT));
}
