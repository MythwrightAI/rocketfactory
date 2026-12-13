//! Where a kernel's work runs: on the calling thread, or on a pool of threads of a given size.

/// How many threads a kernel may use, and the pool that holds them when there is more than one.
pub struct Exec {
    threads: usize,
    #[cfg(feature = "parallel")]
    pool: Option<rayon::ThreadPool>,
}

impl Exec {
    /// An executor of `threads` threads; 1 runs everything on the calling thread with no pool.
    pub fn new(threads: usize) -> Result<Self, String> {
        if threads == 0 {
            return Err("the number of threads must be at least 1".into());
        }
        #[cfg(feature = "parallel")]
        {
            let pool = if threads == 1 {
                None
            } else {
                Some(
                    rayon::ThreadPoolBuilder::new()
                        .num_threads(threads)
                        .thread_name(|i| format!("rf-{i}"))
                        .build()
                        .map_err(|e| format!("could not start {threads} threads: {e}"))?,
                )
            };
            Ok(Self { threads, pool })
        }
        #[cfg(not(feature = "parallel"))]
        {
            if threads > 1 {
                return Err(format!("this build has no threads, and {threads} were asked for; ask for 1"));
            }
            Ok(Self { threads })
        }
    }

    /// An executor on a pool its caller built: where threads are started by the host rather than by the
    /// standard library, as in WebAssembly, whose workers the host starts.
    #[cfg(feature = "parallel")]
    pub fn from_pool(pool: rayon::ThreadPool) -> Self {
        let threads = pool.current_num_threads();
        Self { threads, pool: (threads > 1).then_some(pool) }
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Calls `work` on each `chunk`-long piece of `data` with its index, spread over the threads. Each thread
    /// makes its own scratch with `scratch` and hands it to every piece it takes.
    pub fn for_each_chunk<T, S>(
        &self,
        data: &mut [T],
        chunk: usize,
        scratch: impl Fn() -> S + Sync + Send,
        work: impl Fn(&mut S, usize, &mut [T]) + Sync + Send,
    ) where
        T: Send,
    {
        #[cfg(feature = "parallel")]
        if let Some(pool) = &self.pool {
            use rayon::prelude::*;
            // rayon's for_each_init makes a scratch for each piece of work it splits off, which over chunks is nearly
            // every chunk: the composite's 1 MB tile of f32 was allocated and zeroed about 900 times a run at 8192
            // (most costly on Windows, whose allocator hands large blocks back to the system). Groups of chunks, a
            // few for each thread, keep stealing for balance and make a scratch a few times a thread.
            let pieces = data.len().div_ceil(chunk);
            let per = (pieces / (self.threads * 4)).max(1);
            pool.install(|| {
                data.par_chunks_mut(chunk * per).enumerate().for_each_init(&scratch, |s, (g, group)| {
                    for (j, piece) in group.chunks_mut(chunk).enumerate() {
                        work(s, g * per + j, piece);
                    }
                });
            });
            return;
        }
        let mut s = scratch();
        for (i, piece) in data.chunks_mut(chunk).enumerate() {
            work(&mut s, i, piece);
        }
    }
}
