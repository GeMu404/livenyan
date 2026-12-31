//! Almacén de recursos. El decode corre en workers. El hilo de present solo sube lo ya listo.

use super::stats::Stats;
use crate::gal::{self, Image};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    Missing,
    Pending,
    Cpu,
    Gpu,
    Failed,
}

struct Slot {
    source: Arc<[u8]>,
    image: Option<Arc<Image>>,
    pending_frame: Option<(usize, Vec<u8>)>,
    next_frame: Option<(usize, Vec<u8>)>,
    uploaded_frame: Option<usize>,
    want_frame: usize,
    state: Ready,
    gpu_bytes: u64,
    size: (u32, u32),
    delays: Vec<u32>,
    error: Option<String>,
    hold_cpu: bool,
}

struct Inner {
    slots: HashMap<String, Slot>,
    gpu_budget: usize,
    evicted: Vec<String>,
    needed: HashSet<String>,
    track_needed: bool,
    urgent_queued: HashSet<String>,
    prefetch_queued: HashSet<String>,
    frame_queued: HashSet<String>,
    frame_busy: HashSet<String>,
    frame_jobs: u64,
    frame_miss: u64,
    frame_pending: u64,
}

pub struct Store {
    inner: Arc<Mutex<Inner>>,
    queue: crossbeam_channel::Sender<String>,
    prefetch: crossbeam_channel::Sender<String>,
    frames: crossbeam_channel::Sender<String>,
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
    pub stats: Arc<Stats>,
}

