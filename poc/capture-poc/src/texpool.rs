//! Application-owned GPU texture pool and GPU copy timing (Task 004, AR-07/AR-12).
//!
//! A Windows Graphics Capture frame must be closed promptly (its buffer returns to the frame pool). When the scheduler needs
//! the newest frame for later slots it therefore holds a COPY in a texture owned by the application:
//!
//! * the copy is a GPU-to-GPU `CopyResource` on the capture device; no pixel data is read back to system memory (the 320x8
//!   id strip of the diagnostic path is the only readback and is separate);
//! * the pool is bounded (`max_total` textures alive at once, including leases held by the scheduler and the consumer);
//!   when it is exhausted the frame is NOT copied and the caller counts a drop — memory never grows with load;
//! * ownership is explicit: a [`Lease`] owns one texture; dropping it returns the texture to the pool, or destroys it when
//!   the pool was resized in the meantime (stale generation);
//! * this is NOT zero-copy: each selected frame costs one GPU copy (measured by [`CopyTimer`]).
//!
//! Single-threaded by design (`Rc`/`Cell`): the consumer thread owns the pool, the scheduler and every lease.

#![allow(unsafe_code)] // D3D11 resource/query creation and readback of GPU timestamps; SAFETY comments below

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11DeviceContext, ID3D11Query, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

use crate::stream_stats::Hist;

/// `D3D11_ASYNC_GETDATA_DONOTFLUSH`.
const DO_NOT_FLUSH: u32 = 1;

/// Counters of the pool (all exact, constant memory).
#[derive(Debug, Clone, Copy, Default)]
pub struct PoolStats {
    /// Textures created over the lifetime of the pool.
    pub created: u64,
    /// Textures destroyed (stale generation after a resize).
    pub destroyed: u64,
    /// `acquire` calls refused because `max_total` textures were alive.
    pub exhausted: u64,
    /// Number of size changes (pool generations).
    pub resizes: u64,
    /// Highest number of simultaneously leased textures.
    pub max_leased: usize,
}

#[derive(Debug)]
struct Shared {
    device: ID3D11Device,
    free: RefCell<Vec<ID3D11Texture2D>>,
    size: Cell<(u32, u32)>,
    generation: Cell<u64>,
    alive: Cell<usize>,
    leased: Cell<usize>,
    max_total: usize,
    stats: Cell<PoolStats>,
}

/// Bounded pool of equally sized B8G8R8A8 textures.
#[derive(Debug)]
pub struct TexPool {
    shared: Rc<Shared>,
}

/// Exclusive ownership of one pooled texture; returns it to the pool on drop.
#[derive(Debug)]
pub struct Lease {
    tex: Option<ID3D11Texture2D>,
    home: Rc<Shared>,
    generation: u64,
    /// Decoded synthetic frame id (validation only; production frames have none).
    pub id: Option<u32>,
}

impl Lease {
    /// The texture owned by this lease.
    ///
    /// # Panics
    /// Never in practice: the texture is only taken in `drop`.
    #[must_use]
    pub fn texture(&self) -> &ID3D11Texture2D {
        self.tex
            .as_ref()
            .expect("lease owns its texture until dropped")
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let home = &self.home;
        home.leased.set(home.leased.get().saturating_sub(1));
        if let Some(t) = self.tex.take() {
            if self.generation == home.generation.get() {
                home.free.borrow_mut().push(t);
            } else {
                drop(t);
                home.alive.set(home.alive.get().saturating_sub(1));
                let mut s = home.stats.get();
                s.destroyed += 1;
                home.stats.set(s);
            }
        }
    }
}

impl TexPool {
    /// Creates an empty pool that never holds more than `max_total` textures (clamped to 1..=16).
    #[must_use]
    pub fn new(device: &ID3D11Device, max_total: usize) -> Self {
        Self {
            shared: Rc::new(Shared {
                device: device.clone(),
                free: RefCell::new(Vec::new()),
                size: Cell::new((0, 0)),
                generation: Cell::new(0),
                alive: Cell::new(0),
                leased: Cell::new(0),
                max_total: max_total.clamp(1, 16),
                stats: Cell::new(PoolStats::default()),
            }),
        }
    }

    /// Leases a texture of exactly `size`; `None` when the pool is exhausted or the device refused the allocation.
    pub fn acquire(&self, size: (u32, u32)) -> Option<Lease> {
        let sh = &self.shared;
        let mut st = sh.stats.get();
        if size != sh.size.get() {
            // new generation: free textures of the old size are destroyed now, leased ones when they come back
            let old = sh.free.borrow_mut().drain(..).count();
            sh.alive.set(sh.alive.get().saturating_sub(old));
            st.destroyed += old as u64;
            st.resizes += u64::from(sh.size.get() != (0, 0));
            sh.size.set(size);
            sh.generation.set(sh.generation.get() + 1);
        }
        let tex = if let Some(t) = sh.free.borrow_mut().pop() {
            t
        } else if sh.alive.get() < sh.max_total {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                // SRV + render target: measured in Task 006 (D04) that the D3D11 video processor refuses an SRV-only texture
                // as input (CreateVideoProcessorInputView E_INVALIDARG on the NVIDIA driver); the pooled copy now serves the encoder too
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                ..Default::default()
            };
            let mut out: Option<ID3D11Texture2D> = None;
            // SAFETY: valid device; `desc` and `out` are live locals.
            let r = unsafe { sh.device.CreateTexture2D(&desc, None, Some(&mut out)) };
            match (r, out) {
                (Ok(()), Some(t)) => {
                    sh.alive.set(sh.alive.get() + 1);
                    st.created += 1;
                    t
                }
                _ => {
                    sh.stats.set(st);
                    return None;
                }
            }
        } else {
            st.exhausted += 1;
            sh.stats.set(st);
            return None;
        };
        sh.leased.set(sh.leased.get() + 1);
        st.max_leased = st.max_leased.max(sh.leased.get());
        sh.stats.set(st);
        Some(Lease {
            tex: Some(tex),
            home: Rc::clone(&self.shared),
            generation: sh.generation.get(),
            id: None,
        })
    }

    /// Counters.
    #[must_use]
    pub fn stats(&self) -> PoolStats {
        self.shared.stats.get()
    }

    /// Textures currently alive (free + leased).
    #[must_use]
    pub fn alive(&self) -> usize {
        self.shared.alive.get()
    }

    /// Leases currently outstanding.
    #[must_use]
    pub fn leased(&self) -> usize {
        self.shared.leased.get()
    }
}

