use super::*;

/// What a fake DirectComposition tree did: the visuals made (by surface handle) and removed.
#[derive(Default)]
struct Tree {
    made: std::cell::RefCell<Vec<usize>>,
    removed: std::cell::RefCell<Vec<u32>>,
}

impl Tree {
    /// `visual_for` with visuals that are just their number in the order they were made.
    fn show(&self, kept: &mut Option<(u32, u64)>, surface: LayerSurface) -> u32 {
        let make = |handle| {
            self.made.borrow_mut().push(handle);
            Ok(self.made.borrow().len() as u32)
        };
        *visual_for(kept, surface, make, |old| self.removed.borrow_mut().push(*old)).unwrap()
    }
}

#[test]
fn a_layer_made_again_gets_a_new_visual_even_with_the_closed_handles_value() {
    let (tree, mut kept) = (Tree::default(), None);
    // The layer the clip plays on.
    let first = LayerSurface { id: 1, handle: 0xbe4 };
    assert_eq!(tree.show(&mut kept, first), 1);
    assert_eq!(tree.show(&mut kept, first), 1, "the same layer keeps its visual");
    // A seek: the decoder closes that layer and makes a new one, and Windows hands its surface
    // the handle value it just closed.
    let second = LayerSurface { id: 2, handle: 0xbe4 };
    assert_eq!(tree.show(&mut kept, second), 2, "the visual for the closed surface stayed");
    assert_eq!(*tree.removed.borrow(), vec![1]);
    assert_eq!(*tree.made.borrow(), vec![0xbe4, 0xbe4]);
    assert_eq!(kept, Some((2, 2)));
}

#[test]
fn a_visual_that_cant_be_made_leaves_none_kept() {
    let mut kept = Some((1u32, 1));
    let removed = std::cell::Cell::new(false);
    let made = visual_for(&mut kept, LayerSurface { id: 2, handle: 8 }, |_| Err("no surface".to_string()), |_| removed.set(true));
    assert_eq!(made.err().as_deref(), Some("no surface"));
    assert!(removed.get() && kept.is_none());
}

fn test_entry(phase: Phase) -> Entry {
    let player = crate::Player::file("missing.mp4");
    let video = player.surface().video().expect("player surface carries video");
    Entry {
        key: player.surface().key(),
        video: Source::Clip(video),
        phase,
        last: None,
        isolated: false,
        visual: None,
        logged: None,
    }
}

#[test]
fn needs_frame_flags_placing_pending_alpha_and_stopped_layered_clips() {
    let mut layers = VideoLayers::default();
    assert!(!layers.needs_frame(), "empty layers need no frame");

    layers.pending_alpha = Some(true);
    assert!(layers.needs_frame(), "pending swap-chain alpha change needs a frame");
    layers.pending_alpha = None;

    layers.entries.push(test_entry(Phase::Drawn));
    assert!(!layers.needs_frame(), "a Drawn clip needs no extra layer frame");

    layers.entries[0].phase = Phase::Placing { size: (640, 360) };
    assert!(layers.needs_frame(), "a Placing clip must run VideoLayers::frame");

    layers.entries[0].phase = Phase::Layered { size: (640, 360), at: (0, 0) };
    assert!(
        !layers.needs_frame_with(|_, size| size == (640, 360)),
        "a Layered clip that is still running and showing at its size needs no frame"
    );
    assert!(
        layers.needs_frame_with(|_, _| false),
        "a Layered clip that stopped running or showing needs a frame to unlayer"
    );
    // The real Player::file handle is idle (not playing), so needs_frame() itself must return true.
    assert!(layers.needs_frame(), "a layered clip that is no longer playing marks needs_frame");
}

