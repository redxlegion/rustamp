//! Adapter tests: fake plugin tables built from `extern "C"` functions,
//! adapted through `PluginDspStage`, `PluginInputDecoder` and `PluginVis`.
//!
//! The fakes dereference the raw pointers the adapters hand them, so
//! this test crate opts out of the workspace `unsafe_code` warning.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use wa_audio::{AudioSource, OutputSink, SinkConfig};
use wa_codec::{Decoder, SeekMode};
use wa_core::StreamFormat;
use wa_dsp::DspStage;
use wa_plugin_api::{
    ABI_VERSION, DspPlugin, HostServices, InputFormat, InputPlugin, OutputFormat, OutputPlugin,
    PluginHeader, Str, VisPlugin,
};
use wa_plugin_host::{PluginDspStage, PluginInputDecoder, PluginOutputSink, PluginVis};

fn header<T>(id: &'static str) -> PluginHeader {
    PluginHeader {
        abi_version: ABI_VERSION,
        struct_size: u32::try_from(std::mem::size_of::<T>()).expect("table size fits in u32"),
        id: Str {
            ptr: id.as_ptr(),
            len: u32::try_from(id.len()).expect("id fits in u32"),
        },
        name: Str {
            ptr: id.as_ptr(),
            len: u32::try_from(id.len()).expect("id fits in u32"),
        },
        description: Str {
            ptr: id.as_ptr(),
            len: u32::try_from(id.len()).expect("id fits in u32"),
        },
    }
}

// ---------------------------------------------------------------- DSP fake

extern "C" fn fake_dsp_create(_services: *const HostServices) -> *mut c_void {
    std::ptr::dangling_mut::<c_void>()
}

extern "C" fn fake_dsp_destroy(_instance: *mut c_void) {}

/// Doubles the frame count: each input frame is written twice.
extern "C" fn fake_dsp_process_doubling(
    _instance: *mut c_void,
    samples: *mut i16,
    frames: u32,
    channels: u32,
    _sample_rate: u32,
) -> u32 {
    // SAFETY: the adapter hands us `2 * frames * channels` writable
    // samples and `frames * channels` readable ones. Copy the input
    // out first: the doubled output overlaps the input region.
    unsafe {
        let input = std::slice::from_raw_parts(samples, (frames * channels) as usize);
        let input_copy = input.to_vec();
        let output = std::slice::from_raw_parts_mut(samples, (2 * frames * channels) as usize);
        for frame in 0..frames as usize {
            let src = &input_copy[frame * channels as usize..(frame + 1) * channels as usize];
            let dst = &mut output[(2 * frame) * channels as usize..];
            dst[..src.len()].copy_from_slice(src);
            dst[src.len()..2 * src.len()].copy_from_slice(src);
        }
    }
    2 * frames
}

/// Returns far more frames than the contract allows, without writing
/// the extra data: the adapter must clamp to `2 * frames`.
extern "C" fn fake_dsp_process_overclaiming(
    _instance: *mut c_void,
    _samples: *mut i16,
    frames: u32,
    _channels: u32,
    _sample_rate: u32,
) -> u32 {
    frames * 10
}

fn dsp_table(process: extern "C" fn(*mut c_void, *mut i16, u32, u32, u32) -> u32) -> DspPlugin {
    DspPlugin {
        header: header::<DspPlugin>("dsp_fake"),
        create: Some(fake_dsp_create),
        process: Some(process),
        destroy: Some(fake_dsp_destroy),
    }
}

#[test]
fn dsp_stage_doubles_frames_and_passes_plugin_values() {
    let table = dsp_table(fake_dsp_process_doubling);
    let mut stage = PluginDspStage::new(&table).expect("dsp stage constructed");
    let format = StreamFormat::new(44_100, 2).expect("valid format");
    // Four frames of stereo.
    let input = [0.5f32, -0.5, 0.25, -0.25, -0.5, 0.5, 0.125, -0.125];
    let mut output = vec![0.0f32; input.len() * 2];
    let written = stage.process(&input, &mut output, format);
    assert_eq!(written, 8, "plugin doubling yields 2 * frames");
    // Each input frame appears twice in the output.
    let mut expected = Vec::with_capacity(16);
    for frame in input.chunks(2) {
        expected.extend_from_slice(frame);
        expected.extend_from_slice(frame);
    }
    assert_eq!(&output[..written * 2], &expected[..]);
}

