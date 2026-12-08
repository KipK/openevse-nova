//! Heap / stack diagnostics (D6: "log free heap at start and periodically").
use esp_idf_svc::sys;
use log::info;

pub fn log_heap(tag: &str) {
    // SAFETY: plain ESP-IDF getters, no preconditions.
    let (free, min_free, internal, largest) = unsafe {
        (
            sys::esp_get_free_heap_size(),
            sys::esp_get_minimum_free_heap_size(),
            sys::esp_get_free_internal_heap_size(),
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
        )
    };
    info!(
        "heap[{tag}] free={free} internal={internal} largest_block={largest} min_ever={min_free}"
    );
}

/// Stack high-water mark of the calling task, in bytes still unused.
pub fn log_stack(tag: &str) {
    // SAFETY: NULL means "calling task".
    let words = unsafe { sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) };
    info!(
        "stack[{tag}] min_free_bytes={}",
        words as usize * core::mem::size_of::<usize>()
    );
}

pub fn free_heap() -> u32 {
    // SAFETY: plain getter.
    unsafe { sys::esp_get_free_heap_size() }
}

pub fn min_free_heap() -> u32 {
    // SAFETY: plain getter.
    unsafe { sys::esp_get_minimum_free_heap_size() }
}

pub fn uptime_ms() -> u64 {
    // SAFETY: plain getter.
    (unsafe { sys::esp_timer_get_time() } / 1000) as u64
}

/// Periodic heap log; also shows the stack margin of the main/diag task.
pub fn spawn_periodic(period_s: u64) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("diag".into())
        .stack_size(3072)
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(period_s));
            log_heap("periodic");
            log_stack("diag");
        })?;
    Ok(())
}
