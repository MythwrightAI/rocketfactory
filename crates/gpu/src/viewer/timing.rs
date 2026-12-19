//! Exercise draw_within through its own clock selection and budget conversion.
//! The native unit-test binary alone advances time at the real device wait.

use std::cell::Cell;
use std::time::Duration;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::view::View;
use rocketfactory_raster::{Format, Stack, TileSize};

use super::Viewer;
use crate::{Adapter, Gpu, block_on};

thread_local! {
    static NOW: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// A reading of the test thread’s clock, in time spent waiting for the device.
pub struct Instant(Duration);

impl Instant {
    pub(super) fn now() -> Self {
        Self(NOW.get())
    }

    pub(super) fn elapsed(&self) -> Duration {
        NOW.get() - self.0
    }
}

pub(super) fn device_wait() {
    NOW.set(NOW.get() + Duration::from_millis(1));
}

#[test]
fn draw_within_charges_the_strip_wait_and_stops_at_the_callers_budget() {
    let gpu = block_on(Gpu::new(Adapter::Software)).expect("software device");
    // One tile bounds the work even if the clock stops. A cold viewer starts
    // with four rows and has room for another strip on the same tile.
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "tile").expect("inserted");
    stack.fill_region(id, Rect::new(0, 0, 256, 256), Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }).expect("filled");
    let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 256, height: 256 };

    // The first piece is unconditional. The second distinguishes a budget
    // that admits one wait from one that admits two.
    for (millis, strips) in [(1, 1), (2, 2)] {
        let mut viewer = block_on(Viewer::new(&gpu, 8)).expect("viewer");
        let budget = Duration::from_millis(millis);
        let stats = block_on(viewer.draw_within(&gpu, &stack, &view, budget)).expect("drawn");
        assert_eq!(viewer.strips.begin_ms(1), 1.0, "strip timing must include the device wait");
        assert_eq!(stats.strips, strips, "strip count for {budget:?}: {stats:?}");
        assert_eq!(stats.work_ms, strips as f64, "frame must charge each wait");
    }
}
