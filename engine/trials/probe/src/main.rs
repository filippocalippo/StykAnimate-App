//! How long the application itself takes to show a frame after a seek, with no interface at all.
//!
//! A real GPU device and an offscreen target stand in for the window. The loop is the one a front end runs: poll the
//! wake, `frame()`, `prepare`, `present`. `--pace <ms>` waits that long between turns, as a display's refresh does;
//! without it the loop turns as fast as it can, which is the floor.

use std::task::Waker;
use std::time::{Duration, Instant};
use trial_shell::{Gpu, Launch, Place, Session};

fn main() {
    let mut pace = None;
    // `--pump`: between two drawn frames the application keeps turning whenever a worker wakes it, instead of once
    // per drawn frame.
    let mut pump = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--pump" {
            pump = true;
        }
        if arg == "--pace" {
            pace = args.next().and_then(|text| text.parse::<f64>().ok());
        }
    }
    let launch = Launch::from_env();
    let mut session = Session::start(&launch).expect("the application starts");
    let instance = wgpu::Instance::default();
    // `--gpu <name>`: the adapter whose name contains it (the window uses the display's GPU; wgpu's default may differ).
    let wanted = std::env::args().skip_while(|arg| arg != "--gpu").nth(1).map(|name| name.to_lowercase());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let adapter = match wanted.and_then(|name| adapters.into_iter().find(|a| a.get_info().name.to_lowercase().contains(&name))) {
        Some(adapter) => adapter,
        None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("an adapter"),
    };
    println!("adapter: {} ({:?})", adapter.get_info().name, adapter.get_info().backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: 1088, height: 564, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let place = Place { origin: [0.0, 0.0], size: [1088.0, 564.0], dpr: 1.0 };

    // One turn of a front end's loop. Returns whether the picture on show answers the newest demand.
    let spent = std::cell::Cell::new([0.0f64; 4]);
    // The pen case measures at the end of the render and takes the pause itself.
    let no_pause = std::cell::Cell::new(false);
    let mut turn = |session: &mut Session| {
        let mut at = Instant::now();
        let mut lap = |slot: usize| {
            let mut all = spent.get();
            all[slot] += at.elapsed().as_secs_f64() * 1000.0;
            all[3] += if slot == 0 { 1.0 } else { 0.0 };
            spent.set(all);
            at = Instant::now();
        };
        session.woken(Waker::noop());
        lap(0);
        session.frame();
        lap(1);
        if let Some(stage) = session.stage() {
            stage.prepare(place, Gpu { id: 1, device: &device, queue: &queue, format });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                    ..Default::default()
                });
                stage.present(&mut pass);
            }
            queue.submit([encoder.finish()]);
            // As a window says when its frame was drawn: the playback picture in it is acknowledged now.
            stage.submitted();
        }
        lap(2);
        if no_pause.get() {
            return;
        }
        match pace {
            Some(ms) if pump => {
                let until = Instant::now() + Duration::from_secs_f64(ms / 1000.0);
                while Instant::now() < until {
                    if session.woken(Waker::noop()) {
                        session.frame();
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
            Some(ms) => std::thread::sleep(Duration::from_secs_f64(ms / 1000.0)),
            None => std::thread::yield_now(),
        }
    };

    let opened = Instant::now();
    let (mut staged, mut pictured) = (None, None);
    while !(session.stage_ready() && !session.timeline_pending()) {
        turn(&mut session);
        if staged.is_none() && session.stage().is_some() {
            staged = Some(opened.elapsed());
        }
        if pictured.is_none() && session.shown_tick().is_some() {
            pictured = Some(opened.elapsed());
        }
        assert!(opened.elapsed() < Duration::from_secs(60), "the project never showed");
    }
    let ms = |at: Option<Duration>| at.map_or(f64::NAN, |at| at.as_secs_f64() * 1000.0);
    println!("open to first picture: {:.0} ms (the document open and its stage made at {:.0} ms, its first picture on show at {:.0} ms)", opened.elapsed().as_secs_f64() * 1000.0, ms(staged), ms(pictured));

    // Edits right after the project opened must reach the picture at once: the revision and the frame on show follow the
    // document's. Add frame moves the playhead to the new frame; Undo takes it back without the timeline seeking.
    {
        use trial_shell::core::commands::{Command, CommandId};
        let document = |session: &Session| session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| (view.revision, view.tick))).unwrap_or((0, 0.0));
        let mut step = |session: &mut Session, name: &str, command: Command| {
            let before = document(session);
            let start = Instant::now();
            session.send(command);
            let mut count = 0u32;
            let on_show = |session: &Session| {
                let (revision, tick) = document(session);
                let stage = session.stage();
                stage.as_ref().and_then(|stage| stage.revisions()).is_some_and(|(asked, shown)| asked == revision && shown == Some(revision))
                    && stage.as_ref().and_then(|stage| stage.shown_tick()) == Some(tick) && session.stage_ready()
            };
            loop {
                turn(session);
                count += 1;
                if std::env::var_os("PROBE_TRACE").is_some() && count < 12 { println!("  turn {count}: document {:?} stage tick {:?} revisions {:?} shown {:?} status {:?} steering {}", document(session), session.stage().and_then(|s| s.tick()), session.stage().and_then(|s| s.revisions()), session.stage().and_then(|s| s.shown_tick()), session.stage().map(|s| s.status()), session.core().timeline().steering()); }
                if (document(session) != before && on_show(session)) || start.elapsed() > Duration::from_secs(5) { break; }
            }
            // A few more turns: nothing may take the picture back to a stale frame.
            for _ in 0..20 { turn(session); }
            let after = document(session);
            let shown = session.stage().and_then(|stage| stage.shown_tick());
            println!("{name}: document (revision, frame) {before:?} -> {after:?}, picture on show after {count} turns ({:.0} ms), frame on show {shown:?}: {}",
                start.elapsed().as_secs_f64() * 1000.0, if on_show(session) { "current" } else { "STALE" });
        };
        step(&mut session, "an edit right after open (Add frame)", Command::Run(CommandId::AddFrame));
        step(&mut session, "its undo", Command::Run(CommandId::Undo));
        step(&mut session, "its redo", Command::Run(CommandId::Redo));
        step(&mut session, "its undo again", Command::Run(CommandId::Undo));
    }
    for _ in 0..50 {
        turn(&mut session);
    }
    if std::env::args().any(|arg| arg == "--dump") {
        use trial_shell::core::commands::Command;
        session.send(Command::Dock(trial_shell::core::dock::Event::Resized { width: 1440.0, height: 900.0, scale: 1.0 }));
        let core = session.core();
        let dock = core.dock();
        println!("workspace {:?}", dock.workspace());
        for group in dock.layout().groups() {
            println!("group {:?} tabs {:?} active {} collapsed {} rect {:?} header {:?}", group.id, group.tabs.iter().map(|tab| tab.kind.clone()).collect::<Vec<_>>(), group.active, group.collapsed, dock.solution().groups.get(&group.id), dock.solution().headers.get(&group.id));
        }
        println!("dividers {:?}", dock.solution().dividers);
        println!("stages {:?} tool_rail {:?} strips {:?}", dock.solution().stages, dock.solution().tool_rail, dock.solution().strips);
        println!("geometry {:?}", core.timeline().model().geometry);
        let model = core.timeline().model();
        println!("timeline mode {:?} total {} fps {} rows {} first {} layers {:?}", model.mode, model.total, model.fps, model.row_count, model.first_row, model.layers.iter().map(|layer| (layer.index, text(core, &layer.name), layer.depth, layer.folder, layer.exposures.len())).collect::<Vec<_>>());
        println!("{:#?}", core.inspector().model());
        return;
    }
    if std::env::args().any(|arg| arg == "--pen") {
        no_pause.set(true);
        pen(&mut session, &mut turn, pace.unwrap_or(0.0));
        return;
    }
    let total = session.view().timeline.total.max(2);
    session.take_notice();

    // Seeks one at a time, each waited for: the latency of one frame change.
    let (mut to_tick, mut to_picture, mut turns) = (Vec::new(), Vec::new(), Vec::new());
    for step in 1..=60u32 {
        let tick = f64::from(step % total);
        let start = Instant::now();
        session.seek(tick);
        let (mut count, mut tick_at) = (0u32, None);
        loop {
            turn(&mut session);
            count += 1;
            if tick_at.is_none() && session.view().timeline.tick.floor() == tick {
                tick_at = Some(start.elapsed());
            }
            if tick_at.is_some() && session.shown_tick() == Some(tick) {
                break;
            }
            if start.elapsed() > Duration::from_secs(5) {
                break;
            }
        }
        to_tick.push(tick_at.unwrap_or(start.elapsed()).as_secs_f64() * 1000.0);
        to_picture.push(start.elapsed().as_secs_f64() * 1000.0);
        turns.push(f64::from(count));
    }
    let refused = session.take_notice();
    report("seek to playhead moved (ms)", &mut to_tick);
    report("seek to picture on show (ms)", &mut to_picture);
    report("loop turns per seek", &mut turns);
    println!("a refusal while seeking one at a time: {refused:?}");

    // A scrub: a new target every turn, as a drag sends them. How many distinct frames reach the screen?
    let start = Instant::now();
    let (mut shown, mut last, mut refusals) = (0u32, -1.0f64, 0u32);
    let mut why = String::new();
    let steps = 240u32;
    for step in 0..steps {
        session.seek(f64::from(step % total));
        turn(&mut session);
        if let Some(text) = session.take_notice() {
            refusals += 1;
            why = text;
        }
        if let Some(tick) = session.shown_tick().filter(|tick| *tick != last) {
            shown += 1;
            last = tick;
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("seek every turn: {steps} targets in {:.2} s ({:.0} per second sent), {shown} distinct frames shown ({:.0} per second, a new one on {:.0}% of turns), {refusals} refusals {why:?}", seconds, f64::from(steps) / seconds, f64::from(shown) / seconds, 100.0 * f64::from(shown) / f64::from(steps));
    for _ in 0..200 {
        turn(&mut session);
    }
    session.take_notice();

    // The same through the core's scrub command, which keeps the newest target while one is on its way.
    let start = Instant::now();
    let (mut shown, mut last, mut refusals) = (0u32, -1.0f64, 0u32);
    for step in 0..steps {
        session.scrub(if step == 0 { 0 } else { 1 }, f64::from(step % total));
        turn(&mut session);
        if let Some(text) = session.take_notice() {
            refusals += 1;
            why = text;
        }
        if let Some(tick) = session.shown_tick().filter(|tick| *tick != last) {
            shown += 1;
            last = tick;
        }
    }
    session.scrub(2, 0.0);
    let seconds = start.elapsed().as_secs_f64();
    println!("scrub command: {steps} targets in {:.2} s ({:.0} per second sent), {shown} distinct frames shown ({:.0} per second, a new one on {:.0}% of turns), {refusals} refusals", seconds, f64::from(steps) / seconds, f64::from(shown) / seconds, 100.0 * f64::from(shown) / f64::from(steps));
    for _ in 0..200 {
        turn(&mut session);
    }

    // The stage asked directly for a frame, as playback asks it: no document call, no timeline worker.
    let (mut direct, mut direct_turns) = (Vec::new(), Vec::new());
    for step in 1..=60u32 {
        let start = Instant::now();
        let tick = f64::from((step * 7) % total);
        session.show_frame(tick);
        let mut count = 0u32;
        loop {
            turn(&mut session);
            count += 1;
            if session.shown_tick() == Some(tick) || start.elapsed() > Duration::from_secs(5) {
                break;
            }
        }
        direct.push(start.elapsed().as_secs_f64() * 1000.0);
        direct_turns.push(f64::from(count));
    }
    report("stage asked directly, to picture on show (ms)", &mut direct);
    report("loop turns per direct frame", &mut direct_turns);
    let mut phases: [Vec<f64>; 7] = Default::default();
    for step in 1..=30u32 {
        let tick = f64::from((step * 11) % total);
        session.show_frame(tick);
        let start = Instant::now();
        loop {
            turn(&mut session);
            if session.shown_tick() == Some(tick) || start.elapsed() > Duration::from_secs(5) {
                break;
            }
        }
        if let Some(timings) = session.stage().and_then(|stage| stage.timings()) {
            for (phase, value) in phases.iter_mut().zip(timings) {
                phase.push(value);
            }
        }
    }
    if !phases[0].is_empty() {
        let names = ["from its request to its frame complete", "the frame built on the scheduler", "painting it, all of it", "  planning", "  pictures (uploads, decodes)", "  recording and submitting", "  waiting for the GPU"];
        for (name, values) in names.iter().zip(phases.iter_mut()) {
            report(&format!("  where it goes: {name} (ms)"), values);
        }
    }

    // One navigation input, then turns until its picture is on show: pan, zoom.
    let navigate = |session: &mut Session, name: &str, act: &dyn Fn(&mut Session, u32)| {
        let mut turns = Vec::new();
        for step in 0..40u32 {
            act(session, step);
            let Some(stage) = session.stage() else { return };
            let want = stage.view().expect("a view");
            let mut count = 0u32;
            loop {
                turn(session);
                count += 1;
                let shown = stage.artboard();
                let on_show = shown.is_some_and(|[x, y, ..]| (x - want.pan[0]).abs() < 0.01 && (y - want.pan[1]).abs() < 0.01);
                if on_show || count > 600 {
                    break;
                }
            }
            turns.push(f64::from(count));
        }
        report(&format!("{name}: turns from the input to its picture on show"), &mut turns);
    };
    navigate(&mut session, "pan", &|session, step| session.wheel(None, Some([if step % 2 == 0 { 8.0 } else { -8.0 }, 4.0]), [300.0, 200.0], Default::default()));
    navigate(&mut session, "zoom", &|session, step| session.zoom(if step % 2 == 0 { 1.1 } else { 1.0 / 1.1 }, [300.0, 200.0]));
    // Pan on every turn: how often a turn shows a newer view.
    let (mut moved, mut board) = (0u32, None);
    for step in 0..120u32 {
        session.wheel(None, Some([if step % 40 < 20 { 6.0 } else { -6.0 }, 0.0]), [300.0, 200.0], Default::default());
        turn(&mut session);
        let now = session.stage().and_then(|stage| stage.artboard());
        if now != board {
            moved += 1;
            board = now;
        }
    }
    println!("pan on every turn: a new view on show on {moved} of 120 turns");
    session.fit();
    for _ in 0..50 {
        turn(&mut session);
    }

    // Playback: what the timeline's view model does while it plays.
    session.seek(0.0);
    for _ in 0..200 {
        turn(&mut session);
    }
    session.toggle_play();
    let start = Instant::now();
    let (mut turns, mut pending, mut empty, mut ticks, mut last) = (0u32, 0u32, 0u32, 0u32, -1.0f64);
    let (mut pictures, mut picture) = (0u32, -1.0f64);
    let mut started = None;
    while start.elapsed() < Duration::from_secs(3) {
        turn(&mut session);
        if std::env::var_os("PROBE_TRACE").is_some() && start.elapsed() < Duration::from_millis(if std::env::var_os("PROBE_TRACE_ALL").is_some() { 3000 } else { 200 }) {
            let stats = session.stage().and_then(|stage| stage.measures()).and_then(|measures| measures.frames);
            let stats = stats.map(|s| format!("cache {} frames {:.1} MiB, queued {}, in flight {}, prepared {}, hits {}, discarded {}", s.cached_frames, s.cached_bytes as f64 / 1048576.0, s.queued, s.inflight, s.prepared, s.cache_hits, s.discarded)).unwrap_or_default();
            println!("  {:>5.1} ms: {:?} playhead {} shown {:?} ready {} {stats}", start.elapsed().as_secs_f64() * 1000.0, session.core().timeline().model().transport.state, session.view().timeline.tick, session.shown_tick(), session.stage_ready());
        }
        if started.is_none() && session.shown_tick().is_some_and(|tick| tick > 0.0) {
            started = Some(start.elapsed());
        }
        turns += 1;
        let view = session.view();
        if session.timeline_pending() {
            pending += 1;
        }
        if view.timeline.layers.is_empty() {
            empty += 1;
        }
        if let Some(tick) = session.shown_tick().filter(|tick| *tick != picture) {
            pictures += 1;
            picture = tick;
        }
        if view.timeline.tick.floor() != last {
            ticks += 1;
            last = view.timeline.tick.floor();
        }
    }
    let [woken, frame, draw, count] = spent.get();
    let start = Instant::now();
    for _ in 0..200 {
        std::hint::black_box(session.view());
    }
    println!("a turn on the interface thread: wake {:.2} ms, frame() {:.2} ms, prepare+present+submit {:.2} ms; reading the view data {:.2} ms", woken / count, frame / count, draw / count, start.elapsed().as_secs_f64() * 1000.0 / 200.0);
    println!("playback showed its second frame {:.0} ms after Play", started.map_or(f64::NAN, |at| at.as_secs_f64() * 1000.0));
    println!("playing 3 s at {:.0} fps: {turns} turns, playhead changed {ticks} times, {pictures} pictures shown, timeline pending on {pending} turns, its layers empty on {empty} turns", session.view().timeline.fps);
    session.toggle_play();
    for _ in 0..200 {
        turn(&mut session);
    }

    // Playback while the view moves on every turn: two kinds of demand overlap, as they do in a window while a
    // person pans during playback or a heavy picture takes longer than a refresh.
    session.seek(0.0);
    for _ in 0..200 {
        turn(&mut session);
    }
    session.toggle_play();
    let start = Instant::now();
    let (mut pictures, mut picture, mut views, mut board) = (0u32, -1.0f64, 0u32, None);
    let mut step = 0u32;
    while start.elapsed() < Duration::from_secs(3) {
        step += 1;
        session.wheel(None, Some([if step % 40 < 20 { 6.0 } else { -6.0 }, 0.0]), [300.0, 200.0], Default::default());
        turn(&mut session);
        if let Some(tick) = session.shown_tick().filter(|tick| *tick != picture) {
            pictures += 1;
            picture = tick;
        }
        let now = session.view().artboard;
        if now != board {
            views += 1;
            board = now;
        }
    }
    println!("playing 3 s while panning every turn: {pictures} pictures shown, the view moved on show {views} times in {step} turns, playhead at frame {}", session.view().timeline.tick.floor() as i64 + 1);
    session.toggle_play();
    for _ in 0..200 {
        turn(&mut session);
    }

    // Dragging a joint and a figure, through the pointer events the interface sends: a press on a handle of the picture
    // on show, its pick, then a move on every turn. How many turns from a move to its picture on show?
    use trial_shell::{Keys, MouseButton, Phase};
    let marks = session.stage().map(|stage| stage.marks()).unwrap_or_default();
    let inside = |at: [f32; 2]| at[0] > 60.0 && at[1] > 60.0 && at[0] < 1000.0 && at[1] < 500.0;
    let joint = marks.iter().find(|mark| mark.joint >= 0 && inside(mark.at)).copied();
    let figure = marks.iter().find(|mark| mark.joint < 0 && inside(mark.at)).copied();
    for (name, mark) in [("drag a joint", joint), ("drag a figure", figure)] {
        let Some(mark) = mark else {
            println!("{name}: no handle on show to press");
            continue;
        };
        let at = [f64::from(mark.at[0]), f64::from(mark.at[1])];
        let undo = |session: &Session| session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.history.undo)).unwrap_or(0);
        let before = undo(&session);
        session.pointer(Phase::Down, MouseButton::Left, at, Keys::default());
        let mut waited = 0;
        while session.core().tools_pending() && waited < 600 {
            turn(&mut session);
            waited += 1;
        }
        let mut turns = Vec::new();
        for step in 1..=40u32 {
            let to = [at[0] + f64::from(step) * 2.0, at[1] + f64::from(step)];
            session.pointer(Phase::Move, MouseButton::Left, to, Keys::default());
            let mut count = 0u32;
            loop {
                turn(&mut session);
                count += 1;
                if session.stage_ready() || count > 600 {
                    break;
                }
            }
            turns.push(f64::from(count));
        }
        session.pointer(Phase::Up, MouseButton::Left, [at[0] + 80.0, at[1] + 40.0], Keys::default());
        for _ in 0..100 {
            turn(&mut session);
        }
        println!("{name}: its pick took {waited} turns, history entries added {}", undo(&session) - before);
        report(&format!("{name}: turns from a move to its picture on show"), &mut turns);
    }

    // Dragging the root of a figure that has figures joined to it: on every move the joined figures' handles move
    // with the root's on the same turn (the session moves them all; nothing waits for the release). Then an IK drag:
    // a chain of two turned on at a joint with a segment beyond it, dragged, and on every move the stage's frame is the
    // one a second session makes from the same calls today's editor makes (`select`, `beginDrag`, `poseJoint`).
    {
        use trial_shell::core::commands::Command;
        use trial_shell::core::engine::{Obj, Value};
        let number = |value: Option<&Value>| value.and_then(Value::as_f64);
        let frame_objects = |session: &Session| -> Vec<Value> {
            session.core().documents.active().and_then(|doc| doc.frame_records().ok()).and_then(|frame| frame.get("objects").and_then(|objects| objects.elements().map(|items| items.iter().collect()))).unwrap_or_default()
        };
        let undo = |session: &Session| session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.history.undo)).unwrap_or(0);
        // Each move, then turns until its picture is on show: the turns, the milliseconds from the move to the picture
        // on show, and the interface thread's time in the move's own dispatch.
        macro_rules! follow {
            ($to:expr, $turns:expr, $wall:expr, $dispatch:expr) => {{
                let at = Instant::now();
                session.pointer(Phase::Move, MouseButton::Left, $to, Keys::default());
                $dispatch.push(at.elapsed().as_secs_f64() * 1000.0);
                let mut count = 0u32;
                loop {
                    turn(&mut session);
                    count += 1;
                    if session.stage_ready() || count > 600 { break; }
                }
                $turns.push(f64::from(count));
                $wall.push(at.elapsed().as_secs_f64() * 1000.0);
            }};
        }
        // At the first frame, where a scene shows its characters (the last may hold only effects).
        let playhead = session.view().timeline.tick;
        let selected = session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.selection.uids.clone())).unwrap_or_default();
        session.seek(0.0);
        for _ in 0..400 { turn(&mut session); if session.stage_ready() && !session.timeline_pending() { break; } }
        for _ in 0..20 { turn(&mut session); }
        // Anywhere on the stage (1088 by 564), clear of its edges.
        let inside = |at: [f32; 2]| at[0] > 8.0 && at[1] > 8.0 && at[0] < 1080.0 && at[1] < 556.0;
        let objects = frame_objects(&session);
        let joined_to = |uid: u32| -> Vec<u32> {
            objects.iter().filter(|object| number(object.path(&["join", "target_unique_id"])) == Some(f64::from(uid)))
                .filter_map(|object| number(object.get("unique_id")).map(|uid| uid as u32)).collect()
        };
        let marks = session.stage().map(|stage| stage.marks()).unwrap_or_default();
        let root = marks.iter().filter(|mark| mark.joint < 0 && inside(mark.at)).map(|mark| (*mark, joined_to(mark.uid))).filter(|(_, joined)| !joined.is_empty()).max_by_key(|(_, joined)| joined.len());
        match root {
            None => println!("drag a root with joined figures: no figure on show has figures joined to it ({} of the frame's {} figures are joined to another)",
                objects.iter().filter(|object| object.get("join").is_some_and(|join| !join.is_null())).count(), objects.len()),
            Some((mark, joined)) => {
                let at = [f64::from(mark.at[0]), f64::from(mark.at[1])];
                let of = |session: &Session, uid: u32| -> Vec<[f32; 2]> { session.stage().map(|stage| stage.marks()).unwrap_or_default().into_iter().filter(|m| m.uid == uid).map(|m| m.at).collect() };
                let before: Vec<Vec<[f32; 2]>> = joined.iter().map(|&uid| of(&session, uid)).collect();
                let history = undo(&session);
                session.pointer(Phase::Down, MouseButton::Left, at, Keys::default());
                let mut waited = 0;
                while session.core().tools_pending() && waited < 600 { turn(&mut session); waited += 1; }
                let (mut turns, mut wall, mut dispatch) = (Vec::new(), Vec::new(), Vec::new());
                let (mut together, mut moves) = (0u32, 0u32);
                for step in 1..=40u32 {
                    let delta = [f64::from(step) * 2.0, f64::from(step)];
                    follow!([at[0] + delta[0], at[1] + delta[1]], turns, wall, dispatch);
                    moves += 1;
                    // On the turn the root's handle shows the move, every joined figure's handles show it too.
                    let near = |a: [f32; 2], b: [f64; 2]| (f64::from(a[0]) - b[0]).abs() < 0.05 && (f64::from(a[1]) - b[1]).abs() < 0.05;
                    let root_moved = of(&session, mark.uid).first().is_some_and(|now| near(*now, [at[0] + delta[0], at[1] + delta[1]]));
                    let all = joined.iter().zip(&before).all(|(&uid, was)| {
                        let now = of(&session, uid);
                        now.len() == was.len() && now.iter().zip(was).all(|(now, was)| near(*now, [f64::from(was[0]) + delta[0], f64::from(was[1]) + delta[1]]))
                    });
                    if root_moved && all { together += 1; }
                }
                session.pointer(Phase::Up, MouseButton::Left, [at[0] + 80.0, at[1] + 40.0], Keys::default());
                for _ in 0..100 { turn(&mut session); }
                println!("drag a root with {} joined figures: its pick took {waited} turns; joined handles moved with the root on the move's own picture on {together} of {moves} moves; history entries added {}", joined.len(), undo(&session) - history);
                report("drag a root with joined figures: turns from a move to its picture on show", &mut turns);
                report("drag a root with joined figures: ms from a move to its picture on show", &mut wall);
                report("drag a root with joined figures: ms of the move's dispatch on the interface thread", &mut dispatch);
            }
        }

        'ik: {
        // The IK drag, on the figure on show with a joint that has a parent and a segment beyond it.
        let marks = session.stage().map(|stage| stage.marks()).unwrap_or_default();
        let records = session.core().documents.active().and_then(|doc| doc.records().ok().cloned());
        let segments_of = |uid: u32| -> Vec<(f64, f64)> {
            let Some(records) = &records else { return Vec::new() };
            let Some(object) = objects.iter().find(|object| number(object.get("unique_id")) == Some(f64::from(uid))) else { return Vec::new() };
            let kind = number(object.get("figure_type_id"));
            records.get("figure_types").and_then(|types| types.elements().map(|items| items.iter().collect::<Vec<Value>>())).unwrap_or_default().into_iter()
                .find(|figure| number(figure.get("figure_type_id")) == kind)
                .and_then(|figure| figure.get("segments").and_then(|s| s.elements().map(|items| items.iter().collect::<Vec<Value>>())))
                .unwrap_or_default().into_iter().map(|s| (number(s.get("segment_id")).unwrap_or(-1.0), number(s.get("parent_id")).unwrap_or(-1.0))).collect()
        };
        // (uid, joint, the segment beyond it)
        // Any joint on show between a parent segment and one beyond it; a figure joined to none first.
        let free = |uid: u32| objects.iter().any(|o| number(o.get("unique_id")) == Some(f64::from(uid)) && o.get("join").is_none_or(Value::is_null));
        let candidate = |mark: &&trial_shell::core::stage::Mark| -> Option<(u32, i32, i32)> {
            let segments = segments_of(mark.uid);
            let &(id, parent) = segments.get(usize::try_from(mark.joint).ok()?)?;
            let beyond = segments.iter().position(|&(_, p)| p == id)?;
            segments.iter().any(|&(other, _)| other == parent).then_some((mark.uid, mark.joint, beyond as i32))
        };
        let id = session.core().documents.active().map(|doc| doc.id()).unwrap();
        let call = |documents: &mut trial_shell::core::documents::Documents, id, method: &str, args: &[Value]| -> Result<Value, String> {
            documents.call(id, method, args, &Value::Null).map_err(|error| error.to_string())?.result.map_err(|error| format!("{error:?}"))
        };
        let object = |fields: &[(&str, Value)]| { let mut object = Obj::new(); for (key, value) in fields { object.set(key, value.clone()); } Value::object(object) };
        let select = |uid: u32, joint: i32| [Value::Num(f64::from(uid)), Value::Num(f64::from(joint)), object(&[("toggle", Value::Bool(false)), ("add", Value::Bool(false))])];
        let joints: Vec<_> = marks.iter().filter(|mark| mark.joint >= 0 && inside(mark.at)).collect();
        let mut chosen = joints.iter().filter(|mark| free(mark.uid)).find_map(candidate).or_else(|| joints.iter().find_map(candidate));
        // An unselected figure shows its origin only: select the figures on show one by one until one shows a joint.
        for origin in marks.iter().filter(|mark| mark.joint < 0 && inside(mark.at) && free(mark.uid)) {
            if chosen.is_some() { break; }
            let _ = call(&mut session.core_mut().documents, id, "select", &select(origin.uid, -1));
            session.send(Command::Wake { now: session.now() });
            for _ in 0..200 { turn(&mut session); if session.stage_ready() && !session.core().tools_pending() { break; } }
            let shown = session.stage().map(|stage| stage.marks()).unwrap_or_default();
            chosen = shown.iter().filter(|mark| mark.uid == origin.uid && mark.joint >= 0 && inside(mark.at)).find_map(|mark| candidate(&mark));
        }
        let Some((uid, joint, beyond)) = chosen else {
            println!("ik drag: no figure on show with a joint between a parent and a child");
            break 'ik;
        };
        call(&mut session.core_mut().documents, id, "select", &select(uid, joint)).expect("the joint is selected");
        let enabled = call(&mut session.core_mut().documents, id, "setNodeIK", &[object(&[("enabled", Value::Bool(true)), ("chainLength", Value::Num(2.0))])]);
        session.send(Command::Wake { now: session.now() });
        for _ in 0..200 { turn(&mut session); if session.stage_ready() && !session.core().tools_pending() { break; } }
        // The reference: the document as it is now, in a session of its own at the same playhead.
        let snapshot = session.core().documents.active().and_then(|doc| doc.records().ok().map(trial_shell::core::engine::json::to_string)).unwrap_or_default();
        let tick = session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.tick)).unwrap_or(0.0);
        let engine = trial_shell::core::engine::Engine::new(|| 0.0, trial_shell::core::engine::Budgets::for_device(None));
        let prepared = trial_shell::core::documents::PreparedDocument::open_bytes(&engine, snapshot.into_bytes().into(), "Reference.json", &|| false).expect("the reference opens");
        let mut reference = trial_shell::core::documents::Documents::new();
        let reference_id = reference.open(prepared).map_err(|(error, _)| error).expect("the reference opens");
        call(&mut reference, reference_id, "seek", &[Value::Num(tick)]).expect("the reference seeks");
        let marks = session.stage().map(|stage| stage.marks()).unwrap_or_default();
        let Some(mark) = marks.iter().find(|mark| mark.uid == uid && mark.joint == joint).copied() else {
            println!("ik drag: the joint's handle is not on show");
            break 'ik;
        };
        let stage = session.stage().unwrap();
        let at = [f64::from(mark.at[0]), f64::from(mark.at[1])];
        let start = stage.stage_to_document(at).unwrap();
        let zoom = stage.view().unwrap().zoom;
        let angle = |documents: &mut trial_shell::core::documents::Documents, id| {
            let shown = documents.shown_scene(id)?;
            let object = shown.scene.objects.iter().find(|object| object.uid == uid)?;
            let (a, b) = (object.starts[beyond as usize], object.ends[beyond as usize]);
            Some((b[1] - a[1]).atan2(b[0] - a[0]))
        };
        let first = angle(&mut session.core_mut().documents, id);
        let history = undo(&session);
        session.pointer(Phase::Down, MouseButton::Left, at, Keys::default());
        let mut waited = 0;
        while session.core().tools_pending() && waited < 600 { turn(&mut session); waited += 1; }
        call(&mut reference, reference_id, "select", &select(uid, joint)).expect("the reference selects");
        call(&mut reference, reference_id, "beginDrag", &[Value::str("Pose joint")]).expect("the reference begins");
        let (mut turns, mut wall, mut dispatch) = (Vec::new(), Vec::new(), Vec::new());
        let (mut same, mut moves, mut drift, mut posed) = (0u32, 0u32, 0.0f64, 0u32);
        let posed_from = session.core_mut().documents.shown_scene(id).and_then(|shown| shown.scene.objects.iter().find(|object| object.uid == uid).map(|object| (object.root, object.starts.clone(), object.ends.clone())));
        for step in 1..=40u32 {
            let to = [at[0] + 30.0 * (f64::from(step) / 6.0).sin(), at[1] - f64::from(step) * 1.5];
            follow!(to, turns, wall, dispatch);
            moves += 1;
            let p = stage.stage_to_document(to).unwrap();
            let options = object(&[("stretch", Value::Bool(false)), ("isolate", Value::Bool(false)), ("snapTolerance", Value::Num(6.0 / zoom)), ("alternate", Value::Bool(false)), ("depth", Value::Bool(false)), ("pixel", Value::Num(1.0 / zoom)), ("anchor", object(&[("x", Value::Num(start[0])), ("y", Value::Num(start[1]))]))]);
            let refused = call(&mut reference, reference_id, "poseJoint", &[Value::Num(p[0]), Value::Num(p[1]), options]);
            if refused.is_err() { println!("  ik reference refused a move: {refused:?}"); }
            // What is drawn of the figure: every joint where the session puts it, in both sessions.
            let geometry = |documents: &mut trial_shell::core::documents::Documents, id| documents.shown_scene(id).and_then(|shown| shown.scene.objects.iter().find(|object| object.uid == uid).map(|object| (object.root, object.starts.clone(), object.ends.clone())));
            let ours = geometry(&mut session.core_mut().documents, id);
            if ours.is_some() && ours == geometry(&mut reference, reference_id) && angle(&mut session.core_mut().documents, id) == angle(&mut reference, reference_id) { same += 1; }
            if ours.as_ref().zip(posed_from.as_ref()).is_some_and(|(now, from)| now.2[joint as usize] != from.2[joint as usize]) { posed += 1; }
            if let (Some(first), Some(now)) = (first, angle(&mut session.core_mut().documents, id)) { drift = drift.max((now - first).abs()); }
        }
        session.pointer(Phase::Up, MouseButton::Left, [at[0] + 10.0, at[1] - 60.0], Keys::default());
        for _ in 0..100 { turn(&mut session); }
        println!("ik drag (figure {uid}, joint {joint}, chain of 2{}): its pick took {waited} turns; the joint moved on {posed} of {moves} moves; every joint of the figure and the angle beyond the chain equal today's on {same} of {moves} moves (that angle drifted at most {drift:.2e} rad); history entries added {}",
            enabled.err().map(|why| format!(", IK refused: {why}")).unwrap_or_default(), undo(&session) - history);
        report("ik drag: turns from a move to its picture on show", &mut turns);
        report("ik drag: ms from a move to its picture on show", &mut wall);
        report("ik drag: ms of the move's dispatch on the interface thread", &mut dispatch);
        }
        // The cases after these run where the playhead was, with the figures selected that were.
        session.seek(playhead);
        for _ in 0..400 { turn(&mut session); if session.stage_ready() && !session.timeline_pending() { break; } }
        if let Some(id) = session.core().documents.active().map(|doc| doc.id()) {
            let _ = session.core_mut().documents.call(id, "selectMany", &[Value::array(selected.iter().map(|&uid| Value::Num(f64::from(uid))).collect())], &Value::Null);
            session.send(Command::Wake { now: session.now() });
        }
        for _ in 0..400 { turn(&mut session); if session.stage_ready() && !session.timeline_pending() { break; } }
    }

    // Build: the figure just dragged is selected; the workspace switch binds Build to it. Edit joints drags a joint of
    // it (no pick worker: the press is answered on its turn from the handles on show), then Line draws from a joint.
    use trial_shell::core::builder::{Event as BuildEvent, Tool as BuildTool};
    use trial_shell::core::commands::Command;
    session.take_notice();
    session.host_mut().shell_event(trial_shell::core::shell::Event::Workspace(trial_shell::core::shell::workspace::Workspace::Build));
    for _ in 0..100 {
        turn(&mut session);
    }
    let bound = session.core().builder().bound_uid();
    println!("build: entered {}, bound to figure {bound:?}, {} parts", session.core().builder().active(), session.core().builder().model().tree.parts);
    let undo = |session: &Session| session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.history.undo)).unwrap_or(0);
    let joint_of = |session: &Session| session.stage().map(|stage| stage.marks()).unwrap_or_default().into_iter().find(|mark| Some(mark.uid) == bound && mark.joint >= 0 && inside(mark.at));
    for (name, tool) in [("build: drag a joint (Edit joints)", BuildTool::Rig), ("build: draw a line from a joint", BuildTool::Line)] {
        session.send(Command::Build(BuildEvent::Tool(tool)));
        for _ in 0..20 {
            turn(&mut session);
        }
        let Some(mark) = joint_of(&session) else {
            println!("{name}: no joint of the bound figure on show");
            continue;
        };
        let at = [f64::from(mark.at[0]), f64::from(mark.at[1])];
        let before = undo(&session);
        session.pointer(Phase::Down, MouseButton::Left, at, Keys::default());
        turn(&mut session);
        let (mut turns, mut same) = (Vec::new(), 0u32);
        for step in 1..=40u32 {
            let to = [at[0] + f64::from(step) * 2.0, at[1] + f64::from(step)];
            session.pointer(Phase::Move, MouseButton::Left, to, Keys { alt: true, ..Keys::default() });
            // The construction preview is the builder's model: it is current on the move's own turn, or never.
            if tool == BuildTool::Line && session.core().builder().model().preview.band.is_some_and(|(_, end)| {
                let stage = session.stage().and_then(|stage| stage.view().zip(stage.canvas()));
                stage.is_some_and(|(view, canvas)| { let p = view.document_to_stage(end, canvas, None); (p[0] - to[0]).abs() < 0.01 && (p[1] - to[1]).abs() < 0.01 })
            }) {
                same += 1;
            }
            let mut count = 0u32;
            loop {
                turn(&mut session);
                count += 1;
                if session.stage_ready() || count > 600 {
                    break;
                }
            }
            turns.push(f64::from(count));
        }
        session.pointer(Phase::Up, MouseButton::Left, [at[0] + 80.0, at[1] + 40.0], Keys { alt: true, ..Keys::default() });
        for _ in 0..100 {
            turn(&mut session);
        }
        println!("{name}: history entries added {}, a notice {:?}", undo(&session) - before, session.take_notice());
        if tool == BuildTool::Line {
            println!("{name}: the line's preview was at the pointer on the move's own turn {same} of 40 times");
        }
        report(&format!("{name}: turns from a move to its picture on show"), &mut turns);
    }

    // Leave Build, its edits undone, for the Animate cases below on the scene as it was.
    session.send(Command::Build(BuildEvent::RequestExit));
    for _ in 0..20 {
        turn(&mut session);
    }
    session.send(Command::Build(BuildEvent::Answer(trial_shell::core::builder::Exit::Discard)));
    session.host_mut().shell_event(trial_shell::core::shell::Event::Workspace(trial_shell::core::shell::workspace::Workspace::Animate));
    for _ in 0..100 {
        turn(&mut session);
    }
    // Discarding a large figure's edits keeps the document on its worker a while; the cases below begin once it is free
    // (a press before then would wait its turn, and the probe would measure the wait).
    let mut settled = 0;
    while settled < 3000 && (session.core().documents.active().is_some_and(|doc| doc.view().is_err()) || session.core().waiting_pointers() > 0 || session.core().waiting() > 0) {
        turn(&mut session);
        settled += 1;
    }
    println!("build: left {}, the document free after {settled} more turns, a notice {:?}", !session.core().builder().active(), session.take_notice());

    // A middle-button drag pans: turns from each move to its view's picture on show.
    {
        let mut turns = Vec::new();
        let at = [540.0, 280.0];
        session.pointer(Phase::Down, MouseButton::Middle, at, Keys::default());
        for step in 1..=40u32 {
            session.pointer(Phase::Move, MouseButton::Middle, [at[0] + f64::from(step % 20) * 3.0, at[1]], Keys::default());
            let Some(stage) = session.stage() else { break };
            let want = stage.view().expect("a view");
            let mut count = 0u32;
            loop {
                turn(&mut session);
                count += 1;
                let on_show = stage.artboard().is_some_and(|[x, y, ..]| (x - want.pan[0]).abs() < 0.01 && (y - want.pan[1]).abs() < 0.01);
                if on_show || count > 600 { break; }
            }
            turns.push(f64::from(count));
        }
        session.pointer(Phase::Up, MouseButton::Middle, at, Keys::default());
        report("middle-button pan: turns from a move to its picture on show", &mut turns);
        session.fit();
        for _ in 0..50 { turn(&mut session); }
    }

    // A marquee from empty canvas: it is drawn from the press's own state, so a move shows in the turn it arrives; the
    // release asks the tools worker which figures it takes. Turns from the release to the selection.
    {
        use trial_shell::core::commands::{Command, CommandId};
        session.send(Command::Run(CommandId::ZoomOut));
        session.send(Command::Run(CommandId::ZoomOut));
        for _ in 0..50 { turn(&mut session); }
        let corner = [6.0, 6.0];
        session.pointer(Phase::Down, MouseButton::Left, corner, Keys::default());
        let mut waited = 0;
        while session.core().tools_pending() && waited < 600 { turn(&mut session); waited += 1; }
        let mut shown = 0u32;
        for step in 1..=40u32 {
            let to = [corner[0] + f64::from(step) * 26.0, corner[1] + f64::from(step) * 14.0];
            session.pointer(Phase::Move, MouseButton::Left, to, Keys::default());
            let over = session.core().stage_overlay().over;
            if over.first().is_some_and(|quad| (quad.rect[2] - (to[0] - corner[0]) as f32).abs() < 0.5) { shown += 1; }
            turn(&mut session);
        }
        let selected = |session: &Session| session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.selection.uids.len())).unwrap_or(0);
        session.pointer(Phase::Up, MouseButton::Left, [corner[0] + 1040.0, corner[1] + 560.0], Keys::default());
        let start = Instant::now();
        let mut count = 0u32;
        while selected(&session) == 0 && count < 600 { turn(&mut session); count += 1; }
        println!("marquee: the rectangle followed the pointer on the move's own turn {shown} of 40 times; the release selected {} figures after {count} turns ({:.0} ms)", selected(&session), start.elapsed().as_secs_f64() * 1000.0);
        session.fit();
        for _ in 0..50 { turn(&mut session); }
    }

    // The Tweener: a press on a figure, then a sideways drag; each move is one session call and the stage draws the
    // session's frame. Turns from a move to its picture on show, and the history entries a drag adds.
    {
        use trial_shell::core::commands::Command;
        use trial_shell::core::stage::{Event, Tool};
        session.send(Command::Stage(Event::Tool(Tool::Tweener)));
        let marks = session.stage().map(|stage| stage.marks()).unwrap_or_default();
        if let Some(mark) = marks.iter().find(|mark| mark.joint < 0 && inside(mark.at)).copied() {
            let at = [f64::from(mark.at[0]), f64::from(mark.at[1])];
            let undo = |session: &Session| session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.history.undo)).unwrap_or(0);
            let before = undo(&session);
            session.take_notice();
            session.pointer(Phase::Down, MouseButton::Left, at, Keys::default());
            let mut waited = 0;
            while session.core().tools_pending() && waited < 600 { turn(&mut session); waited += 1; }
            let mut turns = Vec::new();
            for step in 1..=40u32 {
                session.pointer(Phase::Move, MouseButton::Left, [at[0] + f64::from(step) * 3.0, at[1]], Keys::default());
                let mut count = 0u32;
                loop {
                    turn(&mut session);
                    count += 1;
                    if session.stage_ready() || count > 600 { break; }
                }
                turns.push(f64::from(count));
            }
            session.pointer(Phase::Up, MouseButton::Left, [at[0] + 120.0, at[1]], Keys::default());
            for _ in 0..100 { turn(&mut session); }
            let refused = session.take_notice();
            println!("tweener drag: its pick took {waited} turns, history entries added {}{}", undo(&session) - before, refused.map(|why| format!(" (the session said: {why})")).unwrap_or_default());
            report("tweener drag: turns from a move to its picture on show", &mut turns);
        } else {
            println!("tweener drag: no figure on show to press");
        }
        session.send(Command::Stage(Event::Tool(Tool::Select)));
    }
}

