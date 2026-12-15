//! Work on the device dropped part way: an editor that has moved on drops the future it was waiting on, and what it
//! asks next must come out as if the first had never been asked (card rocketfactory-57).
//!
//! Each future is dropped at its first wait, then run again and dropped at its second, and so on until it ends before
//! it is dropped, so no wait is left out. The next call follows at once, with what was dropped still under way on the
//! device, and once more after the device has done it. In a browser every wait on the device is one a caller may drop
//! at. Natively a device is waited for where the work is asked for, so a future ends the first time it is polled and
//! there is nothing to drop: there these tests hold only that the calls come out right one after another.

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use rocketfactory_colour::{DisplayLut, Profile, TransformOptions, WorkingSpace};
use rocketfactory_core::{Limits, Rect, Rgba};
use rocketfactory_gpu::{
    BlendCase, BlendPass, CompositePass, DabPass, DisplayLutPass, FeatherPass, Gpu, PaintCanvas, Texels, Viewer,
};
use rocketfactory_paint::Brush;
use rocketfactory_raster::view::{View, render};
use rocketfactory_raster::{BlendMode, Combine, F16_TOLERANCE, Format, MaskDepth, Selection, Shape, Stack, TileSize};

/// `future` run until it has waited `waits` times and waits once more, and dropped there; what it came to, if it ended
/// before.
async fn until<F: Future>(future: F, waits: usize) -> Option<F::Output> {
    let mut future = pin!(future);
    let mut waited = 0;
    poll_fn(|cx| match future.as_mut().poll(cx) {
        Poll::Ready(came) => Poll::Ready(Some(came)),
        Poll::Pending if waited == waits => Poll::Ready(None),
        Poll::Pending => {
            waited += 1;
            Poll::Pending
        }
    })
    .await
}

/// How many waits were dropped at, said; and that there were any, where there is anything to wait for.
fn said(what: &str, dropped: usize) -> String {
    assert!(!cfg!(target_arch = "wasm32") || dropped > 0, "{what}: nothing was dropped, so nothing is shown");
    format!("{what}: dropped at each of its {dropped} waits")
}

/// The device let finish what it was given, by a readback of another pass's.
async fn settled(gpu: &Gpu, pass: &BlendPass) {
    let case = BlendCase { below: [0.0; 4], pixel: [0.5; 4], mode: BlendMode::Normal, strength: 1.0 };
    pass.blend(gpu, &[case]).await.unwrap_or_else(|e| panic!("the pass that waits: {e}"));
}

