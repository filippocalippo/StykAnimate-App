use super::*;
use styk_services::{FixedClock, ManualSpawner};

#[path = "../../../../styk-platform/src/spawn.rs"]
mod platform_spawn;

/// A GPU for these tests, or `None` when the run says on purpose it has none (`STYK_ALLOW_NO_GPU=1`, the CI runners): the test says
/// so and passes. Without that a missing GPU fails with the reason.
fn native_gpu(windows: bool, label: &str) -> Option<styk_render::native_gpu::NativeGpu> {
    match styk_render::native_gpu::native_gpu(windows, label, |a| wgpu::Limits::default().using_resolution(a.limits())) {
        Ok(gpu) => Some(gpu),
        Err(reason) if std::env::var("STYK_ALLOW_NO_GPU").is_ok_and(|v| v == "1") => {
            eprintln!("ignored: {label}: no GPU ({reason}; STYK_ALLOW_NO_GPU=1)");
            None
        }
        Err(reason) => panic!("{label}: this test needs a GPU: {reason} (set STYK_ALLOW_NO_GPU=1 to run without one)"),
    }
}

/// Holds delivery of real wgpu completions, not the renderer or paint loop.
/// Production queue writes, submissions and resource destruction still run.
#[derive(Default)]
pub(super) struct Probe {
    hold: AtomicBool,
    drawn: AtomicBool,
    retired: AtomicBool,
    waits: std::sync::atomic::AtomicUsize,
    uploads: std::sync::atomic::AtomicUsize,
    bytes: std::sync::atomic::AtomicU64,
    completions: Mutex<Vec<Arc<AtomicBool>>>,
    on_draw: Mutex<Option<styk_services::Job>>,
    changed: Condvar,
    idle: Mutex<()>,
}
impl Probe {
    pub fn waiting(&self) {
        if self.drawn.load(Ordering::Acquire) { self.waits.fetch_add(1,Ordering::AcqRel); }
        self.changed.notify_all();
    }
    pub fn draw_submitted(&self) {
        self.drawn.store(true,Ordering::Release);
        if let Some(job) = self.on_draw.lock().unwrap().take() { job(); }
    }
    pub fn upload_submitted(&self, bytes: u64) {
        if self.drawn.load(Ordering::Acquire) {
            self.uploads.fetch_add(1,Ordering::AcqRel);
            self.bytes.fetch_add(bytes,Ordering::AcqRel);
        }
    }
    pub fn hold_completion(&self, done: Arc<AtomicBool>) -> bool {
        if !self.drawn.load(Ordering::Acquire) || !self.hold.load(Ordering::Acquire) { return false; }
        self.completions.lock().unwrap().push(done);
        self.changed.notify_all();
        true
    }
    pub fn retired(&self) {
        self.bytes.store(0,Ordering::Release);
        self.retired.store(true,Ordering::Release);
        self.changed.notify_all();
    }
    fn until(&self, predicate: impl Fn() -> bool) {
        let start = std::time::Instant::now();
        let mut guard = self.idle.lock().unwrap();
        while !predicate() {
            assert!(start.elapsed()<Duration::from_secs(45),"Painter ordering guard timed out");
            guard=self.changed.wait_timeout(guard,Duration::from_millis(10)).unwrap().0;
        }
    }
}

struct PaintSource(styk_engine::Engine);
impl frames::FrameDocument for PaintSource {
    fn snapshot(&self, revision:u64, _:u64) -> Option<Arc<styk_engine::Generation>> {
        self.0.generation().filter(|g|g.revision==revision)
    }
    fn picture_engine(&self) -> Option<styk_engine::Engine> { Some(self.0.clone()) }
}
impl Drop for PaintSource { fn drop(&mut self) { self.0.stop(); } }

