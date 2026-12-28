//! Integration tests for the five sample plugins: each sample crate
//! is built with `cargo build -p <crate>`, the built cdylib is loaded
//! with `libloading`, its factory is called, the header is validated,
//! and the plugin is exercised through the host adapters (or its
//! table directly, for DSP and general).

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use wa_audio::{AudioSource, OutputSink, SinkConfig};
use wa_codec::Decoder;
use wa_plugin_api::{
    ABI_VERSION, DspPlugin, GeneralPlugin, HostServices, InputPlugin, OutputPlugin, Str, VisPlugin,
};
use wa_plugin_host::{PluginInputDecoder, PluginOutputSink, PluginVis};

/// Builds `crate_name` and returns the path of its cdylib.
fn build_sample(crate_name: &str) -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.join("../..");
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned()))
        .args(["build", "-p", crate_name])
        .current_dir(&workspace_root)
        .status()
        .expect("cargo build");
    assert!(status.success(), "cargo build -p {crate_name} failed");
    let target_dir = std::env::var("CARGO_TARGET_DIR")
        .map_or_else(|_| workspace_root.join("target"), PathBuf::from);
    // Windows cdylibs carry no `lib` prefix; Unix ones do. `DLL_PREFIX`
    // is "lib" on Unix and empty on Windows, and `DLL_SUFFIX` carries
    // its own leading dot.
    target_dir.join("debug").join(format!(
        "{}{}{}",
        std::env::consts::DLL_PREFIX,
        crate_name.replace('-', "_"),
        std::env::consts::DLL_SUFFIX
    ))
}

/// Loads the cdylib at `path`, calls the factory `export`, and
/// returns the library (kept alive by the caller) and the table
/// pointer. The caller must not drop the library while the table is
/// used.
fn load<T>(path: &Path, export: &[u8]) -> (libloading::Library, *const T) {
    let library = unsafe { libloading::Library::new(path) }
        .unwrap_or_else(|error| panic!("load {}: {error}", path.display()));
    let factory: libloading::Symbol<'_, unsafe extern "C" fn() -> *const T> =
        unsafe { library.get(export) }.expect("factory export");
    let ptr = unsafe { factory() };
    assert!(!ptr.is_null(), "factory returned a null table");
    (library, ptr)
}

#[test]
fn sample_input_decodes_p16_fixture() {
    let path = build_sample("wa-plugin-sample-input");
    let (library, ptr) = load::<InputPlugin>(&path, wa_plugin_api::INPUT_EXPORT.as_bytes());
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_input(table).expect("input header valid");

    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = dir.path().join("fixture.p16");
    let mut bytes = Vec::new();
    for _ in 0..4 {
        for value in [16384i16, -16384, 8192, -8192] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    std::fs::write(&fixture, &bytes).expect("write fixture");

    let mut decoder = PluginInputDecoder::new(table, &fixture).expect("decoder constructed");
    let mut out = [0.0f32; 8];
    let read = decoder.read(&mut out).expect("read succeeds");
    assert_eq!(read, 4);
    assert_eq!(out, [0.5, -0.5, 0.25, -0.25, 0.5, -0.5, 0.25, -0.25]);
    drop(decoder);
    drop(library);
}

extern "C" fn get_gain(key: Str, buf: *mut u8, cap: u32) -> i32 {
    if key.ptr.is_null() {
        return -1;
    }
    // SAFETY: the caller promises `key.ptr` points to `key.len` bytes.
    let key_bytes = unsafe { std::slice::from_raw_parts(key.ptr, key.len as usize) };
    if key_bytes != b"gain_db" {
        return -1;
    }
    let value = b"6.0";
    let written = value.len().min(cap as usize);
    // SAFETY: `buf` has `cap` writable bytes.
    unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), buf, written) };
    i32::try_from(written).unwrap_or(-1)
}