/// Samples the GPU execution time of the copy for every `every`-th copy (one measurement in flight at a time).
#[derive(Debug)]
pub struct CopyTimer {
    disjoint: ID3D11Query,
    begin: ID3D11Query,
    end: ID3D11Query,
    inflight: bool,
    every: u64,
    counter: u64,
    /// GPU copy duration in milliseconds (half-bucket error 1/32 ms; see `Hist`).
    pub gpu_ms: Hist,
    /// Measurements discarded because the GPU clock was disjoint.
    pub disjoint_discards: u64,
    /// Measurements started.
    pub started: u64,
}

fn make_query(
    device: &ID3D11Device,
    q: windows::Win32::Graphics::Direct3D11::D3D11_QUERY,
) -> Option<ID3D11Query> {
    let desc = D3D11_QUERY_DESC {
        Query: q,
        MiscFlags: 0,
    };
    let mut out: Option<ID3D11Query> = None;
    // SAFETY: valid device; `desc` and `out` are live locals.
    unsafe { device.CreateQuery(&desc, Some(&mut out)) }.ok()?;
    out
}

impl CopyTimer {
    /// Creates the timer; `None` when the device does not support timestamp queries.
    #[must_use]
    pub fn new(device: &ID3D11Device, every: u64) -> Option<Self> {
        Some(Self {
            disjoint: make_query(device, D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            begin: make_query(device, D3D11_QUERY_TIMESTAMP)?,
            end: make_query(device, D3D11_QUERY_TIMESTAMP)?,
            inflight: false,
            every: every.max(1),
            counter: 0,
            gpu_ms: Hist::millis(),
            disjoint_discards: 0,
            started: 0,
        })
    }

    /// Call right before the copy. Returns whether this copy is being timed (then call [`Self::stop`] right after it).
    pub fn start(&mut self, ctx: &ID3D11DeviceContext) -> bool {
        self.counter += 1;
        if self.inflight || !self.counter.is_multiple_of(self.every) {
            return false;
        }
        // SAFETY: valid context and queries created on its device; used only by this thread.
        unsafe {
            ctx.Begin(&self.disjoint);
            ctx.End(&self.begin);
        }
        self.inflight = true;
        self.started += 1;
        true
    }

    /// Call right after the copy of a timed frame.
    pub fn stop(&self, ctx: &ID3D11DeviceContext) {
        // SAFETY: valid context and queries; pairs with the `Begin`/`End` of `start`.
        unsafe {
            ctx.End(&self.end);
            ctx.End(&self.disjoint);
        }
    }

    /// Non-blocking: collects the result of an in-flight measurement when the GPU has finished it.
    pub fn poll(&mut self, ctx: &ID3D11DeviceContext) {
        if !self.inflight {
            return;
        }
        let mut dj = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        // SAFETY: valid context/query; `dj` is a live local of the size passed. S_FALSE (not ready) maps to Ok(()) in the
        // bindings, so readiness is detected through the sentinel below (Frequency stays 0 until data is written).
        let r = unsafe {
            ctx.GetData(
                &self.disjoint,
                Some((&raw mut dj).cast()),
                size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>() as u32,
                DO_NOT_FLUSH,
            )
        };
        if r.is_err() || dj.Frequency == 0 {
            return; // not ready yet (or failed: retried on the next poll; `inflight` stays set)
        }
        let (mut t0, mut t1) = (u64::MAX, u64::MAX);
        // SAFETY: valid context/queries; `t0`/`t1` are live u64 locals of the size passed.
        let (ok0, ok1) = unsafe {
            (
                ctx.GetData(&self.begin, Some((&raw mut t0).cast()), 8, DO_NOT_FLUSH),
                ctx.GetData(&self.end, Some((&raw mut t1).cast()), 8, DO_NOT_FLUSH),
            )
        };
        if ok0.is_err() || ok1.is_err() || t0 == u64::MAX || t1 == u64::MAX {
            return;
        }
        self.inflight = false;
        if dj.Disjoint.as_bool() || t1 < t0 {
            self.disjoint_discards += 1;
        } else {
            self.gpu_ms
                .add((t1 - t0) as f64 * 1000.0 / dj.Frequency as f64);
        }
    }
}