fn stalled_painter(seed_pixels: bool, cancel: bool, warm: bool) {
    let mut input=styk_doc::json::parse(include_bytes!("../../../../styk-eval/tests/fixtures/drawlist/drawing-cel.json")).unwrap();
    let next=input.get("keyframes").unwrap().as_arr().unwrap()[0].clone();
    let mut empty=next.clone();
    for key in ["objects","object_draw_order","object_draw_order_unique_ids"] {
        empty.make_obj().unwrap().set(key,styk_doc::Value::array(Vec::new()));
    }
    let frames=input.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap();
    frames.clear(); frames.extend([if warm { next.clone() } else { empty },next]);
    let engine=styk_engine::Engine::for_export(||0.,styk_engine::Budgets::for_device(None));
    engine.open(styk_doc::json::to_string(&input).as_bytes(),"json","Painter upload bounds").unwrap();
    while engine.step() {}
    let generation=engine.generation().unwrap();
    if warm {
        engine.decode_cels(&generation,&generation.assets.cels.keys().copied().collect::<Vec<_>>(), true);
        while engine.step() {}
    }
    let source:Arc<dyn frames::FrameDocument>=Arc::new(PaintSource(engine.clone()));
    let (tx,_rx)=std::sync::mpsc::sync_channel(1);
    let wake:frames::Wake=Arc::new(move||{let _=tx.try_send(());});
    let clock=Arc::new(styk_services::SystemClock::new());
    let frame_jobs=ManualSpawner::new();
    let frames=frames::Frames::new(1,generation.revision,0,&source,frames::Config::default(),
        &frame_jobs,clock.clone(),wake.clone()).unwrap();
    let mut host=Host::new(frames,generation.prepared.doc.canvas,super::super::Viewport {
        size:[64.,64.],..Default::default()
    }).unwrap();
    host.request(0.,1.,4,Default::default()).unwrap();
    let current=host.frames().stage_ticket().unwrap();
    let inputs=current.key().inputs.clone();
    host.frames_mut().request(frames::Consumer::Playback(0),1.,inputs).unwrap();
    host.frames().prepare_pending_for_test();
    let next=current.next_playback().unwrap();
    let has_image=|frame:WorkerFrame| frame.frame.list.prims.iter().any(|p|p.kind & 255 == styk_eval::drawlist::K_IMAGE);
    assert_eq!(has_image(current.read().unwrap().unwrap()),warm);
    assert!(has_image(next.read().unwrap().unwrap()));
    let Some(gpu) = native_gpu(false, "Painter submission bounds") else { return };
    let jobs=Arc::new(ManualSpawner::new());
    let limits=PaintLimits::default();
    let mut painter=Painter::new(&gpu.device,&gpu.queue,wgpu::TextureFormat::Rgba8Unorm,
        &*jobs,clock,wake,limits).unwrap();
    let shared=painter.shared.clone();
    shared.probe.hold.store(true,Ordering::Release);
    if seed_pixels {
        let engine=engine.clone();
        let generation=generation.clone();
        *shared.probe.on_draw.lock().unwrap()=Some(Box::new(move||{
            let cels=generation.assets.cels.keys().copied().collect::<Vec<_>>();
            engine.decode_cels(&generation,&cels, true);
            while engine.step() {}
            assert!(engine.images_backlog().1>1,"fixture must supply several decoded tiles");
        }));
    }
    painter.request(&host).unwrap();
    styk_services::Spawner::spawn(&platform_spawn::ThreadSpawner,"real-painter-test",Box::new(move||{jobs.run_next();})).unwrap();
    shared.probe.until(||shared.probe.waits.load(Ordering::Acquire)>=20);
    let expected=usize::from(!warm);
    assert_eq!(shared.probe.uploads.load(Ordering::Acquire),expected,"only one prefetch upload may be outstanding, and warm frames submit nothing");
    assert_eq!(shared.probe.bytes.load(Ordering::Acquire)>0,!warm);
    assert!(shared.probe.bytes.load(Ordering::Acquire)<=limits.working_bytes,"outstanding upload staging stays in the working budget");
    if seed_pixels { assert!(engine.images_backlog().1>0,"the successor remains incomplete under the stalled upload"); }
    // The drawn picture is published at its submission: the interface draws it on the same queue, after it. The
    // worker then waits for the GPU before it paints or uploads anything more.
    assert!(matches!(painter.update(),PaintStatus::Ready),"the submitted picture is published");
    if cancel {
        host.frames_mut().cancel(frames::Consumer::Stage).unwrap();
        shared.changed.notify_one();
        shared.probe.until(||shared.probe.retired.load(Ordering::Acquire));
        assert!(!shared.closed.load(Ordering::Acquire),"cancellation reclaims before close");
    } else { painter.close(); }
    shared.probe.until(||shared.probe.retired.load(Ordering::Acquire));
    assert_eq!(shared.probe.bytes.load(Ordering::Acquire),0);
    assert_eq!(shared.probe.uploads.load(Ordering::Acquire),expected,"retirement must not resubmit an already submitted batch");
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    // A closed painter hands the picture on show back to its worker, which drops it as it exits.
    if !cancel { shared.probe.until(|| painter.worker_exited()); }
    // After a cancel the picture on show stays on show (its one output texture); everything else is dropped.
    let kept = if cancel { 1 } else { 0 };
    let left: Vec<_> = gpu.device.generate_allocator_report().unwrap().allocations.iter().filter(|a| a.name.starts_with("styk ")).map(|a| a.name.clone()).collect();
    assert!(left.len() <= kept && left.iter().all(|name| name == "styk frame"),
        "cancel/close drops real renderer owners before releasing the held completion signal: {left:?}");
    painter.close(); host.close();
    shared.probe.until(||painter.worker_exited());
}

