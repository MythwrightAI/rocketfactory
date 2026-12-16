//! The device: an adapter chosen, a device and its queue asked of it, and what goes wrong said in a sentence.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// What went wrong on the GPU, in a sentence, with a stable code a caller can match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuError {
    code: &'static str,
    message: String,
}

impl GpuError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    /// The stable code: `no_software_adapter`, `no_adapter`, `no_device`, `shader_refused`, `pass_refused`,
    /// `not_filterable`, `too_large`, `out_of_memory`, `readback_failed` or `paint_refused`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GpuError {}

/// Which adapter to ask for a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapter {
    /// A software adapter, one the system runs on the processor (Mesa's llvmpipe through Vulkan, WARP through
    /// Direct3D 12, and in a browser its fallback adapter, SwiftShader in Chromium): the same numbers on every
    /// machine, which `./check` holds every shader to. None is a failure, said in a sentence: it never falls back to
    /// another adapter.
    Software,
    /// The most powerful adapter there is: what the engine draws with.
    ///
    /// Nothing here is held to the oracle on it. The bounds the tests hold a shader to (1e-5 in the canvas's
    /// encoding, for the display table) hold on llvmpipe alone, which filters with exact weights; a hardware GPU
    /// filters with fewer bits, and on the RTX 4070 Ti the display table was 2.2e-3 from its oracle
    /// (the trial `display-gpu`, `docs/trials-results.md`). A shader's bound on hardware is a trial's to measure.
    Fastest,
}

/// A device and its queue, and what the adapter it came from offers.
pub struct Gpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    adapter: String,
    software: bool,
    float32_filterable: bool,
    timestamps: bool,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gpu")
            .field("adapter", &self.adapter)
            .field("software", &self.software)
            .field("float32_filterable", &self.float32_filterable)
            .finish_non_exhaustive()
    }
}

fn describe(info: &wgpu::AdapterInfo) -> String {
    // A browser's WebGPU may give an adapter no name (its `description` is often empty).
    let name = if info.name.is_empty() { "an adapter with no name" } else { &info.name };
    format!("{name} ({:?}, {:?})", info.backend, info.device_type)
}

/// The most a device is asked for its largest storage binding and buffer: 2 GiB.
const MOST_BINDING: u64 = 2 << 30;

/// What a machine with no software adapter is told to do about it.
const NO_SOFTWARE: &str = "./check runs every shader on a software adapter so that its numbers are the same on every \
    machine. On Linux that is Mesa's llvmpipe through Vulkan (lavapipe: Debian and Ubuntu's mesa-vulkan-drivers, \
    Fedora's mesa-vulkan-drivers); on Windows, WARP through Direct3D 12, which comes with the system. macOS has none \
    for Metal, so the GPU tests cannot pass there";