#[test]
fn pending_alpha_requests_immediate_followup_frame_and_stops_after_refusal() {
    let mut layers = VideoLayers::default();
    layers.hold_premultiplied(true);

    // Already premultiplied from initial configuration: no pending switch and no extra frame.
    let mut out = Frame::default();
    layers.finish_frame(false, true, true, &mut out);
    assert!(!out.again);
    assert_eq!(layers.take_alpha(), None);

    // If a handed-over surface is not yet premultiplied, finish_frame queues the switch AND
    // marks `again` so the rebind commits immediately rather than waiting for unrelated input.
    let mut out = Frame::default();
    layers.finish_frame(false, false, true, &mut out);
    assert!(out.again);
    assert!(layers.needs_frame());
    assert_eq!(layers.take_alpha(), Some(true));

    // If the adapter refuses the premultiplied switch, alpha_failed latches refusal so later
    // frames do not spin in an infinite redraw loop.
    layers.alpha_failed(true);
    let mut out = Frame::default();
    layers.finish_frame(true, false, true, &mut out);
    assert!(!out.again);
    assert_eq!(layers.take_alpha(), None);

    // Re-arming hold (e.g. after switching to a new adapter) clears the refusal latch.
    layers.hold_premultiplied(true);
    let mut out = Frame::default();
    layers.finish_frame(false, false, true, &mut out);
    assert!(out.again);
    assert_eq!(layers.take_alpha(), Some(true));
}

#[derive(Debug, PartialEq)]
enum Call {
    Ask(Option<(u32, u32)>),
    TakeBack,
    Refused(String),
}

/// An app layer that records what the window says to it and answers with `status`.
#[derive(Default)]
struct App {
    calls: std::sync::Mutex<Vec<Call>>,
    status: std::sync::Mutex<LayerStatus>,
}

