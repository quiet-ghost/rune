use super::{clear_corners, linux_opens_on_cpu, shows_through};
use crate::gpu::fallback::Policy;
use crate::render::cpu_boot::{CpuPainter, Scene, Target};
use crate::window::CpuFirst;
use crate::window::host::app::{test_app, test_app_with_compositor};
use crate::{Color, Compositor, Cx, El, Env, Frame, Runtime, col, el, text};

const W: u32 = 64;
const H: u32 = 48;
const STRIDE: usize = W as usize * 4 + 16;

fn frame() -> Vec<u8> { vec![200; STRIDE * H as usize] }

fn pixel(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = y as usize * STRIDE + x as usize * 4;
    [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
}

const ALL: [[u32; 4]; 1] = [[0, 0, W, H]];

#[test]
fn square_corners_change_nothing() {
    let mut bytes = frame();
    clear_corners(&mut bytes, STRIDE, (W, H), 0., &ALL);
    assert_eq!(bytes, frame());
}

#[test]
fn outside_the_arcs_composites_nothing_and_inside_keeps_its_pixels() {
    let mut bytes = frame();
    clear_corners(&mut bytes, STRIDE, (W, H), 12., &ALL);
    // The two bottom corner pixels are outside their arcs by more than a pixel.
    assert_eq!(pixel(&bytes, 0, H - 1), [0; 4]);
    assert_eq!(pixel(&bytes, W - 1, H - 1), [0; 4]);
    // On the edges where the arcs meet them, and everywhere inside, nothing changes.
    for (x, y) in [(12, H - 1), (0, H - 13), (W - 13, H - 1), (W - 1, H - 13), (6, H - 6), (W / 2, H - 1), (0, 0), (W - 1, 0)] {
        assert_eq!(pixel(&bytes, x, y), [200; 4], "({x}, {y})");
    }
    // The row padding past the frame's width is no pixel.
    assert!(bytes.chunks(STRIDE).all(|row| row[W as usize * 4..].iter().all(|&b| b == 200)));
}

#[test]
fn a_pixel_the_arc_crosses_keeps_part_of_colour_and_alpha_alike() {
    let mut bytes = frame();
    clear_corners(&mut bytes, STRIDE, (W, H), 12., &ALL);
    let crossed: Vec<_> = (0..12).map(|x| pixel(&bytes, x, H - 1)).filter(|p| p[0] != 0 && p[0] != 200).collect();
    assert!(!crossed.is_empty());
    assert!(crossed.iter().all(|p| p.iter().all(|&b| b == p[0])));
}

#[test]
fn both_corners_mirror_each_other() {
    let mut bytes = frame();
    clear_corners(&mut bytes, STRIDE, (W, H), 12., &ALL);
    for y in H - 12..H {
        for x in 0..12 {
            assert_eq!(pixel(&bytes, x, y), pixel(&bytes, W - 1 - x, y), "({x}, {y})");
        }
    }
}

#[test]
fn only_pixels_the_frame_painted_are_cleared_and_once() {
    let mut bytes = frame();
    // The frame repainted the left corner's tile alone.
    let left = [[0, H - 16, 16, H]];
    clear_corners(&mut bytes, STRIDE, (W, H), 12., &left);
    assert_eq!(pixel(&bytes, 0, H - 1), [0; 4]);
    assert_eq!(pixel(&bytes, W - 1, H - 1), [200; 4]);
    // A later frame that repaints nothing leaves the cleared pixels as they are.
    let once = bytes.clone();
    clear_corners(&mut bytes, STRIDE, (W, H), 12., &[]);
    assert_eq!(bytes, once);
}

#[test]
fn a_radius_between_pixels_clears_no_pixel_whose_centre_is_past_the_arcs_centre() {
    let mut bytes = frame();
    clear_corners(&mut bytes, STRIDE, (W, H), 7.5, &ALL);
    assert_eq!(pixel(&bytes, 0, H - 1), [0; 4]);
    assert_eq!(pixel(&bytes, 8, H - 1), [200; 4]);
    assert_eq!(pixel(&bytes, 0, H - 9), [200; 4]);
}

#[test]
fn a_window_that_opens_opaque_opens_on_the_cpu_as_an_opaque_one_does() {
    use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};

    for mode in [CpuFirst::Auto, CpuFirst::Only, CpuFirst::Off] {
        for policy in [Policy::Automatic, Policy::Pinned] {
            for has_gpu in [false, true] {
                for pool in [None, Some(Other), Some(IntegratedGpu), Some(DiscreteGpu), Some(VirtualGpu), Some(Cpu)] {
                    let case = format!("{mode:?} {policy:?} {has_gpu} {pool:?}");
                    let opaque = linux_opens_on_cpu(mode, policy, false, has_gpu, pool);
                    let opens = |opens_opaque| linux_opens_on_cpu(mode, policy, shows_through(true, opens_opaque), has_gpu, pool);
                    assert_eq!(opens(true), opaque, "opens opaque: {case}");
                    assert!(!opens(false), "see-through: {case}");
                }
            }
        }
    }
    assert!(!shows_through(false, false) && !shows_through(false, true));
}

#[test]
fn only_a_compositor_that_declares_it_opens_opaque() {
    struct Plain;
    impl Compositor<()> for Plain {
        fn render(&mut self, _: &mut Frame<'_, ()>) {}
    }
    struct Covered;
    impl Compositor<()> for Covered {
        fn render(&mut self, _: &mut Frame<'_, ()>) {}
        fn opens_opaque(&self) -> bool { true }
    }

    let rt = || Runtime::new((), |_: &(), _: &mut Cx<()>| el(), (64.0, 48.0), Env::new(true, 1.0));
    assert!(!test_app(rt(), None, None).compositor_opens_opaque(), "no compositor");
    assert!(!test_app_with_compositor(rt(), Plain).compositor_opens_opaque(), "the default");
    assert!(test_app_with_compositor(rt(), Covered).compositor_opens_opaque(), "declared");
}

/// A view that leaves most of the window uncovered and draws translucent content.
fn gappy(_: &(), _: &mut Cx<()>) -> El {
    col()
        .child(el().size(20.0, 12.0).fill(Color { r: 0.9, g: 0.2, b: 0.4, a: 0.5 }))
        .child(text("gap").color(Color { r: 0.5, g: 0.5, b: 0.5, a: 0.6 }))
}

#[test]
fn a_window_that_opens_opaque_has_no_see_through_pixel_in_its_cpu_frame() {
    let (w, h) = (96u32, 60u32);
    for dark in [false, true] {
        for opens_opaque in [false, true] {
            let mut rt = Runtime::new((), gappy, (w as f32 / 1.5, h as f32 / 1.5), Env::new(dark, 1.5));
            rt.core_mut().transparent = shows_through(true, opens_opaque);
            crate::render::cpu_boot::attach_text(&mut rt.core_mut().text.atlas);
            rt.frame(0.0);
            let mut painter = CpuPainter::new(1);
            painter.fill_masks(&mut rt.core_mut().text.atlas);
            let scene = Scene::new(&rt.instances, &rt.text.atlas, &rt.images, (w, h), rt.clear_color()).srgb_blend(true);
            let mut px = vec![0x55u8; (w * h * 4) as usize];
            painter.paint(&scene, &mut Target::new(&mut px, w, h)).expect("paints on the CPU");
            if opens_opaque {
                assert!(px.chunks_exact(4).all(|p| p[3] == 255), "dark {dark}: a see-through pixel");
            } else {
                assert_eq!(px[px.len() - 4..], [0; 4], "dark {dark}: the gap stays clear");
            }
        }
    }
}