#[test]
fn dsp_stage_clamps_overclaimed_frame_count() {
    let table = dsp_table(fake_dsp_process_overclaiming);
    let mut stage = PluginDspStage::new(&table).expect("dsp stage constructed");
    let format = StreamFormat::new(44_100, 2).expect("valid format");
    let input = [0.5f32, -0.5, 0.25, -0.25];
    let mut output = vec![0.0f32; input.len() * 2];
    let written = stage.process(&input, &mut output, format);
    assert_eq!(written, 4, "overclaimed count clamps to 2 * frames");
}

// -------------------------------------------------------------- input fake

extern "C" fn fake_input_open(_path: Str) -> *mut c_void {
    std::ptr::dangling_mut::<c_void>()
}

extern "C" fn fake_input_format(_handle: *mut c_void) -> InputFormat {
    InputFormat {
        sample_rate: 44_100,
        channels: 2,
        frames: u64::MAX,
    }
}

extern "C" fn fake_input_read(_handle: *mut c_void, buf: *mut i16, frames: u32) -> u32 {
    const PATTERN: [i16; 4] = [16_384, -16_384, 8_192, -8_192];
    // SAFETY: the adapter hands us `frames * channels` writable samples;
    // channels is 2 for this fake.
    unsafe {
        let out = std::slice::from_raw_parts_mut(buf, (frames as usize) * 2);
        for (index, sample) in out.iter_mut().enumerate() {
            *sample = PATTERN[index % PATTERN.len()];
        }
    }
    frames
}

extern "C" fn fake_input_seek(_handle: *mut c_void, _frame: u64) -> bool {
    false
}

extern "C" fn fake_input_close(_handle: *mut c_void) {}

fn input_table() -> InputPlugin {
    InputPlugin {
        header: header::<InputPlugin>("in_fake"),
        extensions: Str {
            ptr: b"p16".as_ptr(),
            len: 3,
        },
        open: Some(fake_input_open),
        format: Some(fake_input_format),
        read: Some(fake_input_read),
        seek: Some(fake_input_seek),
        close: Some(fake_input_close),
    }
}

#[test]
fn input_decoder_reads_i16_pattern_as_f32() {
    let table = input_table();
    let mut decoder =
        PluginInputDecoder::new(&table, Path::new("fake.p16")).expect("input decoder constructed");
    let mut out = [0.0f32; 4];
    let read = decoder.read(&mut out).expect("read succeeds");
    assert_eq!(read, 2);
    assert_eq!(out, [0.5, -0.5, 0.25, -0.25]);
    assert_eq!(decoder.format().sample_rate(), 44_100);
    assert_eq!(decoder.format().channels(), 2);
}

#[test]
fn input_decoder_seek_failure_surfaces_as_err() {
    let table = input_table();
    let mut decoder =
        PluginInputDecoder::new(&table, Path::new("fake.p16")).expect("input decoder constructed");
    let result = decoder.seek(10, SeekMode::Accurate);
    assert!(result.is_err(), "plugin seek failure must surface as Err");
}

// ---------------------------------------------------------------- vis fake

extern "C" fn fake_vis_create(_services: *const HostServices) -> *mut c_void {
    std::ptr::dangling_mut::<c_void>()
}

extern "C" fn fake_vis_destroy(_instance: *mut c_void) {}

extern "C" fn fake_vis_render(
    _instance: *mut c_void,
    _spectrum: *const f32,
    _waveform: *const f32,
    services: *const HostServices,
) {
    // SAFETY: services points at a host-owned HostServices table that
    // outlives this call.
    let services = unsafe { &*services };
    if let Some(clear) = services.clear {
        clear(0, 0, 0, 255);
    }
    if let Some(draw_rect) = services.draw_rect {
        // Deliberately outside the 320x200 buffer on both axes.
        draw_rect(318, 198, 10, 10, 255, 0, 0, 255);
    }
}

fn vis_table() -> VisPlugin {
    VisPlugin {
        header: header::<VisPlugin>("vis_fake"),
        create: Some(fake_vis_create),
        render: Some(fake_vis_render),
        destroy: Some(fake_vis_destroy),
    }
}