impl App {
    fn set_showing(&self, on: bool) {
        self.status.lock().unwrap().showing = on;
    }
    fn take_calls(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl AppLayer for App {
    fn ask(&self, size: Option<(u32, u32)>) -> LayerStatus {
        self.calls.lock().unwrap().push(Call::Ask(size));
        let status = *self.status.lock().unwrap();
        LayerStatus { showing: status.showing && size.is_some(), ..status }
    }
    fn showing(&self, _: (u32, u32)) -> bool {
        self.status.lock().unwrap().showing
    }
    fn take_back(&self, _: &NativeSurface) {
        self.calls.lock().unwrap().push(Call::TakeBack);
    }
    fn refused(&self, why: &str) {
        self.status.lock().unwrap().refused = true;
        self.calls.lock().unwrap().push(Call::Refused(why.to_string()));
    }
}

/// The size and place a square picture fitted into `app_draw`'s rect takes.
const SIZE: (u32, u32) = (36, 36);
const AT: (i32, i32) = (14, 0);

/// A drawn surface with a running app layer.
fn app_draw() -> (Arc<App>, SurfaceDraw) {
    let app = Arc::new(App::default());
    app.status.lock().unwrap().running = true;
    let surface = NativeSurface::new();
    surface.push_bytes(crate::native_surface::synthetic(16, 16, 0), 1).unwrap();
    surface.set_app_layer(Some(app.clone()));
    let draw = SurfaceDraw {
        surface,
        fit: crate::native_surface::SurfaceFit::Fit,
        before_instance: 0,
        rect: [0.0, 0.0, 64.0, 36.0],
        radii: [0.0; 4],
        clip: [0.0, 0.0, 200.0, 200.0],
        fade: [0; 4],
        opacity: 1.0,
    };
    (app, draw)
}

/// A frame of a window that can show a layer, though it has no DirectComposition tree.
fn ready_frame(layers: &mut VideoLayers, draws: &[SurfaceDraw]) -> Frame {
    layers.frame_when(true, draws, None, true, true)
}

/// Layers holding `draw` on its layer, with the app's calls so far forgotten.
fn layered(app: &App, draw: &SurfaceDraw) -> VideoLayers {
    let mut layers = VideoLayers::default();
    ready_frame(&mut layers, std::slice::from_ref(draw));
    layers.entries[0].phase = Phase::Layered { size: SIZE, at: AT };
    app.set_showing(true);
    app.take_calls();
    layers
}

#[test]
fn an_app_layer_is_asked_for_its_size_once_its_place_holds_still() {
    let (app, draw) = app_draw();
    let mut layers = VideoLayers::default();
    ready_frame(&mut layers, std::slice::from_ref(&draw));
    assert_eq!(app.take_calls(), vec![Call::Ask(None)]);
    let out = ready_frame(&mut layers, std::slice::from_ref(&draw));
    assert!(out.again);
    assert_eq!(app.take_calls(), vec![Call::Ask(None), Call::Ask(Some(SIZE))]);
    assert!(layers.needs_frame());
}

#[test]
fn an_app_layer_is_taken_back_when_its_place_moves() {
    let (app, mut draw) = app_draw();
    let mut layers = layered(&app, &draw);
    let out = ready_frame(&mut layers, std::slice::from_ref(&draw));
    assert_eq!(out.punched, vec![draw.surface.key()]);
    assert_eq!(app.take_calls(), vec![Call::Ask(Some(SIZE))]);
    draw.rect[1] = 10.0;
    let out = ready_frame(&mut layers, std::slice::from_ref(&draw));
    assert!(out.punched.is_empty());
    assert_eq!(app.take_calls(), vec![Call::Ask(Some(SIZE)), Call::Ask(None), Call::TakeBack]);
}

#[test]
fn an_app_layer_that_cant_show_is_told_once_and_not_asked_again() {
    let (app, draw) = app_draw();
    let draws = std::slice::from_ref(&draw);
    let mut layers = VideoLayers::default();
    ready_frame(&mut layers, draws);
    ready_frame(&mut layers, draws);
    app.set_showing(true);
    app.take_calls();
    // With no tree to add a visual to, showing the layer fails.
    let out = ready_frame(&mut layers, draws);
    assert!(out.punched.is_empty());
    let why = "the window isn't on DirectComposition".to_string();
    assert_eq!(app.take_calls(), vec![Call::Ask(Some(SIZE)), Call::Ask(None), Call::TakeBack, Call::Refused(why)]);
    ready_frame(&mut layers, draws);
    ready_frame(&mut layers, draws);
    assert_eq!(app.take_calls(), vec![Call::Ask(None), Call::Ask(None)]);
}

#[test]
fn a_swap_chain_that_cant_be_premultiplied_refuses_the_app_layer() {
    let (app, draw) = app_draw();
    let mut layers = VideoLayers::default();
    ready_frame(&mut layers, std::slice::from_ref(&draw));
    app.take_calls();
    layers.alpha_failed(false);
    assert!(app.take_calls().is_empty());
    layers.alpha_failed(true);
    assert!(matches!(app.take_calls().as_slice(), [Call::Refused(_)]));
}

#[test]
fn a_stopped_app_layer_needs_a_frame() {
    let (app, draw) = app_draw();
    let layers = layered(&app, &draw);
    assert!(!layers.needs_frame());
    app.set_showing(false);
    assert!(layers.needs_frame());
}

#[test]
fn a_surface_no_longer_drawn_hands_its_app_layer_back() {
    let (app, draw) = app_draw();
    ready_frame(&mut layered(&app, &draw), &[]);
    // `layered`'s own layers drop here with no entry left, so nothing is said twice.
    assert_eq!(app.take_calls(), vec![Call::Ask(None), Call::TakeBack]);

    // A window that goes without releasing its layers.
    drop(layered(&app, &draw));
    assert_eq!(app.take_calls(), vec![Call::Ask(None), Call::TakeBack]);

    // A cleared surface stays blank.
    let mut layers = layered(&app, &draw);
    draw.surface.clear();
    ready_frame(&mut layers, std::slice::from_ref(&draw));
    assert_eq!(app.take_calls(), vec![Call::Ask(None)]);
}

#[test]
fn an_app_that_swaps_its_layer_gets_the_old_one_back() {
    let (old, draw) = app_draw();
    let mut layers = layered(&old, &draw);
    let new = Arc::new(App::default());
    draw.surface.set_app_layer(Some(new.clone()));
    ready_frame(&mut layers, std::slice::from_ref(&draw));
    assert_eq!(old.take_calls(), vec![Call::Ask(None), Call::TakeBack]);
    assert_eq!(new.take_calls(), vec![Call::Ask(None)]);
}