#[test]
fn real_painter_bounds_empty_prefetch_polls_under_stalled_completion() { stalled_painter(false,true,false); }
#[test]
fn real_painter_cancels_in_flight_prefetch_under_stalled_completion() { stalled_painter(true,true,false); }
#[test]
fn real_painter_closes_in_flight_prefetch_under_stalled_completion() { stalled_painter(true,false,false); }
#[test]
fn real_painter_does_not_submit_a_warm_prefetch() { stalled_painter(false,false,true); }

#[test]
fn prefetched_stage_frame_records_no_upload_when_drawn() {
    let engine = styk_engine::Engine::new(||0.,styk_engine::Budgets::for_device(None));
    engine.open(include_bytes!("../../../../styk-eval/tests/fixtures/drawlist/drawing-cel.json"),"json","stage prefetch").unwrap();
    let generation = engine.generation().unwrap();
    while engine.step() {}
    let mut builder = styk_engine::frame_builder::FrameBuilder::default();
    let next = builder.prepare(&generation,0.,&Default::default(),||0.,||false).unwrap();
    let Some(gpu) = native_gpu(false, "stage prefetch") else { return };
    let mut renderer = Renderer::new(&gpu.device,&gpu.queue,wgpu::TextureFormat::Rgba8Unorm);
    let mut pictures = pictures::Pictures::default();
    let current = styk_eval::drawlist::DrawList::default();
    load_pictures(&mut pictures,&mut renderer,&engine,&generation,&current);
    let cold = pictures.uploaded_bytes;
    pictures.begin();
    assert!(matches!(pictures.prefetch(&mut renderer,&generation,Some(&engine),&current,&next.list,
        PaintLimits { sprite_bytes:1,..PaintLimits::default() }), Err(PaintError::Budget { .. })));
    assert_eq!(pictures.uploaded_bytes,cold,"refused speculation cannot upload partial pixels");
    for _ in 0..1000 {
        if pictures.prefetch(&mut renderer,&generation,Some(&engine),&current,&next.list,PaintLimits::default()).unwrap() { break; }
        renderer.queue().submit([]); engine.step();
    }
    assert!(pictures.uploaded_bytes>cold,"future pixels must be uploaded before that frame is drawn");
    let warm = pictures.uploaded_bytes;
    load_pictures(&mut pictures,&mut renderer,&engine,&generation,&next.list);
    assert_eq!(pictures.uploaded_bytes,warm,"no upload in the prefetched frame");
}