#[test]
fn vis_render_clips_draw_rect_to_buffer_bounds() {
    let table = vis_table();
    let vis = PluginVis::new(&table).expect("vis plugin constructed");
    let spectrum = [[0.0f32; 576]; 2];
    let waveform = [[0.0f32; 576]; 2];
    vis.render(&spectrum, &waveform);
    let buffer = vis.buffer();
    assert_eq!(buffer.width, 320);
    assert_eq!(buffer.height, 200);
    assert_eq!(buffer.pixels.len(), 320 * 200);
    // Only the 2x2 corner inside the buffer is drawn, in opaque red:
    // pixel packing is `a << 24 | b << 16 | g << 8 | r`.
    let red = (255u32 << 24) | 255u32;
    for (x, y) in [
        (318u32, 198u32),
        (319u32, 198u32),
        (318u32, 199u32),
        (319u32, 199u32),
    ] {
        assert_eq!(
            buffer.pixels[y as usize * 320 + x as usize],
            red,
            "pixel ({x}, {y}) should be drawn red"
        );
    }
    // The clear colour (opaque black) survives elsewhere.
    let black = 255u32 << 24;
    assert_eq!(buffer.pixels[0], black);
}

// ------------------------------------------------------------- output fake

static OUTPUT_WRITES: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static OUTPUT_FLUSHED: AtomicBool = AtomicBool::new(false);
static OUTPUT_CLOSED: AtomicBool = AtomicBool::new(false);

extern "C" fn fake_output_open(
    _format: OutputFormat,
    _services: *const HostServices,
) -> *mut c_void {
    std::ptr::dangling_mut::<c_void>()
}

extern "C" fn fake_output_write(_handle: *mut c_void, _samples: *const i16, frames: u32) {
    OUTPUT_WRITES
        .lock()
        .expect("output writes lock")
        .push(frames);
}

extern "C" fn fake_output_flush(_handle: *mut c_void) {
    OUTPUT_FLUSHED.store(true, Ordering::Relaxed);
}

extern "C" fn fake_output_close(_handle: *mut c_void) {
    OUTPUT_CLOSED.store(true, Ordering::Relaxed);
}

fn output_table() -> OutputPlugin {
    OutputPlugin {
        header: header::<OutputPlugin>("out_fake"),
        open: Some(fake_output_open),
        write: Some(fake_output_write),
        flush: Some(fake_output_flush),
        close: Some(fake_output_close),
        position: None,
    }
}

/// Fills the whole buffer with a constant but reports only `written`
/// real frames, like a source whose block ends early.
struct FakeSource {
    written: usize,
}

impl AudioSource for FakeSource {
    fn channels(&self) -> u16 {
        2
    }

    fn fill(&mut self, out: &mut [f32]) -> usize {
        out.fill(0.5);
        self.written
    }
}

#[test]
fn output_sink_writes_only_real_frames_and_flushes_on_stop() {
    OUTPUT_WRITES.lock().expect("output writes lock").clear();
    OUTPUT_FLUSHED.store(false, Ordering::Relaxed);
    OUTPUT_CLOSED.store(false, Ordering::Relaxed);
    let table = output_table();
    let mut sink = PluginOutputSink::new(&table);
    sink.open(SinkConfig {
        sample_rate: 44_100,
        channels: 2,
    })
    .expect("open succeeds");
    sink.start(Box::new(FakeSource { written: 3 }))
        .expect("start succeeds");
    let deadline = Instant::now() + Duration::from_secs(2);
    while OUTPUT_WRITES.lock().expect("output writes lock").is_empty() && Instant::now() < deadline
    {
        std::thread::yield_now();
    }
    sink.stop().expect("stop succeeds");
    let writes = OUTPUT_WRITES.lock().expect("output writes lock").clone();
    assert!(!writes.is_empty(), "pull thread wrote at least once");
    assert!(
        writes.iter().all(|&frames| frames == 3),
        "only real frames are written: {writes:?}"
    );
    assert!(
        OUTPUT_FLUSHED.load(Ordering::Relaxed),
        "flush called on stop"
    );
    assert!(
        OUTPUT_CLOSED.load(Ordering::Relaxed),
        "close called on stop"
    );
}
