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
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("an adapter");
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
    let mut turn = |session: &mut Session| {
        session.woken(Waker::noop());
        session.frame();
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
    while !(session.stage_ready() && !session.timeline_pending()) {
        turn(&mut session);
        assert!(opened.elapsed() < Duration::from_secs(60), "the project never showed");
    }
    println!("open to first picture: {:.0} ms", opened.elapsed().as_secs_f64() * 1000.0);
    for _ in 0..50 {
        turn(&mut session);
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
            if tick_at.is_some() && session.stage_ready() && !session.timeline_pending() {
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
    let steps = 240u32;
    for step in 0..steps {
        session.seek(f64::from(step % total));
        turn(&mut session);
        if session.take_notice().is_some() {
            refusals += 1;
        }
        let tick = session.view().timeline.tick.floor();
        if session.stage_ready() && tick != last {
            shown += 1;
            last = tick;
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("seek every turn: {steps} targets in {:.2} s ({:.0} per second sent), {shown} distinct frames shown ({:.0} per second), {refusals} refusals", seconds, f64::from(steps) / seconds, f64::from(shown) / seconds);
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
        if session.take_notice().is_some() {
            refusals += 1;
        }
        let tick = session.view().timeline.tick.floor();
        if session.stage_ready() && tick != last {
            shown += 1;
            last = tick;
        }
    }
    session.scrub(2, 0.0);
    let seconds = start.elapsed().as_secs_f64();
    println!("scrub command: {steps} targets in {:.2} s ({:.0} per second sent), {shown} distinct frames shown ({:.0} per second), {refusals} refusals", seconds, f64::from(steps) / seconds, f64::from(shown) / seconds);
    for _ in 0..200 {
        turn(&mut session);
    }

    // The stage asked directly for a frame, as playback asks it: no document call, no timeline worker.
    let (mut direct, mut direct_turns) = (Vec::new(), Vec::new());
    for step in 1..=60u32 {
        let start = Instant::now();
        session.show_frame(f64::from(step % total));
        let mut count = 0u32;
        loop {
            turn(&mut session);
            count += 1;
            if session.stage_ready() || start.elapsed() > Duration::from_secs(5) {
                break;
            }
        }
        direct.push(start.elapsed().as_secs_f64() * 1000.0);
        direct_turns.push(f64::from(count));
    }
    report("stage asked directly, to picture on show (ms)", &mut direct);
    report("loop turns per direct frame", &mut direct_turns);

    // Playback: what the timeline's view model does while it plays.
    session.seek(0.0);
    for _ in 0..200 {
        turn(&mut session);
    }
    session.toggle_play();
    let start = Instant::now();
    let (mut turns, mut pending, mut empty, mut ticks, mut last) = (0u32, 0u32, 0u32, 0u32, -1.0f64);
    while start.elapsed() < Duration::from_secs(3) {
        turn(&mut session);
        turns += 1;
        let view = session.view();
        if session.timeline_pending() {
            pending += 1;
        }
        if view.timeline.layers.is_empty() {
            empty += 1;
        }
        if view.timeline.tick.floor() != last {
            ticks += 1;
            last = view.timeline.tick.floor();
        }
    }
    println!("playing 3 s at {:.0} fps: {turns} turns, playhead changed {ticks} times, timeline pending on {pending} turns, its layers empty on {empty} turns", session.view().timeline.fps);
}

fn report(name: &str, values: &mut [f64]) {
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    println!("{name}: median {:.1}, p95 {:.1}, max {:.1}", at(0.5), at(0.95), at(1.0));
}