crate::browser::tests! {
    /// A feather dropped at any wait leaves the next one whole, its readback's buffer with it.
    async fn a_feather_dropped_at_any_wait_leaves_the_next_whole() {
        let gpu = crate::gpu().await;
        let other = BlendPass::new(gpu).await.expect("the other pass");
        let mut pass = FeatherPass::new(gpu).await.expect("the pass");
        // A soft circle over four tiles: the calls are many, and what each reads need only be more than one tile.
        let mut selection = Selection::new(MaskDepth::U16, TileSize::new(32).expect("32"), Limits::DEFAULT);
        let circle = Shape::Ellipse { bounds: Rect::new(10, 8, 54, 56), anti_alias: true };
        selection.select(&circle, Combine::Replace).expect("selected");
        let feather = selection.plan_feather(1.0).expect("laid out").expect("a radius past half a pixel");
        let made = pass.run(gpu, &feather).await.expect("feathered");
        crate::feather_held(gpu, &feather, &made, "before any is dropped");
        let mut found = Vec::new();
        // With the selection's tiles kept on the device, with none, and timed, which waits between its parts.
        for (what, kept, timed) in [("kept", true, false), ("sent anew", false, false), ("timed", true, true)] {
            let mut waits = 0;
            loop {
                let mut ended = false;
                for settle in [false, true] {
                    if !kept {
                        pass.forget();
                    }
                    ended |= if timed {
                        until(pass.run_timed(gpu, &feather), waits).await.is_some()
                    } else {
                        until(pass.run(gpu, &feather), waits).await.is_some()
                    };
                    if settle {
                        settled(gpu, &other).await;
                    }
                    let at = format!("{what}, after one dropped at wait {waits}, the device let finish: {settle}");
                    let made = pass.run(gpu, &feather).await.unwrap_or_else(|e| panic!("{at}: {e}"));
                    crate::feather_held(gpu, &feather, &made, &at);
                }
                if ended {
                    break;
                }
                waits += 1;
            }
            found.push(said(what, waits));
        }
        found.join("; ")
    }

    /// A composite, a blend, a display lookup and a brush's readback dropped at any wait leave the next whole.
    async fn every_other_readback_dropped_at_any_wait_leaves_the_next_whole() {
        let gpu = crate::gpu().await;
        let other = BlendPass::new(gpu).await.expect("the other pass");
        let mut found = Vec::new();

        let (stack, rect) = (crate::document(3), Rect::new(-20, -12, 76, 68));
        let mut pass = CompositePass::new(gpu).await.expect("the composite's pass");
        let mut waits = 0;
        while until(pass.run(gpu, &crate::plan_of(&stack, rect)), waits).await.is_none() {
            if waits % 2 == 1 {
                settled(gpu, &other).await;
            }
            let shown = pass.run(gpu, &crate::plan_of(&stack, rect)).await.unwrap_or_else(|e| panic!("{waits}: {e}"));
            crate::held_to_the_cpu(&stack, rect, &shown);
            waits += 1;
        }
        found.push(said("the composite", waits));

        let case = BlendCase { below: [0.2, 0.1, 0.0, 0.5], pixel: [0.5; 4], mode: BlendMode::Screen, strength: 1.0 };
        let want = other.blend(gpu, &[case]).await.expect("blended");
        let mut waits = 0;
        while until(other.blend(gpu, &[case]), waits).await.is_none() {
            assert_eq!(other.blend(gpu, &[case]).await.unwrap_or_else(|e| panic!("{waits}: {e}")), want);
            waits += 1;
        }
        found.push(said("the blend", waits));

        let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
        let pass = DisplayLutPass::new(gpu).await.expect("the display's pass");
        let colours = [[0.1, 0.5, 0.9], [1.2, 0.0, 0.3]];
        let want = pass.sample(gpu, &lut, Texels::Half, &colours).await.expect("looked up");
        let mut waits = 0;
        while until(pass.sample(gpu, &lut, Texels::Half, &colours), waits).await.is_none() {
            let again = pass.sample(gpu, &lut, Texels::Half, &colours).await;
            assert_eq!(again.unwrap_or_else(|e| panic!("{waits}: {e}")), want);
            waits += 1;
        }
        found.push(said("the display table", waits));

        let pass = DabPass::new(gpu).await.expect("the brush's pass");
        let layer = stack.layers()[0].id();
        let region = Rect::new(0, 0, 32, 32);
        let brush = Brush::paint([0.9, 0.2, 1.3], 8.0);
        let canvas = PaintCanvas::new(gpu, &pass, &stack, layer, &brush, None, region).await.expect("a canvas");
        let want = canvas.read(gpu, region).await.expect("read");
        let mut waits = 0;
        while until(canvas.read(gpu, region), waits).await.is_none() {
            assert_eq!(canvas.read(gpu, region).await.unwrap_or_else(|e| panic!("{waits}: {e}")), want);
            waits += 1;
        }
        found.push(said("the brush's canvas", waits));
        found.join("; ")
    }

    /// A view's drawing and its readback dropped at any wait leave the next frame the oracle's.
    async fn a_view_dropped_at_any_wait_of_its_drawing_or_its_readback_leaves_the_next_frame_whole() {
        let gpu = crate::gpu().await;
        let mut stack = Stack::new(Format::F16, TileSize::new(32).expect("32"), WorkingSpace::LinearSrgb);
        let layer = stack.insert(0, "ramp").expect("inserted");
        let ramp = Rect::new(0, 0, 100, 60);
        let pixels = (0..ramp.area()).map(|i| Rgba { r: (i % 100) as f32 / 100.0, g: 0.4, b: 0.1, a: 0.9 });
        stack.write(layer, ramp, &pixels.collect::<Vec<_>>()).expect("written");
        // Zoomed out between levels, so that tiles are composited, packed and made into their parents.
        let view = View { x: -20.0, y: -12.0, scale: 2.5, width: 60, height: 40 };
        let want = render(&stack, &view).expect("the oracle");
        let held = |frame: &[[f32; 4]], at: &str| {
            let off = |(a, b): (&[f32; 4], &[f32; 4])| (0..4).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max);
            let worst = frame.iter().zip(&want).map(off).fold(0.0, f32::max);
            assert!(frame.len() == want.len() && worst <= F16_TOLERANCE, "{at}: {worst:e} from the oracle");
        };
        let mut viewer = Viewer::new(gpu, 8).await.expect("a viewer");
        let everything = Rect::new(-4096, -4096, 4096, 4096);
        let mut waits = 0;
        loop {
            viewer.invalidate(everything);
            let ended = until(viewer.draw(gpu, &stack, &view), waits).await.is_some();
            let at = format!("after a drawing dropped at wait {waits}");
            viewer.draw(gpu, &stack, &view).await.unwrap_or_else(|e| panic!("{at}: {e}"));
            held(&viewer.read_frame(gpu).await.unwrap_or_else(|e| panic!("{at}: {e}")), &at);
            if ended {
                break;
            }
            waits += 1;
        }
        let mut reads = 0;
        while until(viewer.read_frame(gpu), reads).await.is_none() {
            let at = format!("after a readback dropped at wait {reads}");
            held(&viewer.read_frame(gpu).await.unwrap_or_else(|e| panic!("{at}: {e}")), &at);
            reads += 1;
        }
        format!("{}; {}", said("the view's drawing", waits), said("its readback", reads))
    }
}
