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
        }
        lap(2);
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
            println!("  {:>5.1} ms: {:?} playhead {} shown {:?} ready {}", start.elapsed().as_secs_f64() * 1000.0, session.core().timeline().model().transport.state, session.view().timeline.tick, session.shown_tick(), session.stage_ready());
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
            let (_, over) = session.core().stage_overlay();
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

fn report(name: &str, values: &mut [f64]) {
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    println!("{name}: median {:.1}, p95 {:.1}, max {:.1}", at(0.5), at(0.95), at(1.0));
}

fn text(core: &trial_shell::core::app::Core, label: &trial_shell::core::i18n::Label) -> String {
    core.presentation().label(label)
}