/// The pen in the Draw workspace: strokes of pen samples at 240 Hz, pushed by a thread into the platform's input queue as
/// the `WM_POINTER` source pushes them, while the loop turns at the display's pace. For each sample: the time from its
/// push to the end of the turn whose ink holds it (the turn whose render pass draws it), and in turns; samples that
/// never became ink are dropped. Then the time from the lift to the committed stroke's picture on show.
fn pen(session: &mut Session, turn: &mut dyn FnMut(&mut Session), pace: f64) {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use trial_shell::core::services::input::{InputEvent, InputQueue, PenButtons, PenSample, Phase, SampleFlags, Tool, Valid};
    session.host_mut().shell_event(trial_shell::core::shell::Event::Workspace(trial_shell::core::shell::workspace::Workspace::Draw));
    let queue = InputQueue::new();
    let progress = session.host().progress();
    queue.set_waker(Arc::new(move || progress.notify()));
    session.host_mut().core.set_pen_queue(queue.clone());
    for _ in 0..30 {
        turn(session);
    }
    session.take_notice();
    // When each sample was pushed, by its time stamp.
    let pushed: Arc<Mutex<HashMap<u64, (Instant, u64)>>> = Arc::default();
    // Turns begun so far: a sample pushed while turn k ran (or after it) is on time when it is ink by the end of turn k + 1.
    let begun = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (mut latency, mut turns, mut commit, mut work) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut sent, mut inked) = (0usize, 0usize);
    for stroke in 0..6u32 {
        let feeder = {
            let (queue, pushed, begun) = (queue.clone(), pushed.clone(), begun.clone());
            std::thread::spawn(move || {
                let period = Duration::from_secs_f64(1.0 / 240.0);
                let begin = Instant::now();
                let count = 360u32;
                for i in 0..=count {
                    let at = begin + period * i;
                    while Instant::now() < at {
                        std::thread::sleep(Duration::from_micros(250));
                    }
                    let t = f64::from(i) / f64::from(count);
                    let angle = t * std::f64::consts::TAU * 1.5 + f64::from(stroke);
                    let x = 544.0 + (160.0 + 40.0 * f64::from(stroke)) * angle.cos() * (0.4 + 0.6 * t);
                    let y = 282.0 + 160.0 * angle.sin() * (0.4 + 0.6 * t);
                    let time_ns = started_ns(begin) + u64::from(stroke) * 10_000_000_000 + u64::from(i) * 4_166_667;
                    let mut sample = PenSample::at(time_ns, 7, Tool::Pen, x, y);
                    sample.phase = if i == 0 { Phase::Down } else if i == count { Phase::Up } else { Phase::Move };
                    sample.buttons = if i == count { PenButtons::NONE } else { PenButtons::TIP };
                    sample.pressure = if i == count { 0.0 } else { (0.3 + 0.6 * (t * std::f64::consts::PI).sin()) as f32 };
                    sample.valid = Valid::PRESSURE.with(Valid::TILT);
                    sample.flags = SampleFlags::NONE;
                    pushed.lock().unwrap().insert(time_ns, (Instant::now(), begun.load(std::sync::atomic::Ordering::SeqCst)));
                    queue.push(InputEvent::Sample(sample));
                }
                count as usize
            })
        };
        let mut seen: HashMap<u64, ()> = HashMap::new();
        let mut done_at = None;
        loop {
            begun.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let turn_start = Instant::now();
            turn(session);
            work.push(turn_start.elapsed().as_secs_f64() * 1000.0);
            let now = Instant::now();
            if let Some(ink) = session.core().draw().ink() {
                for stroke_ink in &ink.strokes {
                    for point in stroke_ink.paths.first().into_iter().flatten() {
                        if seen.insert(point.time_ns, ()).is_none()
                            && let Some((at, when)) = pushed.lock().unwrap().get(&point.time_ns).copied()
                        {
                            latency.push(now.duration_since(at).as_secs_f64() * 1000.0);
                            turns.push((begun.load(std::sync::atomic::Ordering::SeqCst) - when) as f64);
                        }
                    }
                }
            }
            // The display's pace: the rest of the refresh interval.
            let until = turn_start + Duration::from_secs_f64(pace / 1000.0);
            while Instant::now() < until {
                std::thread::sleep(Duration::from_micros(200));
            }
            if feeder.is_finished() && done_at.is_none() {
                done_at = Some(Instant::now());
            }
            if let Some(done) = done_at {
                let draw = session.core().draw();
                if !draw.busy() && draw.ink().is_none_or(|ink| ink.strokes.is_empty()) {
                    commit.push(done.elapsed().as_secs_f64() * 1000.0);
                    break;
                }
                if done.elapsed() > Duration::from_secs(20) {
                    println!("pen: stroke {stroke} never reached the picture");
                    break;
                }
            }
        }
        let count = feeder.join().unwrap_or(0);
        sent += count;
        inked += seen.len();
        pushed.lock().unwrap().clear();
    }
    let late = turns.iter().filter(|t| **t > 1.0).count();
    println!("pen: turns from a sample to its ink: {} by the next refresh, {late} later", turns.len() - late);
    report("pen: turns from a sample to its ink", &mut turns);
    let stats = session.core().draw().stats();
    let undo = session.core().documents.active().and_then(|doc| doc.view().ok().map(|view| view.history.undo)).unwrap_or(0);
    println!("pen at 240 Hz, a turn per {pace} ms: {sent} samples sent, {inked} inked, {} dropped; {} strokes committed, history depth {undo}", sent.saturating_sub(inked), stats.commits);
    report_p99("pen: sample to its ink on show, ms", &mut latency, pace);
    report("pen: a turn on the interface thread while drawing (render included), ms", &mut work);
    report("pen: lift to the stroke's committed picture on show, ms", &mut commit);
    println!("pen: last commit on the interface thread {:.2} ms, its cel encoded on the worker in {:.2} ms; samples the worker refused {}", stats.commit_ms, stats.encode_ms, stats.refused);
}

/// A sample's time stamp base: nanoseconds since the probe's process began, as a monotonic clock would give.
fn started_ns(at: Instant) -> u64 {
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    at.duration_since(*ORIGIN.get_or_init(Instant::now)).as_nanos() as u64 + 1_000_000_000
}

fn report_p99(name: &str, values: &mut [f64], pace: f64) {
    if values.is_empty() {
        println!("{name}: nothing measured");
        return;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    let within = values.iter().filter(|v| **v <= pace + 0.5).count();
    println!("{name}: median {:.2}, p95 {:.2}, p99 {:.2}, max {:.2}; {} of {} by the next refresh ({:.1}%)", at(0.5), at(0.95), at(0.99), at(1.0), within, values.len(), 100.0 * within as f64 / values.len() as f64);
}

fn report(name: &str, values: &mut [f64]) {
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    println!("{name}: median {:.1}, p95 {:.1}, max {:.1}", at(0.5), at(0.95), at(1.0));
}

fn text(core: &trial_shell::core::app::Core, label: &trial_shell::core::i18n::Label) -> String {
    core.presentation().label(label)
}