#[test]
fn sample_dsp_applies_gain_from_settings() {
    let path = build_sample("wa-plugin-sample-dsp");
    let (library, ptr) = load::<DspPlugin>(&path, wa_plugin_api::DSP_EXPORT.as_bytes());
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_dsp(table).expect("dsp header valid");

    let services = HostServices {
        version: ABI_VERSION,
        struct_size: u32::try_from(std::mem::size_of::<HostServices>()).expect("size fits"),
        log: None,
        get_setting: Some(get_gain),
        set_setting: None,
        clear: None,
        draw_rect: None,
    };
    let create = table.create.expect("create present");
    let instance = create(&raw const services);
    assert!(!instance.is_null(), "create returned a null instance");
    let process = table.process.expect("process present");
    let mut samples = [16384i16; 4];
    let returned = process(instance, samples.as_mut_ptr(), 2, 2, 44_100);
    assert_eq!(returned, 2);
    // 16384 * 10^(6/20) ≈ 32690.4.
    for sample in samples {
        assert!(
            (i32::from(sample) - 32690).abs() <= 1,
            "gain applied: {sample}"
        );
    }
    if let Some(destroy) = table.destroy {
        destroy(instance);
    }
    drop(library);
}

#[test]
fn sample_vis_draws_spectrum_bars() {
    let path = build_sample("wa-plugin-sample-vis");
    let (library, ptr) = load::<VisPlugin>(&path, wa_plugin_api::VIS_EXPORT.as_bytes());
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_vis(table).expect("vis header valid");

    // The `PluginVis` borrows the table from the loaded library, so
    // it must be dropped before the library is unloaded.
    let drawn;
    {
        let vis = PluginVis::new(table).expect("vis constructed");
        let spectrum = [[1.0f32; 576]; 2];
        let waveform = [[0.0f32; 576]; 2];
        vis.render(&spectrum, &waveform);
        let buffer = vis.buffer();
        let red = (255u32 << 24) | 255u32;
        drawn = buffer.pixels.contains(&red);
    }
    assert!(drawn, "spectrum bars drawn");
    drop(library);
}

/// Produces `total` frames of a constant 0.5, then silence.
struct FiniteSource {
    remaining: usize,
    written_total: Arc<AtomicUsize>,
}

impl AudioSource for FiniteSource {
    fn channels(&self) -> u16 {
        2
    }

    fn fill(&mut self, out: &mut [f32]) -> usize {
        let written = self.remaining.min(out.len() / 2);
        out.fill(0.5);
        self.remaining -= written;
        self.written_total.fetch_add(written, Ordering::Relaxed);
        written
    }
}

#[test]
fn sample_output_writes_valid_wav() {
    let path = build_sample("wa-plugin-sample-output");
    let (library, ptr) = load::<OutputPlugin>(&path, wa_plugin_api::OUTPUT_EXPORT.as_bytes());
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_output(table).expect("output header valid");

    // The sample writes `output.wav` in the current directory (the
    // package root under `cargo test`); remove any stale file first.
    let output_path = Path::new("output.wav");
    let _ = std::fs::remove_file(output_path);

    let written_total = Arc::new(AtomicUsize::new(0));
    let mut sink = PluginOutputSink::new(table);
    sink.open(SinkConfig {
        sample_rate: 44_100,
        channels: 2,
    })
    .expect("open succeeds");
    sink.start(Box::new(FiniteSource {
        remaining: 100,
        written_total: Arc::clone(&written_total),
    }))
    .expect("start succeeds");
    let deadline = Instant::now() + Duration::from_secs(2);
    while written_total.load(Ordering::Relaxed) < 100 && Instant::now() < deadline {
        std::thread::yield_now();
    }
    sink.stop().expect("stop succeeds");
    assert_eq!(written_total.load(Ordering::Relaxed), 100);

    let bytes = std::fs::read(output_path).expect("read output.wav");
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let data_len = u32::from_le_bytes(bytes[40..44].try_into().expect("data chunk size"));
    assert_eq!(data_len, 100 * 2 * 2);
    assert_eq!(i16::from_le_bytes([bytes[44], bytes[45]]), 16384);
    let _ = std::fs::remove_file(output_path);
    // `sink` borrows the table from the loaded library; drop it
    // before the library is unloaded.
    drop(sink);
    drop(library);
}

#[test]
fn sample_general_init_returns_zero() {
    let path = build_sample("wa-plugin-sample-general");
    let (library, ptr) = load::<GeneralPlugin>(&path, wa_plugin_api::GENERAL_EXPORT.as_bytes());
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_general(table).expect("general header valid");

    let services = HostServices {
        version: ABI_VERSION,
        struct_size: u32::try_from(std::mem::size_of::<HostServices>()).expect("size fits"),
        log: None,
        get_setting: None,
        set_setting: None,
        clear: None,
        draw_rect: None,
    };
    let init = table.init.expect("init present");
    assert_eq!(init(&raw const services), 0);
    table.quit.expect("quit present")();
    drop(library);
}