#[test]
fn pose_only_revision_keeps_picture_payloads_and_uploads_warm() {
    use styk_engine::{
        Budgets, Engine,
        document::{OpenOptions, OpenSource},
        frame_builder::{FrameBuilder, Options},
    };
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    let opened = engine
        .open_document(
            OpenSource::Json {
                bytes: include_bytes!(
                    "../../../../styk-eval/tests/fixtures/drawlist/drawing-cel.json"
                ),
                name: "warm cel",
            },
            OpenOptions::default(),
            &|| false,
        )
        .unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    let first = engine.generation().unwrap();
    let Some(gpu) = native_gpu(true, "warm picture regression") else { return };
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, wgpu::TextureFormat::Rgba8Unorm);
    let mut pictures = pictures::Pictures::default();
    let mut builder = FrameBuilder::default();
    let before = builder
        .prepare(&first, 0.0, &Options::default(), || 0.0, || false)
        .unwrap();
    load_pictures(&mut pictures, &mut renderer, &engine, &first, &before.list);
    assert!(pictures.uploaded_bytes > 0);
    let warm = pictures.uploaded_bytes;
    let decoded = engine.pictures_decoded();
    let mut tree = opened.tree.clone();
    let object = &mut tree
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
        .unwrap()[0];
    let x = object
        .get("root_x")
        .and_then(styk_doc::Value::as_f64)
        .unwrap();
    object
        .make_obj()
        .unwrap()
        .set("root_x", styk_doc::Value::Num(x + 17.0));
    engine
        .publish_tree(opened.lineage(), tree.clone(), 2)
        .unwrap()
        .unwrap();
    let next = engine.generation().unwrap();
    assert_eq!(
        first.assets.id(),
        next.assets.id(),
        "a pose edit retains the asset's own identity"
    );
    let after = builder
        .prepare(&next, 0.0, &Options::default(), || 0.0, || false)
        .unwrap();
    assert!(
        before.list.prims != after.list.prims,
        "the pose actually changed"
    );
    load_pictures(&mut pictures, &mut renderer, &engine, &next, &after.list);
    assert_eq!(
        engine.pictures_decoded(),
        decoded,
        "pose edits must not execute decoders"
    );
    assert_eq!(
        pictures.uploaded_bytes, warm,
        "unchanged cel payloads must not be decoded and uploaded again"
    );
    // A changed payload reuses atlas coordinates but gets a new placement.
    // It cannot inherit the old cel's ready status, and must decode/upload again.
    let png = styk_drawing::png::encode_rgba_png(&[255, 0, 0, 255].repeat(64 * 64), 64, 64);
    let blob = styk_drawing::codec::assemble_tile_blob(&[styk_drawing::codec::EncodedTile {
        tx: 0,
        ty: 0,
        png: png.into(),
    }])
    .unwrap();
    let asset = &mut tree
        .make_obj()
        .unwrap()
        .get_mut("figure_types")
        .unwrap()
        .make_arr()
        .unwrap()[0]
        .make_obj()
        .unwrap()
        .get_mut("image_assets")
        .unwrap()
        .make_arr()
        .unwrap()[0];
    asset.make_obj().unwrap().set(
        "styk_tiles",
        styk_doc::Value::Blob(Arc::new(styk_doc::Blob {
            prefix: Arc::from("data:application/x-styk-tiles;base64,"),
            bytes: blob.into(),
        })),
    );
    engine
        .publish_tree(opened.lineage(), tree, 3)
        .unwrap()
        .unwrap();
    let changed = engine.generation().unwrap();
    assert_ne!(next.assets.id(), changed.assets.id());
    let frame = builder
        .prepare(&changed, 0.0, &Options::default(), || 0.0, || false)
        .unwrap();
    pictures.begin();
    assert!(
        !pictures
            .prepare(
                &mut renderer,
                &changed,
                Some(&engine),
                &frame.list,
                PaintLimits::default()
            )
            .unwrap(),
        "changed payload is not ready in old texels"
    );
    load_pictures(&mut pictures, &mut renderer, &engine, &changed, &frame.list);
    assert!(pictures.uploaded_bytes > warm);
    assert!(engine.pictures_decoded() > decoded);
    engine.stop();
}

