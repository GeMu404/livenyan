use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub struct Stats {
    pub present_decodes: AtomicU64,
    pub present_frame_reads: AtomicU64,
    pub cache_writes: AtomicU64,
    pub uploads: AtomicU64,
    pub reuploads_static: AtomicU64,
    pub submits: AtomicU64,
    pub missing_quads: AtomicU64,
    pub readbacks: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub present_decodes: u64,
    pub present_frame_reads: u64,
    pub cache_writes: u64,
    pub uploads: u64,
    pub reuploads_static: u64,
    pub submits: u64,
    pub missing_quads: u64,
    pub readbacks: u64,
    pub cpu_pixel_bytes: u64,
    pub gpu_bytes: u64,
}

impl Stats {
    pub fn snapshot(&self, cpu_pixel_bytes: u64, gpu_bytes: u64) -> StatsSnapshot {
        StatsSnapshot {
            present_decodes: self.present_decodes.load(Ordering::Relaxed),
            present_frame_reads: self.present_frame_reads.load(Ordering::Relaxed),
            cache_writes: self.cache_writes.load(Ordering::Relaxed),
            uploads: self.uploads.load(Ordering::Relaxed),
            reuploads_static: self.reuploads_static.load(Ordering::Relaxed),
            submits: self.submits.load(Ordering::Relaxed),
            missing_quads: self.missing_quads.load(Ordering::Relaxed),
            readbacks: self.readbacks.load(Ordering::Relaxed),
            cpu_pixel_bytes,
            gpu_bytes,
        }
    }
}