impl Store {
    pub fn new(threads: usize, _cpu_budget: usize, gpu_budget: usize) -> Self {
        let inner = Arc::new(Mutex::new(Inner {
            slots: HashMap::new(),
            gpu_budget,
            evicted: Vec::new(),
            needed: HashSet::new(),
            track_needed: false,
            urgent_queued: HashSet::new(),
            prefetch_queued: HashSet::new(),
            frame_queued: HashSet::new(),
            frame_busy: HashSet::new(),
            frame_jobs: 0,
            frame_miss: 0,
            frame_pending: 0,
        }));
        let (queue, rx) = crossbeam_channel::unbounded();
        let (prefetch, prefetch_rx) = crossbeam_channel::unbounded();
        let (frames, frames_rx) = crossbeam_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Stats::default());
        let mut workers = Vec::new();
        let decode_threads = threads.max(1);
        let frame_threads = threads.max(1);
        for _ in 0..decode_threads {
            let inner = inner.clone();
            let rx = rx.clone();
            let prefetch_rx = prefetch_rx.clone();
            let frames = frames.clone();
            let queue = queue.clone();
            let stop = stop.clone();
            workers.push(thread::spawn(move || {
                worker(inner, rx, prefetch_rx, queue, frames, stop)
            }));
        }
        for _ in 0..frame_threads {
            let inner = inner.clone();
            let frames_rx = frames_rx.clone();
            let stop = stop.clone();
            workers.push(thread::spawn(move || frame_worker(inner, frames_rx, stop)));
        }
        Self {
            inner,
            queue,
            prefetch,
            frames,
            stop,
            workers,
            stats,
        }
    }

    pub fn frame_debug(&self) -> (u64, u64, u64, usize) {
        let inner = self.inner.lock().unwrap();
        (
            inner.frame_jobs,
            inner.frame_miss,
            inner.frame_pending,
            self.queue.len() + self.frames.len(),
        )
    }

    fn enqueue_urgent(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        let mut inner = self.inner.lock().unwrap();
        if inner.urgent_queued.insert(id.to_string()) {
            drop(inner);
            let _ = self.queue.send(id.to_string());
        }
    }

    fn enqueue_frame(&self, id: &str) {
        enqueue_frame(&self.inner, &self.frames, &self.queue, id);
    }

    fn enqueue_prefetch(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        let mut inner = self.inner.lock().unwrap();
        if inner.prefetch_queued.insert(id.to_string()) {
            drop(inner);
            let _ = self.prefetch.send(id.to_string());
        }
    }

    pub fn prepare(&self, id: &str, source: Arc<[u8]>) {
        let mut inner = self.inner.lock().unwrap();
        if inner.slots.contains_key(id) {
            return;
        }
        inner.slots.insert(
            id.to_string(),
            Slot {
                source,
                image: None,
                pending_frame: None,
                next_frame: None,
                uploaded_frame: None,
                want_frame: 0,
                state: Ready::Pending,
                gpu_bytes: 0,
                size: (0, 0),
                delays: Vec::new(),
                error: None,
                hold_cpu: false,
            },
        );
        drop(inner);
        self.enqueue_urgent(id);
    }

    pub fn prepare_prefetch(&self, id: &str, source: Arc<[u8]>) {
        let mut inner = self.inner.lock().unwrap();
        if inner.slots.contains_key(id) {
            return;
        }
        inner.slots.insert(
            id.to_string(),
            Slot {
                source,
                image: None,
                pending_frame: None,
                next_frame: None,
                uploaded_frame: None,
                want_frame: 0,
                state: Ready::Pending,
                gpu_bytes: 0,
                size: (0, 0),
                delays: Vec::new(),
                error: None,
                hold_cpu: false,
            },
        );
        drop(inner);
        self.enqueue_prefetch(id);
    }

    pub fn prepare_rgba(&self, id: &str, w: u32, h: u32, rgba: Vec<u8>) {
        self.update_video(id, w, h, rgba);
    }

    pub fn update_video(&self, id: &str, w: u32, h: u32, rgba: Vec<u8>) {
        let mut inner = self.inner.lock().unwrap();
        let slot = inner.slots.entry(id.to_string()).or_insert_with(|| Slot {
            source: Arc::from([]),
            image: None,
            pending_frame: None,
            next_frame: None,
            uploaded_frame: None,
            want_frame: 0,
            state: Ready::Cpu,
            gpu_bytes: 0,
            size: (w, h),
            delays: Vec::new(),
            error: None,
            hold_cpu: false,
        });
        slot.size = (w, h);
        slot.pending_frame = Some((0, rgba));
        slot.next_frame = None;
        if slot.state != Ready::Gpu {
            slot.state = Ready::Cpu;
        }
    }

    pub fn settled(&self, id: &str) -> bool {
        matches!(self.state(id), Ready::Gpu | Ready::Failed)
    }

    pub fn size(&self, id: &str) -> Option<(u32, u32)> {
        let inner = self.inner.lock().unwrap();
        let slot = inner.slots.get(id)?;
        (slot.size.0 > 0 && slot.size.1 > 0).then_some(slot.size)
    }

    pub fn ready(&self, id: &str) -> bool {
        self.inner
            .lock()
            .unwrap()
            .slots
            .get(id)
            .is_some_and(|slot| slot.state == Ready::Gpu)
    }

    pub fn state(&self, id: &str) -> Ready {
        self.inner
            .lock()
            .unwrap()
            .slots
            .get(id)
            .map(|slot| slot.state)
            .unwrap_or(Ready::Missing)
    }

    pub fn request_frame(&self, id: &str, frame: usize) {
        let mut inner = self.inner.lock().unwrap();
        let Some(slot) = inner.slots.get_mut(id) else {
            return;
        };
        if slot.want_frame == frame && slot.uploaded_frame == Some(frame) {
            return;
        }
        slot.want_frame = frame;
        if slot.uploaded_frame == Some(frame) {
            return;
        }
        if slot
            .next_frame
            .as_ref()
            .is_some_and(|(next, _)| *next == frame)
        {
            let (_, pixels) = slot.next_frame.take().unwrap();
            slot.pending_frame = Some((frame, pixels));
        }
        drop(inner);
        self.enqueue_frame(id);
    }

    pub fn take_cpu_upload(&self, id: &str) -> Option<(u32, u32, Vec<u8>, usize, bool)> {
        let mut inner = self.inner.lock().unwrap();
        let slot = inner.slots.get_mut(id)?;
        if let Some((frame, pixels)) = slot.pending_frame.take() {
            let (w, h) = if slot.size.0 > 0 {
                slot.size
            } else {
                let image = slot.image.as_ref()?;
                (image.w, image.h)
            };
            let drop_static = slot
                .image
                .as_ref()
                .is_none_or(|image| image.frame_count() == 1)
                && slot.delays.is_empty();
            return Some((w, h, pixels, frame, drop_static && frame == 0));
        }
        if slot.state != Ready::Cpu {
            return None;
        }
        let image = slot.image.as_ref()?;
        Some((
            image.w,
            image.h,
            image.rgba.clone(),
            0,
            image.frame_count() == 1,
        ))
    }

    pub fn cpu_ids(&self) -> Vec<String> {
        let inner = self.inner.lock().unwrap();
        inner
            .slots
            .iter()
            .filter(|(_, slot)| slot.state == Ready::Cpu || slot.pending_frame.is_some())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Arranca un cuadro: solo lo marcado después puede ocupar GPU si hay tope.
    pub fn begin_frame(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.track_needed = true;
        inner.needed.clear();
    }

    pub fn mark_needed(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        let requeue = {
            let mut inner = self.inner.lock().unwrap();
            inner.track_needed = true;
            inner.needed.insert(id.to_string());
            inner.slots.get(id).is_some_and(|slot| {
                slot.state == Ready::Pending && slot.image.is_none() && !slot.source.is_empty()
            })
        };
        if requeue {
            self.enqueue_urgent(id);
        }
    }

    pub fn upload_ids(&self) -> Vec<String> {
        let inner = self.inner.lock().unwrap();
        inner
            .slots
            .iter()
            .filter(|(id, slot)| {
                if slot.state != Ready::Cpu && slot.pending_frame.is_none() {
                    return false;
                }
                !inner.track_needed || inner.needed.contains(*id) || slot.source.is_empty()
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn mark_gpu(&self, id: &str, frame: usize, bytes: u64, drop_static_cpu: bool) {
        let mut inner = self.inner.lock().unwrap();
        let Some(slot) = inner.slots.get_mut(id) else {
            return;
        };
        if drop_static_cpu
            && !slot.source.is_empty()
            && slot.delays.is_empty()
            && slot.uploaded_frame == Some(0)
            && slot.state == Ready::Gpu
        {
            self.stats.reuploads_static.fetch_add(1, Ordering::Relaxed);
        }
        slot.uploaded_frame = Some(frame);
        slot.gpu_bytes = bytes;
        slot.state = Ready::Gpu;
        if drop_static_cpu && !slot.hold_cpu {
            slot.image = None;
            slot.next_frame = None;
        }
        let requeue = evict(&mut inner);
        let animated = !drop_static_cpu;
        drop(inner);
        for id in requeue {
            self.enqueue_urgent(&id);
        }
        if animated {
            self.enqueue_frame(id);
        }
    }

    pub fn take_evicted(&self) -> Vec<String> {
        let mut inner = self.inner.lock().unwrap();
        std::mem::take(&mut inner.evicted)
    }

    pub fn uploaded_frame(&self, id: &str) -> Option<usize> {
        self.inner
            .lock()
            .unwrap()
            .slots
            .get(id)
            .and_then(|slot| slot.uploaded_frame)
    }

    /// Frame pedido, frame ya en GPU, y si hay píxeles pendientes de subir.
    pub fn frame_status(&self, id: &str) -> (usize, Option<usize>, bool) {
        let inner = self.inner.lock().unwrap();
        inner
            .slots
            .get(id)
            .map(|slot| {
                (
                    slot.want_frame,
                    slot.uploaded_frame,
                    slot.pending_frame.is_some(),
                )
            })
            .unwrap_or((0, None, false))
    }

    pub fn keep_cpu(&self, id: &str) {
        if let Some(slot) = self.inner.lock().unwrap().slots.get_mut(id) {
            slot.hold_cpu = true;
        }
    }

    pub fn cpu_image(&self, id: &str) -> Option<Arc<Image>> {
        self.inner
            .lock()
            .unwrap()
            .slots
            .get(id)
            .and_then(|slot| slot.image.clone())
    }

    pub fn peek_pixels(&self, id: &str, frame: usize) -> Option<(u32, u32, Vec<u8>)> {
        let inner = self.inner.lock().unwrap();
        let slot = inner.slots.get(id)?;
        if slot
            .pending_frame
            .as_ref()
            .is_some_and(|(n, _)| *n == frame)
        {
            let pixels = slot.pending_frame.as_ref()?.1.clone();
            return Some((slot.size.0, slot.size.1, pixels));
        }
        if slot.next_frame.as_ref().is_some_and(|(n, _)| *n == frame) {
            let pixels = slot.next_frame.as_ref()?.1.clone();
            return Some((slot.size.0, slot.size.1, pixels));
        }
        if slot.uploaded_frame == Some(frame) && frame == 0 {
            let image = slot.image.as_ref()?;
            return Some((image.w, image.h, image.rgba.clone()));
        }
        None
    }

    pub fn delays(&self, id: &str) -> Vec<u32> {
        self.inner
            .lock()
            .unwrap()
            .slots
            .get(id)
            .map(|slot| slot.delays.clone())
            .unwrap_or_default()
    }

    pub fn usage(&self) -> (u64, u64) {
        let inner = self.inner.lock().unwrap();
        let cpu = inner
            .slots
            .values()
            .map(|slot| {
                slot.image
                    .as_ref()
                    .map(|image| image.resident_bytes() as u64)
                    .unwrap_or(0)
                    + slot
                        .pending_frame
                        .as_ref()
                        .map(|(_, pixels)| pixels.len() as u64)
                        .unwrap_or(0)
                    + slot
                        .next_frame
                        .as_ref()
                        .map(|(_, pixels)| pixels.len() as u64)
                        .unwrap_or(0)
            })
            .sum();
        let gpu = inner.slots.values().map(|slot| slot.gpu_bytes).sum();
        (cpu, gpu)
    }

    pub fn snapshot(&self) -> super::stats::StatsSnapshot {
        let (cpu, gpu) = self.usage();
        self.stats.snapshot(cpu, gpu)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn enqueue_frame(
    inner: &Mutex<Inner>,
    frames: &crossbeam_channel::Sender<String>,
    decode: &crossbeam_channel::Sender<String>,
    id: &str,
) {
    if id.is_empty() {
        return;
    }
    let mut guard = inner.lock().unwrap();
    let Some(slot) = guard.slots.get(id) else {
        return;
    };
    if slot.image.is_none() {
        if slot.state == Ready::Failed {
            return;
        }
        if guard.urgent_queued.insert(id.to_string()) {
            drop(guard);
            let _ = decode.send(id.to_string());
        }
        return;
    }
    let animated = slot
        .image
        .as_ref()
        .is_some_and(|image| image.frame_count() > 1);
    if !animated {
        return;
    }
    if guard.frame_queued.insert(id.to_string()) {
        drop(guard);
        let _ = frames.send(id.to_string());
    }
}

fn worker(
    inner: Arc<Mutex<Inner>>,
    rx: crossbeam_channel::Receiver<String>,
    prefetch: crossbeam_channel::Receiver<String>,
    decode: crossbeam_channel::Sender<String>,
    frames: crossbeam_channel::Sender<String>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        let (id, urgent) = if let Ok(id) = rx.try_recv() {
            (id, true)
        } else if let Ok(id) = rx.recv_timeout(std::time::Duration::from_millis(5)) {
            (id, true)
        } else if let Ok(id) = prefetch.try_recv() {
            (id, false)
        } else {
            continue;
        };
        {
            let mut guard = inner.lock().unwrap();
            if urgent {
                guard.urgent_queued.remove(&id);
            } else {
                guard.prefetch_queued.remove(&id);
            }
        }
        decode_image(&inner, &id);
        enqueue_frame(&inner, &frames, &decode, &id);
    }
}

fn frame_worker(
    inner: Arc<Mutex<Inner>>,
    frames: crossbeam_channel::Receiver<String>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        let id = if let Ok(id) = frames.try_recv() {
            id
        } else if let Ok(id) = frames.recv_timeout(std::time::Duration::from_millis(5)) {
            id
        } else {
            continue;
        };
        {
            let mut guard = inner.lock().unwrap();
            guard.frame_queued.remove(&id);
            if !guard.frame_busy.insert(id.clone()) {
                continue;
            }
        }
        compose_frames(&inner, &id);
        {
            let mut guard = inner.lock().unwrap();
            guard.frame_busy.remove(&id);
        }
    }
}

fn decode_image(inner: &Mutex<Inner>, id: &str) {
    let (source, have_image) = {
        let guard = inner.lock().unwrap();
        let Some(slot) = guard.slots.get(id) else {
            return;
        };
        if slot.source.is_empty() {
            return;
        }
        (slot.source.clone(), slot.image.is_some())
    };
    if have_image {
        return;
    }
    match gal::decode_runtime(&source) {
        Ok(image) => {
            let mut guard = inner.lock().unwrap();
            if let Some(slot) = guard.slots.get_mut(id) {
                slot.size = (image.w, image.h);
                slot.delays = image.delays.clone();
                slot.image = Some(Arc::new(image));
                if slot.state != Ready::Gpu {
                    slot.state = Ready::Cpu;
                }
            }
        }
        Err(error) => {
            let mut guard = inner.lock().unwrap();
            if let Some(slot) = guard.slots.get_mut(id) {
                slot.state = Ready::Failed;
                slot.error = Some(error.to_string());
            }
        }
    }
}

fn compose_frames(inner: &Mutex<Inner>, id: &str) {
    let image = {
        let guard = inner.lock().unwrap();
        guard.slots.get(id).and_then(|slot| slot.image.clone())
    };
    let Some(image) = image else {
        return;
    };
    if image.frame_count() <= 1 {
        return;
    }
    {
        let mut guard = inner.lock().unwrap();
        guard.frame_jobs = guard.frame_jobs.saturating_add(1);
    }
    // Publicar el frame ya compuesto aunque el INDEX haya avanzado; después perseguir el pedido actual.
    for _ in 0..image.frame_count().max(1) {
        let (want, uploaded, have_pending) = {
            let guard = inner.lock().unwrap();
            let Some(slot) = guard.slots.get(id) else {
                return;
            };
            (
                slot.want_frame,
                slot.uploaded_frame,
                slot.pending_frame
                    .as_ref()
                    .is_some_and(|(frame, _)| *frame == slot.want_frame),
            )
        };
        if uploaded != Some(want) && !have_pending {
            let started = std::time::Instant::now();
            match image.copy_frame(want) {
                Some(pixels) => {
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    let mut guard = inner.lock().unwrap();
                    let Some(slot) = guard.slots.get_mut(id) else {
                        return;
                    };
                    let want_now = slot.want_frame;
                    log::debug!(
                        "gal compose want={want} now={want_now} up={:?} ms={ms:.1} frames={}",
                        slot.uploaded_frame,
                        image.frame_count()
                    );
                    if slot.uploaded_frame != Some(want) {
                        slot.pending_frame = Some((want, pixels));
                        guard.frame_pending = guard.frame_pending.saturating_add(1);
                    }
                    if want_now != want {
                        continue;
                    }
                }
                None => {
                    let mut guard = inner.lock().unwrap();
                    guard.frame_miss = guard.frame_miss.saturating_add(1);
                    log::debug!("frame miss want={want} frames={}", image.frame_count());
                    return;
                }
            }
        }
        let want = {
            let guard = inner.lock().unwrap();
            guard
                .slots
                .get(id)
                .map(|slot| slot.want_frame)
                .unwrap_or(want)
        };
        let next = (want + 1) % image.frame_count();
        let started = std::time::Instant::now();
        if let Some(pixels) = image.copy_frame(next) {
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let mut guard = inner.lock().unwrap();
            if let Some(slot) = guard.slots.get_mut(id) {
                log::debug!(
                    "gal prefetch next={next} want_now={} ms={ms:.1}",
                    slot.want_frame
                );
                if slot.want_frame != want {
                    continue;
                }
                slot.next_frame = Some((next, pixels));
            }
        }
        break;
    }
}

fn evict(inner: &mut Inner) -> Vec<String> {
    let mut gpu: u64 = inner.slots.values().map(|slot| slot.gpu_bytes).sum();
    if gpu <= inner.gpu_budget as u64 {
        return Vec::new();
    }
    let mut ids: Vec<String> = inner.slots.keys().cloned().collect();
    ids.sort();
    let mut requeue = Vec::new();
    for id in ids {
        if gpu <= (inner.gpu_budget as u64).saturating_mul(3) / 4 {
            break;
        }
        if inner.track_needed && inner.needed.contains(&id) {
            continue;
        }
        let Some(slot) = inner.slots.get_mut(&id) else {
            continue;
        };
        if slot.state != Ready::Gpu || slot.source.is_empty() {
            continue;
        }
        gpu = gpu.saturating_sub(slot.gpu_bytes);
        slot.gpu_bytes = 0;
        slot.uploaded_frame = None;
        inner.evicted.push(id.clone());
        if slot.image.is_some() || slot.pending_frame.is_some() {
            slot.state = Ready::Cpu;
        } else {
            slot.state = Ready::Pending;
            slot.next_frame = None;
            if !inner.track_needed || inner.needed.contains(&id) {
                requeue.push(id);
            }
        }
    }
    requeue
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut pixels = vec![0; (w * h * 4) as usize];
        for px in pixels.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&rgba);
        }
        pixels
    }

    #[test]
    fn decode_stays_off_the_caller_until_ready_cpu() {
        let store = Store::new(1, 8 << 20, 8 << 20);
        let gal = gal::encode_galex_rgba(8, 4, &solid(8, 4, [255, 0, 0, 255])).unwrap();
        store.prepare("bg", Arc::from(gal));
        let start = std::time::Instant::now();
        while store.state("bg") == Ready::Pending && start.elapsed().as_millis() < 2000 {
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(store.state("bg"), Ready::Cpu);
        let upload = store.take_cpu_upload("bg").expect("cpu pixels");
        assert_eq!((upload.0, upload.1), (8, 4));
        store.mark_gpu("bg", 0, 8 * 4 * 4, true);
        assert!(store.ready("bg"));
        assert_eq!(store.usage().0, 0);
    }

    #[test]
    fn animation_keeps_only_requested_frame_pending() {
        let store = Store::new(1, 8 << 20, 8 << 20);
        let a = solid(4, 4, [255, 0, 0, 255]);
        let b = solid(4, 4, [0, 255, 0, 255]);
        let gal = gal::encode_galex_anim(4, 4, &[a, b], &[40, 40]).unwrap();
        store.prepare("anim", Arc::from(gal));
        let start = std::time::Instant::now();
        while store.state("anim") != Ready::Cpu && start.elapsed().as_millis() < 2000 {
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(store.delays("anim"), vec![40, 40]);
        store.mark_gpu("anim", 0, 4 * 4 * 4, false);
        store.request_frame("anim", 1);
        let start = std::time::Instant::now();
        let upload = loop {
            if let Some(upload) = store.take_cpu_upload("anim") {
                break upload;
            }
            assert!(start.elapsed().as_millis() < 2000);
            thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(upload.3, 1);
        assert_eq!(&upload.2[0..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn video_update_replaces_the_pending_frame() {
        let store = Store::new(1, 8 << 20, 8 << 20);
        store.update_video("movie", 2, 1, solid(2, 1, [255, 0, 0, 255]));
        store.mark_gpu("movie", 0, 8, true);
        store.update_video("movie", 2, 1, solid(2, 1, [0, 0, 255, 255]));
        let upload = store.take_cpu_upload("movie").expect("video frame");
        assert_eq!(&upload.2[0..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn eviction_keeps_the_visible_texture() {
        let store = Store::new(1, 1 << 20, 64);
        let aaa = gal::encode_galex_rgba(4, 4, &solid(4, 4, [255, 0, 0, 255])).unwrap();
        let zzz = gal::encode_galex_rgba(4, 4, &solid(4, 4, [0, 255, 0, 255])).unwrap();
        store.prepare("aaa", Arc::from(aaa));
        store.prepare("zzz", Arc::from(zzz));
        let start = std::time::Instant::now();
        while (store.state("aaa") != Ready::Cpu || store.state("zzz") != Ready::Cpu)
            && start.elapsed().as_millis() < 2000
        {
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(store.state("aaa"), Ready::Cpu);
        assert_eq!(store.state("zzz"), Ready::Cpu);
        store.begin_frame();
        store.mark_needed("aaa");
        store.mark_gpu("aaa", 0, 64, false);
        store.mark_gpu("zzz", 0, 64, false);
        assert_eq!(store.state("aaa"), Ready::Gpu);
        assert_ne!(store.state("zzz"), Ready::Gpu);
        assert_eq!(store.take_evicted(), vec!["zzz".to_string()]);
        assert!(store.upload_ids().iter().all(|id| id != "zzz"));
    }
}