impl Gpu {
    /// A device from the adapter `wanted`, with WebGPU's default limits, and `float32-filterable` where the adapter
    /// offers it. The backends are the platform's (Vulkan on Linux; Vulkan and Direct3D 12 on Windows; Metal on
    /// macOS; the browser's WebGPU in WebAssembly), narrowed by `WGPU_BACKEND` if it is set.
    ///
    /// # Errors
    ///
    /// `no_software_adapter` when a software adapter is wanted and the system has none (the adapters it has are
    /// named), `no_adapter` when it has none at all, and `no_device` when the adapter refuses a device.
    pub async fn new(wanted: Adapter) -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = match wanted {
            Adapter::Software => {
                let all = instance.enumerate_adapters(wgpu::Backends::all()).await;
                let names: Vec<String> = all.iter().map(|a| describe(&a.get_info())).collect();
                all.into_iter().find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu).ok_or_else(|| {
                    let found = if names.is_empty() { "none".to_string() } else { names.join("; ") };
                    GpuError::new(
                        "no_software_adapter",
                        format!("no software adapter was found (adapters found: {found}). {NO_SOFTWARE}."),
                    )
                })?
            }
            Adapter::Fastest => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    ..Default::default()
                })
                .await
                .map_err(|e| GpuError::new("no_adapter", format!("no graphics adapter was found ({e})")))?,
        };
        let info = adapter.get_info();
        let driver = format!("{} {}", info.driver, info.driver_info);
        let name = match driver.trim() {
            "" => describe(&info),
            driver => format!("{}, driver {driver}", describe(&info)),
        };
        let float32_filterable = adapter.features().contains(wgpu::Features::FLOAT32_FILTERABLE);
        // WebGPU's defaults but for the two sizes the tile cache is held to, which are asked of the adapter, not assumed
        // (held to 2 GiB, as far as one cache needs).
        let offered = adapter.limits();
        let required_limits = wgpu::Limits {
            max_storage_buffer_binding_size: offered.max_storage_buffer_binding_size.min(MOST_BINDING),
            max_buffer_size: offered.max_buffer_size.min(MOST_BINDING),
            ..wgpu::Limits::default()
        };
        // Timestamps on passes, where the adapter has them, so a pass's own time can be told from its waits.
        let timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let mut features = wgpu::Features::empty();
        if float32_filterable {
            features |= wgpu::Features::FLOAT32_FILTERABLE;
        }
        if timestamps {
            features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rocketfactory"),
                required_features: features,
                required_limits,
                ..Default::default()
            })
            .await
            .map_err(|e| GpuError::new("no_device", format!("{name} would not give a device: {e}")))?;
        Ok(Self {
            device,
            queue,
            adapter: name,
            software: info.device_type == wgpu::DeviceType::Cpu,
            float32_filterable,
            timestamps,
        })
    }

    /// The adapter: its name, backend, kind and driver.
    #[must_use]
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    /// Whether the adapter is a software one, run on the processor.
    #[must_use]
    pub const fn software(&self) -> bool {
        self.software
    }

    /// Whether `rgba32float` textures may be filtered here (WebGPU's `float32-filterable`).
    #[must_use]
    pub const fn float32_filterable(&self) -> bool {
        self.float32_filterable
    }

    /// The limits the device was given: WebGPU's defaults, but for its largest storage binding and buffer, which are
    /// the adapter's own (up to 2 GiB).
    #[must_use]
    pub fn limits(&self) -> wgpu::Limits {
        self.device.limits()
    }

    /// Whether passes may write timestamps here (WebGPU's `timestamp-query`).
    #[must_use]
    pub const fn timestamps(&self) -> bool {
        self.timestamps
    }

    /// The device, for a pass of this crate's to build on.
    #[must_use]
    pub const fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// `make`, run with validation errors caught: what the device refused is returned as `code`, in a sentence that
    /// begins with `what`.
    pub(crate) async fn validated<T>(
        &self,
        code: &'static str,
        what: &str,
        make: impl FnOnce(&wgpu::Device) -> T,
    ) -> Result<T, GpuError> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let made = make(&self.device);
        match scope.pop().await {
            None => Ok(made),
            Some(e) => {
                // The description holds the compiler's diagnostic, where the error's own words are its kind alone.
                let why = match &e {
                    wgpu::Error::Validation { description, .. } | wgpu::Error::Internal { description, .. } => {
                        description.trim_end().to_string()
                    }
                    _ => e.to_string(),
                };
                Err(GpuError::new(code, format!("{what} was refused on {}: {why}", self.adapter)))
            }
        }
    }

    /// The bytes of `buffer` (made `MAP_READ`), once the work submitted before has finished.
    pub(crate) async fn read(&self, buffer: &wgpu::Buffer) -> Result<Vec<u8>, GpuError> {
        self.read_part(buffer, buffer.size()).await
    }

    /// The first `bytes` of `buffer` (made `MAP_READ`), once the work submitted before has finished.
    pub(crate) async fn read_part(&self, buffer: &wgpu::Buffer, bytes: u64) -> Result<Vec<u8>, GpuError> {
        self.read_with(buffer, bytes, <[u8]>::to_vec).await
    }

    /// What `read` makes of the first `bytes` of `buffer` (made `MAP_READ`), read where the buffer is mapped, once
    /// the work submitted before has finished: no copy is made but what `read` makes.
    ///
    /// However this ends, `buffer` is left unmapped, and may be written and read again at once: where it is read, where
    /// it cannot be, and where the caller drops it part way, as an editor does that no longer wants the answer. A
    /// buffer mapped, or waiting to be, is refused by the next submission that uses it.
    pub(crate) async fn read_with<T>(
        &self,
        buffer: &wgpu::Buffer,
        bytes: u64,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, GpuError> {
        let mapped = Mapped::default();
        let state = Arc::clone(&mapped.0);
        // Made before the map is asked for, so dropped after everything below, a view of the bytes among it.
        let _unmapped = Unmapped(buffer);
        buffer.map_async(wgpu::MapMode::Read, ..bytes, move |result| {
            let mut state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.0 = Some(result.map_err(|e| e.to_string()));
            if let Some(waker) = state.1.take() {
                waker.wake();
            }
        });
        // Natively the map is made when the device is polled. A browser's WebGPU makes it when the browser's own loop
        // gets to it, and cannot be waited on: asked to, wgpu says so as an error (found by the browser tests, card
        // rocketfactory-32), so there the map is only awaited.
        #[cfg(not(target_arch = "wasm32"))]
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map_err(|e| GpuError::new("readback_failed", format!("waiting for {} failed: {e}", self.adapter)))?;
        mapped
            .await
            .map_err(|e| GpuError::new("readback_failed", format!("the result could not be read back: {e}")))?;
        let bytes = buffer
            .slice(..bytes)
            .get_mapped_range()
            .map_err(|e| GpuError::new("readback_failed", format!("the readback did not map: {e}")))?;
        Ok(read(&bytes))
    }
}

/// Unmaps its buffer as it is dropped. A map still waited for is called off, and one not there is nothing to undo
/// (WebGPU's `unmap` raises no error).
struct Unmapped<'a>(&'a wgpu::Buffer);

impl Drop for Unmapped<'_> {
    fn drop(&mut self) {
        self.0.unmap();
    }
}

/// Where a buffer's map stands: its answer once it has come, and the waker to tell when it does.
type MapState = (Option<Result<(), String>>, Option<Waker>);

/// A buffer's map, awaited.
#[derive(Default)]
struct Mapped(Arc<Mutex<MapState>>);

impl Future for Mapped {
    type Output = Result<(), String>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.0.take() {
            Some(answer) => Poll::Ready(answer),
            None => {
                state.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// `future`, run to its end on this thread: for a caller that has a thread to block (the command line, the tests).
/// A browser's worker awaits instead.
#[cfg(not(target_arch = "wasm32"))]
pub fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        // Woken when the future can go on; the timeout keeps a future that forgets to wake from hanging forever.
        std::thread::park_timeout(std::time::Duration::from_millis(10));
    }
}