struct Unavailable;
impl frames::FrameDocument for Unavailable {
    fn snapshot(&self, _: u64, _: u64) -> Option<Arc<styk_engine::Generation>> {
        None
    }
}

#[test]
fn a_failure_cancelled_before_handoff_never_reaches_the_interface() {
    let source: Arc<dyn frames::FrameDocument> = Arc::new(Unavailable);
    let spawner = ManualSpawner::new();
    let mut frames = frames::Frames::new(
        1,
        0,
        0,
        &source,
        frames::Config::default(),
        &spawner,
        Arc::new(FixedClock::new()),
        Arc::new(|| {}),
    )
    .unwrap();
    frames
        .request(
            frames::Consumer::Stage,
            0.0,
            Arc::new(frames::Inputs::default()),
        )
        .unwrap();
    let frame = frames.stage_ticket().unwrap();
    let ticket = Ticket {
        key: PaintKey {
            prepared: frame.key().clone(),
            view: super::super::Presentation {
                size: [1, 1],
                density: 1.0,
                zoom: 1.0,
                pan: [0.0; 2],
                rotation: 0.0,
                flip: false,
                quality: 1.0,
                samples: 4,
            },
        },
        frame,
        serial: 1,
    };
    let shared = Arc::new(Shared {
        request: Slot::new(),
        ready: Slot::new(),
        returned: std::array::from_fn(|_| Slot::new()),
        shutdown_frame: Slot::new(),
        closed: AtomicBool::new(false),
        exited: AtomicBool::new(false),
        changed: Condvar::new(),
        idle: Mutex::new(false),
        wake: Arc::new(|| {}),
        probe: Probe::default(),
    });
    let mut painter = Painter {
        shared: shared.clone(),
        listening: false,
        shown: None,
        requested: Some(ticket.identity()),
        status: PaintStatus::Pending,
        giving: Vec::new(),
    };
    publish(&shared, &mut Vec::new(), ticket, Err(PaintError::Decode));
    frames.cancel(frames::Consumer::Stage).unwrap();
    assert_eq!(painter.update(), PaintStatus::Pending);
    assert!(painter.texture().is_none());
    painter.close();
    frames.close();
    while spawner.run_next() {}
}

fn load_pictures(
    pictures: &mut pictures::Pictures,
    renderer: &mut Renderer,
    engine: &styk_engine::Engine,
    generation: &Arc<styk_engine::Generation>,
    list: &styk_eval::drawlist::DrawList,
) {
    pictures.begin();
    for _ in 0..1000 {
        if pictures
            .prepare(
                renderer,
                generation,
                Some(engine),
                list,
                PaintLimits::default(),
            )
            .unwrap()
        {
            while engine.step() {}
            return;
        }
        renderer.queue().submit([]);
        engine.step();
    }
    panic!("bounded picture service did not settle");
}

/// A window makes the engine renderer as soon as it has its device (`warm`); the stage's paint worker on that device
/// and format takes it, once, instead of compiling the engine's shaders when its first picture is due.
#[test]
fn a_renderer_made_ahead_is_taken_once_by_its_device_and_format() {
    let Some(gpu) = native_gpu(false, "Painter warm") else { return };
    let format=wgpu::TextureFormat::Rgba8Unorm;
    super::warm(&gpu.device,&gpu.queue,format,&platform_spawn::ThreadSpawner);
    super::warm(&gpu.device,&gpu.queue,format,&platform_spawn::ThreadSpawner);
    assert!(super::take_warm(&gpu.device,wgpu::TextureFormat::Bgra8Unorm).is_none(),"a renderer for another format is not served");
    assert!(super::take_warm(&gpu.device,format).is_some(),"the paint worker takes the renderer made ahead, waiting for it if it is still being made");
    assert!(super::take_warm(&gpu.device,format).is_none(),"a renderer is taken once, and a second warm made none");
}
